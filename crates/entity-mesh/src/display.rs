use crate::Transform;
use crate::block::{block_state_from_nbt, visit_state_quads};
use crate::mesh::FaceMode;
use crate::quad::EntityQuad;
use crate::text::{color_from_argb, try_component_quads};
use blockscope_entity::{DisplayKind, DisplayVariant, NbtPath};
use blockscope_item::{ItemDisplayContext, ItemRenderContext, ItemSnapshot, ItemStack};
use blockscope_material::MaterialSnapshot;
use blockscope_mesh::{BillboardMode, NO_TEXTURE, RenderLayer, Rgba};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use blockscope_text::{TextAlignment, TextComponent, TextOptions, TextSnapshot};

#[derive(Debug, Default)]
pub struct DisplayOutput {
    pub quads: Vec<EntityQuad>,
    pub missing_item: bool,
    pub missing_block: bool,
    pub missing_text: bool,
    pub special: bool,
    pub missing_special_handler: bool,
    pub invalid_transform: bool,
    pub invalid_billboard: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn display_quads(
    entity: &Entity,
    variant: &DisplayVariant,
    materials: Option<&MaterialSnapshot>,
    items: Option<&ItemSnapshot>,
    text: Option<&TextSnapshot>,
    item_offset: u16,
    text_offset: u16,
    data_version: i32,
    world: [f64; 3],
) -> DisplayOutput {
    let mut quads = Vec::new();
    let output = try_display_quads(
        entity,
        variant,
        materials,
        items,
        text,
        item_offset,
        text_offset,
        data_version,
        world,
        None,
        |quad, _| {
            quads.push(quad);
            Ok::<_, std::convert::Infallible>(())
        },
    )
    .unwrap_or_else(|never| match never {});
    DisplayOutput { quads, ..output }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn try_display_quads<E>(
    entity: &Entity,
    variant: &DisplayVariant,
    materials: Option<&MaterialSnapshot>,
    items: Option<&ItemSnapshot>,
    text: Option<&TextSnapshot>,
    item_offset: u16,
    text_offset: u16,
    data_version: i32,
    world: [f64; 3],
    scale: Option<[f32; 3]>,
    mut emit: impl FnMut(EntityQuad, FaceMode) -> Result<(), E>,
) -> Result<DisplayOutput, E> {
    let mut output = DisplayOutput::default();
    let (transformation, valid) = transformation(variant.transform.as_ref(), entity, scale);
    output.invalid_transform = !valid;
    let (billboard, billboard_valid) = billboard_mode(entity);
    output.invalid_billboard = !billboard_valid;
    let orientation = if billboard == BillboardMode::None {
        fixed_orientation(entity)
    } else {
        Transform::IDENTITY
    };
    // Matrix and decomposed transforms share this path. Ignore roundoff
    // from rotations stored as f32, and translations of any size.
    use blockscope_mesh::DisplayScale;
    let mut basis = [0, 1, 2].map(|axis| {
        let v = orientation.apply_vector(
            transformation.apply_vector(std::array::from_fn(|i| f64::from(i == axis))),
        );
        (v.iter().map(|x| x * x).sum::<f64>().sqrt(), v)
    });
    basis.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let axes = basis.map(|v| v.0);
    let scale = if (axes[1] > 1. + 1e-6 && axes[0] < 1. - 1e-6)
        || (axes[0] >= 1. - 1e-6 && axes[2] <= 1. + 1e-6)
    {
        // A panel enlarged in both dimensions can have arbitrarily small
        // thickness. Keep regular texture sampling on these sheets.
        DisplayScale::None
    } else if axes[0] >= 1. - 1e-6 {
        DisplayScale::Enlarged
    } else {
        let shift = if variant.display_kind == DisplayKind::Block && axes[1] < 1. - 1e-6 {
            (-axes[0].log2()) as u8
        } else {
            0
        };
        let thin_axis = (0..3)
            .find(|&i| {
                billboard == BillboardMode::None
                    && axes[0] < axes[1]
                    && basis[0].1[i].abs() == axes[0]
                    && basis[1].1[i] == 0.
                    && basis[2].1[i] == 0.
            })
            .unwrap_or(3) as u8;
        DisplayScale::Reduced { shift, thin_axis }
    };
    let mut emit_flat = |quad| emit(quad, FaceMode::Display(scale));
    match variant.display_kind {
        DisplayKind::Item => {
            let Some(value) = variant.source.get(&entity.data) else {
                output.missing_item = true;
                return Ok(output);
            };
            let Some(stack) = ItemStack::from_nbt(value, data_version) else {
                output.missing_item = true;
                return Ok(output);
            };
            let context = ItemRenderContext {
                display_context: item_context(entity),
                ..ItemRenderContext::default()
            };
            let Some(items) = items else {
                output.missing_item = true;
                return Ok(output);
            };
            let mesh = items.resolve(&stack, data_version, &context);
            output.special =
                mesh.kind == blockscope_item::ItemMeshKind::Special || mesh.special.is_some();
            output.missing_special_handler = mesh.has_unresolved_special();
            let transform = Transform::rotation_y(180.0)
                .then(transformation)
                .then(orientation)
                .then(Transform::translation(world));
            for model_quad in &mesh.quads {
                let mut quad = EntityQuad::from_model_quad(model_quad, 1.0, RenderLayer::Opaque);
                // Item texture ids are local to the item texture set.
                quad.texture = quad.texture.checked_add(item_offset).unwrap_or(NO_TEXTURE);
                quad.transform(transform);
                quad.billboard = billboard;
                emit_flat(quad)?;
            }
        }
        DisplayKind::Block => {
            let Some(value) = variant.source.get(&entity.data) else {
                output.missing_block = true;
                return Ok(output);
            };
            let Some(state) = block_state_from_nbt(value) else {
                output.missing_block = true;
                return Ok(output);
            };
            let transform = transformation
                .then(orientation)
                .then(Transform::translation(world));
            // A collapsed panel or a stack of parallel sprites can keep its
            // existing facing and UVs. Tilt and shear require a shared pivot.
            let panel = billboard != BillboardMode::None && is_panel(transformation);
            output.missing_block =
                !visit_state_quads(&state, materials, transform, false, |mut quad| {
                    quad.billboard = billboard;
                    // The cofactor normal preserves zero projected area before
                    // translation and page rounding. On a constrained 3D model
                    // the camera can still see the sides as it moves.
                    let mode =
                        if (panel || billboard == BillboardMode::Center) && quad.normal[2] == 0. {
                            FaceMode::EDGE_ON
                        } else if panel || billboard == BillboardMode::None {
                            FaceMode::Display(scale)
                        } else {
                            FaceMode::BlockBillboard {
                                pivot: world,
                                scale,
                            }
                        };
                    emit(quad, mode)
                })?;
        }
        DisplayKind::Text => {
            let Some(text_snapshot) = text else {
                output.missing_text = true;
                return Ok(output);
            };
            let component = variant
                .source
                .get(&entity.data)
                .map(TextComponent::from_nbt)
                .unwrap_or_else(|| TextComponent::literal(""));
            let options = text_options(entity);
            let transform = transformation
                .then(orientation)
                .then(Transform::translation(world));
            try_component_quads(
                &component,
                text_snapshot,
                &options,
                transform,
                text_offset,
                billboard,
                emit_flat,
            )?;
        }
    }
    Ok(output)
}

fn is_panel(transform: Transform) -> bool {
    let depth = transform.apply_vector([0., 0., 1.]);
    if depth == [0.; 3] {
        return true;
    }
    let x = transform.apply_vector([1., 0., 0.]);
    let y = transform.apply_vector([0., 1., 0.]);
    depth[0] == 0. && depth[1] == 0. && x[2] == 0. && y[2] == 0. && x[0] * y[0] + x[1] * y[1] == 0.
}

fn text_options(entity: &Entity) -> TextOptions {
    let line_width = integer(entity.data.get("line_width"))
        .filter(|value| *value > 0)
        .map(|value| value as f32)
        .unwrap_or(200.0);
    let alignment = match entity
        .data
        .get("alignment")
        .and_then(string_value)
        .unwrap_or("left")
    {
        "center" => TextAlignment::Center,
        "right" => TextAlignment::Right,
        _ => TextAlignment::Left,
    };
    let opacity = match entity.data.get("text_opacity") {
        Some(NbtValue::Byte(value)) => f32::from(*value as u8) / 255.0,
        value => integer(value)
            .map(|value| (value.clamp(0, 255) as f32) / 255.0)
            .unwrap_or(1.0),
    };
    let background = if integer(entity.data.get("default_background")).unwrap_or(0) != 0 {
        Some(Rgba::new(0, 0, 0, 64))
    } else {
        integer(entity.data.get("background"))
            .filter(|value| *value != 0)
            .map(color_from_argb)
    };
    TextOptions {
        line_width,
        alignment,
        shadow: integer(entity.data.get("shadow")).unwrap_or(0) != 0,
        opacity,
        font: blockscope_text::DEFAULT_FONT.to_string(),
        background,
        see_through: integer(entity.data.get("see_through")).unwrap_or(0) != 0,
    }
}

fn transformation(
    path: Option<&NbtPath>,
    entity: &Entity,
    scale: Option<[f32; 3]>,
) -> (Transform, bool) {
    let Some(path) = path else {
        return (Transform::IDENTITY, true);
    };
    let Some(value) = path.get(&entity.data) else {
        return (Transform::IDENTITY, true);
    };
    if let NbtValue::List(list) = value {
        let mut values = [0.; 16];
        if list.values.len() == values.len() {
            for (slot, value) in values.iter_mut().zip(&list.values) {
                *slot = number(value).unwrap_or(f64::NAN);
            }
            if let Some(transform) = Transform::from_display_matrix(values) {
                return (transform, true);
            }
        }
        return (Transform::IDENTITY, false);
    }
    let NbtValue::Compound(compound) = value else {
        return (Transform::IDENTITY, false);
    };
    let translation = vec3(compound, "translation").unwrap_or([0.0; 3]);
    let scale = scale
        .map(|v| v.map(f64::from))
        .or_else(|| vec3(compound, "scale"))
        .unwrap_or([1.0; 3]);
    let left = quaternion(compound, "left_rotation").unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let right = quaternion(compound, "right_rotation").unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let valid = translation.iter().all(|value| value.is_finite())
        && scale.iter().all(|value| value.is_finite())
        && left.iter().all(|value| value.is_finite())
        && right.iter().all(|value| value.is_finite());
    if !valid {
        return (Transform::IDENTITY, false);
    }
    (
        Transform::scale(scale)
            .then(Transform::quaternion(right))
            .then(Transform::quaternion(left))
            .then(Transform::translation(translation)),
        true,
    )
}

fn fixed_orientation(entity: &Entity) -> Transform {
    Transform::rotation_x(f64::from(entity.rotation[1]))
        .then(Transform::rotation_y(-f64::from(entity.rotation[0])))
}

pub(crate) fn display_offset(variant: &DisplayVariant, entity: &Entity) -> [f64; 3] {
    let (mut transform, _) = transformation(variant.transform.as_ref(), entity, None);
    if billboard_mode(entity).0 == BillboardMode::None {
        transform = transform.then(fixed_orientation(entity));
    }
    transform.apply_point([0.; 3])
}

pub(crate) fn display_scale(entity: &Entity) -> Option<[f32; 3]> {
    let NbtValue::Compound(data) = entity.data.get("transformation")? else {
        return None;
    };
    vec3(data, "scale").map(|v| v.map(|n| n as f32))
}

fn billboard_mode(entity: &Entity) -> (BillboardMode, bool) {
    let Some(value) = entity.data.get("billboard").and_then(string_value) else {
        return (BillboardMode::None, true);
    };
    match value.strip_prefix("minecraft:").unwrap_or(value) {
        "fixed" => (BillboardMode::None, true),
        "vertical" => (BillboardMode::Vertical, true),
        "horizontal" => (BillboardMode::Horizontal, true),
        "center" => (BillboardMode::Center, true),
        _ => (BillboardMode::None, false),
    }
}

fn item_context(entity: &Entity) -> ItemDisplayContext {
    entity
        .data
        .get("item_display")
        .and_then(string_value)
        .and_then(ItemDisplayContext::parse)
        .unwrap_or(ItemDisplayContext::Fixed)
}

fn vec3(compound: &NbtCompound, key: &str) -> Option<[f64; 3]> {
    let values = list(compound.get(key))?;
    if values.len() != 3 {
        return None;
    }
    Some([number(values[0])?, number(values[1])?, number(values[2])?])
}

fn quaternion(compound: &NbtCompound, key: &str) -> Option<[f64; 4]> {
    let values = list(compound.get(key))?;
    if values.len() != 4 {
        return None;
    }
    Some([
        number(values[0])?,
        number(values[1])?,
        number(values[2])?,
        number(values[3])?,
    ])
}

fn list(value: Option<&NbtValue>) -> Option<Vec<&NbtValue>> {
    match value {
        Some(NbtValue::List(list)) => Some(list.values.iter().collect()),
        _ => None,
    }
}

fn number(value: &NbtValue) -> Option<f64> {
    match value {
        NbtValue::Byte(value) => Some(f64::from(*value)),
        NbtValue::Short(value) => Some(f64::from(*value)),
        NbtValue::Int(value) => Some(f64::from(*value)),
        NbtValue::Long(value) => Some(*value as f64),
        NbtValue::Float(value) => Some(f64::from(*value)),
        NbtValue::Double(value) => Some(*value),
        _ => None,
    }
}

fn integer(value: Option<&NbtValue>) -> Option<i64> {
    match value? {
        NbtValue::Byte(value) => Some(i64::from(*value)),
        NbtValue::Short(value) => Some(i64::from(*value)),
        NbtValue::Int(value) => Some(i64::from(*value)),
        NbtValue::Long(value) => Some(*value),
        _ => None,
    }
}

fn string_value(value: &NbtValue) -> Option<&str> {
    match value {
        NbtValue::String(value) => Some(value),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::transformation;
    use blockscope_entity::NbtPath;
    use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
    use blockscope_scene::Entity;

    fn entity(data: NbtCompound) -> Entity {
        Entity {
            id: "minecraft:item_display".to_string(),
            local_pos: [0.0; 3],
            rotation: [0.0, 0.0],
            motion: None,
            data,
        }
    }

    #[test]
    fn applies_row_major_display_matrix() {
        let mut data = NbtCompound::default();
        let values = [
            2., 0., 0., 3., 0., 1., 0., 4., 0., 0., 0.125, 5., 0., 0., 0., 1.,
        ];
        data.insert(
            "transformation".into(),
            NbtValue::List(NbtList::new(
                NbtTagType::Float,
                values.into_iter().map(NbtValue::Float).collect(),
            )),
        );
        let path = NbtPath::parse("transformation").unwrap();
        let (transform, valid) = transformation(Some(&path), &entity(data), None);
        assert!(valid);
        assert_eq!(transform.apply_point([1.; 3]), [5., 5., 5.125]);
    }

    #[test]
    fn parses_translation_rotation_and_scale() {
        let mut compound = NbtCompound::default();
        compound.insert(
            "translation".to_string(),
            NbtValue::List(NbtList::new(
                NbtTagType::Float,
                vec![
                    NbtValue::Float(1.0),
                    NbtValue::Float(2.0),
                    NbtValue::Float(3.0),
                ],
            )),
        );
        compound.insert(
            "scale".to_string(),
            NbtValue::List(NbtList::new(
                NbtTagType::Float,
                vec![
                    NbtValue::Float(2.0),
                    NbtValue::Float(2.0),
                    NbtValue::Float(2.0),
                ],
            )),
        );
        let mut data = NbtCompound::default();
        data.insert("transformation".to_string(), NbtValue::Compound(compound));
        let path = NbtPath::parse("transformation").unwrap();
        let (transform, valid) = transformation(Some(&path), &entity(data), None);
        assert!(valid);
        let point = transform.apply_point([0.0; 3]);
        assert_eq!(point, [1.0, 2.0, 3.0]);
    }
}
