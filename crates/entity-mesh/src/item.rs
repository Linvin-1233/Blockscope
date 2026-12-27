use crate::Transform;
use crate::geometry::{BoxSurface, box_quads};
use crate::item_cluster::{copy_count, seeded_stack_offsets};
use crate::quad::EntityQuad;
use blockscope_entity::{
    Attachment, AttachmentItemContext, EntityState, ItemVariant, VariantModel,
};
use blockscope_item::{
    ItemDisplayContext, ItemMesh, ItemMeshKind, ItemRenderContext, ItemSnapshot, ItemStack,
    uses_baked_stack_clusters,
};
use blockscope_mesh::{NO_TEXTURE, RenderLayer, Rgba};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

#[derive(Debug, Default)]
pub struct ItemOutput {
    pub quads: Vec<EntityQuad>,
    pub missing_item: bool,
    pub special: bool,
    pub missing_special_handler: bool,
}

pub fn item_entity_quads(
    variant: &ItemVariant,
    entity: &Entity,
    items: Option<&ItemSnapshot>,
    item_offset: u16,
    data_version: i32,
    root: Transform,
) -> ItemOutput {
    item_entity_quads_with_static_drop_root(
        variant,
        entity,
        items,
        item_offset,
        data_version,
        root,
        root,
    )
}

pub(crate) fn item_entity_quads_with_static_drop_root(
    variant: &ItemVariant,
    entity: &Entity,
    items: Option<&ItemSnapshot>,
    item_offset: u16,
    data_version: i32,
    root: Transform,
    static_drop_root: Transform,
) -> ItemOutput {
    let stack = if entity.id == "minecraft:item" {
        variant
            .stack
            .get(&entity.data)
            .and_then(|value| dropped_item_stack(value, data_version))
    } else {
        projectile_stack(variant, entity, data_version)
    };
    let Some(stack) = stack else {
        return ItemOutput {
            missing_item: true,
            ..ItemOutput::default()
        };
    };
    let context = ItemRenderContext {
        display_context: ItemDisplayContext::Ground,
        ..ItemRenderContext::default()
    };
    let model_transform = Transform::from_model_spec(&variant.transform);
    let Some(items) = items else {
        return ItemOutput {
            missing_item: true,
            ..ItemOutput::default()
        };
    };
    let mesh = items.resolve(&stack, data_version, &context);
    if mesh.kind == ItemMeshKind::Missing {
        return ItemOutput {
            missing_item: true,
            ..ItemOutput::default()
        };
    }
    if entity.id != "minecraft:item" {
        return item_quads_for_mesh(&mesh, items, item_offset, model_transform.then(root));
    }
    let mut output = ItemOutput::default();
    // Freeze bob/spin at age=0, phase=0. Before 1.21.5 the renderer lifted the
    // model origin using the first layer's ground scale instead of its bounds.
    let hover_y = if uses_baked_stack_clusters(data_version)
        && let Some(scale_y) = items.baked_ground_scale_y(&stack, data_version, &context)
    {
        0.1 + 0.25 * f64::from(scale_y)
    } else {
        0.1625 - f64::from(mesh.bounds[1])
    };
    let hover = Transform::translation([0.0, hover_y, 0.0]);
    let copies = copy_count(stack.count);
    let depth = mesh.bounds[5] - mesh.bounds[2];
    let mut seeded = seeded_stack_offsets(items, &stack, &context, data_version, depth);
    let transform = model_transform.then(if seeded.is_some() {
        static_drop_root
    } else {
        root
    });
    for copy in 0..copies {
        let offset = seeded
            .as_mut()
            .and_then(Iterator::next)
            .unwrap_or_else(|| fallback_copy_offset(f64::from(depth), copy, copies));
        let copy_transform = Transform::translation(offset).then(hover).then(transform);
        let item = item_quads_for_mesh(&mesh, items, item_offset, copy_transform);
        output.quads.extend(item.quads);
        output.special |= item.special;
        output.missing_special_handler |= item.missing_special_handler;
    }
    output
}

fn fallback_copy_offset(depth: f64, copy: usize, copies: usize) -> [f64; 3] {
    // Preserve the static preview when the version or registry is unavailable.
    let jitter = [
        [0.0, 0.0, 0.0],
        [0.12, 0.04, -0.09],
        [-0.1, 0.08, 0.1],
        [0.06, -0.04, 0.13],
        [-0.08, -0.08, -0.12],
    ][copy];
    if depth <= 1.0 / 16.0 {
        [
            jitter[0] * 0.5,
            jitter[1] * 0.5,
            depth * 1.5 * (copy as f64 - (copies - 1) as f64 / 2.0),
        ]
    } else {
        jitter
    }
}

pub fn item_attachment_quads(
    attachment: &Attachment,
    entity: &Entity,
    items: Option<&ItemSnapshot>,
    item_offset: u16,
    data_version: i32,
    part_transform: Transform,
) -> ItemOutput {
    if attachment
        .when
        .as_ref()
        .is_some_and(|predicate| !predicate.evaluate(entity))
    {
        return ItemOutput::default();
    }
    let Some(value) = attachment.source.get(&entity.data) else {
        return ItemOutput {
            missing_item: true,
            ..ItemOutput::default()
        };
    };
    if empty_stack(value) {
        return ItemOutput::default();
    }
    let Some(stack) = ItemStack::from_nbt(value, data_version) else {
        return ItemOutput {
            missing_item: true,
            ..ItemOutput::default()
        };
    };
    let display_context = match attachment.item_context {
        AttachmentItemContext::Fixed => ItemDisplayContext::Fixed,
        AttachmentItemContext::Ground => ItemDisplayContext::Ground,
        AttachmentItemContext::ThirdPersonRightHand => ItemDisplayContext::ThirdPersonRightHand,
        AttachmentItemContext::ThirdPersonLeftHand => ItemDisplayContext::ThirdPersonLeftHand,
    };
    let mut context = ItemRenderContext::for_stack(&stack, display_context);
    context.holder_type = Some(entity.id.clone());
    let attach = Transform::from_model_spec(&attachment.transform);
    let hand = match attachment.item_context {
        AttachmentItemContext::Fixed | AttachmentItemContext::Ground => Transform::IDENTITY,
        hand => {
            let left = hand == AttachmentItemContext::ThirdPersonLeftHand;
            // ItemInHandLayer: Rx(-90) * Ry(180) * T(hand/16), then Y-up conversion.
            // Baby models have their own baked pivots and a smaller hand offset from 26.1.
            let baby = data_version >= 4786
                && entity.id != "minecraft:armor_stand"
                && (integer(entity.data.get("Age")).is_some_and(|age| age < 0)
                    || integer(entity.data.get("IsBaby")).is_some_and(|baby| baby != 0));
            let offset = if baby {
                [0.0, 1.0 / 16.0, -4.5 / 16.0]
            } else {
                [
                    if left { -1.0 / 16.0 } else { 1.0 / 16.0 },
                    2.0 / 16.0,
                    -10.0 / 16.0,
                ]
            };
            Transform::translation(offset)
                .then(Transform::rotation_y(180.0))
                .then(Transform::rotation_x(-90.0))
                .then(Transform::scale([1.0, -1.0, 1.0]))
        }
    };
    let transform = hand
        .then(attach)
        .then(Transform::scale([16.0; 3]))
        .then(part_transform);
    item_quads_for_stack(
        &stack,
        items,
        item_offset,
        data_version,
        &context,
        transform,
    )
}

pub fn item_frame_quads(
    entity: &Entity,
    variant: &ItemVariant,
    items: Option<&ItemSnapshot>,
    item_offset: u16,
    data_version: i32,
    world: [f64; 3],
) -> ItemOutput {
    let mut output = ItemOutput::default();
    let facing = facing(entity);
    let orientation = frame_orientation(facing);
    let world_transform = Transform::translation(world);
    let frame_root = orientation.then(world_transform);

    let body = blockscope_entity::ModelBox {
        from: [-8.0, -8.0, -0.5],
        to: [8.0, 8.0, 0.5],
        uv: [0.0, 0.0],
        uv_scale: [1.0; 2],
        visible_faces: [true; 6],
        texture: 0,
        inflate: 0.0,
        mirror: false,
        layer: None,
        visible_when: None,
    };
    let (body_color, layer) = if entity.id.ends_with("glow_item_frame") {
        (Rgba::rgb(0x8A, 0x6A, 0x3F), RenderLayer::Opaque)
    } else {
        (Rgba::rgb(0x6B, 0x4A, 0x2F), RenderLayer::Opaque)
    };
    let body_quads = box_quads(
        &body,
        [16, 16],
        BoxSurface {
            texture: NO_TEXTURE,
            color: body_color,
            layer,
        },
    );
    let body_transform = Transform::scale([1.0 / 16.0; 3]).then(frame_root);
    // Vanilla clears the frame model when the entity is invisible and draws
    // only the item, half a block out instead of 7/16.
    let invisible = integer(entity.data.get("Invisible")).is_some_and(|value| value != 0);
    if !invisible {
        for mut quad in body_quads {
            quad.transform(body_transform);
            output.quads.push(quad);
        }
    }

    let Some(value) = variant.stack.get(&entity.data) else {
        output.missing_item = true;
        return output;
    };
    let Some(stack) = ItemStack::from_nbt(value, data_version) else {
        output.missing_item = true;
        return output;
    };
    let context = ItemRenderContext {
        display_context: ItemDisplayContext::Fixed,
        ..ItemRenderContext::default()
    };
    let rotation = integer(entity.data.get("ItemRotation")).unwrap_or(0);
    let local = Transform::scale([0.5; 3])
        .then(Transform::rotation_z(rotation as f64 * 45.0))
        .then(Transform::translation([
            0.0,
            0.0,
            if invisible { 0.5 } else { 0.4375 },
        ]));
    let item_transform = local.then(frame_root);
    let item_output = item_quads_for_stack(
        &stack,
        items,
        item_offset,
        data_version,
        &context,
        item_transform,
    );
    output.quads.extend(item_output.quads);
    output.special |= item_output.special;
    output.missing_special_handler |= item_output.missing_special_handler;
    output
}

fn item_quads_for_stack(
    stack: &ItemStack,
    items: Option<&ItemSnapshot>,
    item_offset: u16,
    data_version: i32,
    context: &ItemRenderContext,
    transform: Transform,
) -> ItemOutput {
    let Some(items) = items else {
        return ItemOutput {
            missing_item: true,
            ..ItemOutput::default()
        };
    };
    let mesh = items.resolve(stack, data_version, context);
    item_quads_for_mesh(&mesh, items, item_offset, transform)
}

fn item_quads_for_mesh(
    mesh: &ItemMesh,
    _items: &ItemSnapshot,
    item_offset: u16,
    transform: Transform,
) -> ItemOutput {
    if mesh.kind == ItemMeshKind::Missing {
        return ItemOutput {
            missing_item: true,
            ..ItemOutput::default()
        };
    }
    let mut output = ItemOutput {
        special: mesh.kind == ItemMeshKind::Special || mesh.special.is_some(),
        missing_special_handler: mesh.has_unresolved_special(),
        ..ItemOutput::default()
    };
    if output.missing_special_handler {
        return output;
    }
    for model_quad in &mesh.quads {
        let mut quad = EntityQuad::from_model_quad(model_quad, 1.0, RenderLayer::Opaque);
        // `ItemMesh` texture ids are local to the item texture set; the merged
        // atlas appends material, entity, item and text textures in that order.
        quad.texture = quad.texture.checked_add(item_offset).unwrap_or(NO_TEXTURE);
        quad.transform(transform);
        output.quads.push(quad);
    }
    output
}

fn facing(entity: &Entity) -> i64 {
    integer(entity.data.get("Facing")).unwrap_or(3)
}

fn frame_orientation(facing: i64) -> Transform {
    match facing {
        0 => Transform::rotation_x(90.0),
        1 => Transform::rotation_x(-90.0),
        2 => Transform::rotation_y(180.0),
        4 => Transform::rotation_y(-90.0),
        5 => Transform::rotation_y(90.0),
        _ => Transform::IDENTITY,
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

/// Collect item stacks referenced by entity variants and part attachments.
pub fn collect_item_stacks(
    scene: &blockscope_scene::Scene,
    catalog: &blockscope_entity::EntityCatalog,
) -> Vec<(ItemStack, i32)> {
    let mut stacks = Vec::new();
    for region in &scene.regions {
        let data_version = if region.data_version != 0 {
            region.data_version
        } else {
            scene.metadata.minecraft_data_version
        };
        for entity in &region.entities {
            let resolved = catalog.resolve(entity, data_version);
            match &resolved.variant.model {
                VariantModel::Item(item) if entity.id == "minecraft:item" => {
                    if let Some(stack) = item
                        .stack
                        .get(&entity.data)
                        .and_then(|value| dropped_item_stack(value, data_version))
                    {
                        stacks.push((stack, data_version));
                    }
                }
                VariantModel::Item(item) => {
                    if let Some(stack) = projectile_stack(item, entity, data_version) {
                        stacks.push((stack, data_version));
                    }
                }
                VariantModel::Display(display)
                    if display.display_kind == blockscope_entity::DisplayKind::Item =>
                {
                    if let Some(stack) = display
                        .source
                        .get(&entity.data)
                        .and_then(|value| ItemStack::from_nbt(value, data_version))
                        .filter(|stack| stack.id != "minecraft:air")
                    {
                        stacks.push((stack, data_version));
                    }
                }
                VariantModel::Parts(parts) => {
                    for attachment in &parts.attachments {
                        if attachment.kind == blockscope_entity::AttachmentKind::Item
                            && attachment
                                .when
                                .as_ref()
                                .is_none_or(|when| when.evaluate(entity))
                        {
                            push_stack(
                                &mut stacks,
                                attachment.source.get(&entity.data),
                                data_version,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }
    stacks
}

// EntityRenderers registrations for ThrownItemRenderer and FireworkEntityRenderer.
fn projectile_item(entity_id: &str) -> Option<&'static str> {
    Some(match entity_id {
        "minecraft:snowball" => "snowball",
        "minecraft:egg" => "egg",
        "minecraft:ender_pearl" => "ender_pearl",
        "minecraft:eye_of_ender" => "ender_eye",
        "minecraft:experience_bottle" => "experience_bottle",
        "minecraft:potion" | "minecraft:splash_potion" => "splash_potion",
        "minecraft:lingering_potion" => "lingering_potion",
        "minecraft:fireball" | "minecraft:small_fireball" => "fire_charge",
        "minecraft:firework_rocket" => "firework_rocket",
        _ => return None,
    })
}

pub(crate) fn projectile_camera_rotation(id: &str, state: &EntityState) -> Option<Transform> {
    projectile_item(id)?;
    // Through 1.20.6 both renderers append Y(180) to the old camera quaternion.
    // From 1.21 the camera already includes that turn. Both give right, up, -forward.
    if matches!(state, EntityState::FireworkRocket(rocket) if rocket.shot_at_angle) {
        // FireworkEntityRenderer: Z(180) * Y(180) * X(90) maps (x,y,z) to (x,z,-y).
        Some(Transform::rotation_x(-90.0))
    } else {
        Some(Transform::IDENTITY)
    }
}

pub(crate) fn projectile_stack(
    variant: &ItemVariant,
    entity: &Entity,
    data_version: i32,
) -> Option<ItemStack> {
    let saved = variant.stack.get(&entity.data);
    if let Some(stack) = saved.and_then(|value| ItemStack::from_nbt(value, data_version))
        && stack.id != "minecraft:air"
    {
        return Some(stack);
    }
    // ThrowableItemProjectile stores custom stacks only; vanilla reconstructs its default item.
    let id = projectile_item(&entity.id)?;
    let mut stack = ItemStack::from_compound(&NbtCompound {
        entries: [
            ("id".into(), NbtValue::String(format!("minecraft:{id}"))),
            ("count".into(), NbtValue::Int(1)),
        ]
        .into(),
    })?;
    if saved.is_none() && entity.id == "minecraft:potion" && (3463..=3700).contains(&data_version) {
        // Pre-component PotionUtils colors the untagged default splash potion magenta.
        stack.components.insert(
            "minecraft:potion_contents".into(),
            NbtValue::Compound(NbtCompound {
                entries: [("custom_color".into(), NbtValue::Int(0xf800f8))].into(),
            }),
        );
    }
    Some(stack)
}

fn push_stack(stacks: &mut Vec<(ItemStack, i32)>, value: Option<&NbtValue>, data_version: i32) {
    let Some(value) = value else {
        return;
    };
    if !empty_stack(value)
        && let Some(stack) = ItemStack::from_nbt(value, data_version)
    {
        stacks.push((stack, data_version));
    }
}

fn empty_stack(value: &NbtValue) -> bool {
    let NbtValue::Compound(stack) = value else {
        return false;
    };
    !matches!(stack.get("id"), Some(NbtValue::String(id)) if !matches!(id.as_str(), "" | "air" | "minecraft:air"))
        || stack
            .get("count")
            .or_else(|| stack.get("Count"))
            .is_some_and(|count| integer(Some(count)).is_none_or(|count| count <= 0))
}

pub(crate) fn dropped_item_stack(value: &NbtValue, data_version: i32) -> Option<ItemStack> {
    let NbtValue::Compound(compound) = value else {
        return None;
    };
    // The shared stack decoder repairs invalid counts to one for previews. An
    // dropped item with an empty/invalid saved stack must not become visible.
    if integer(compound.get("count").or_else(|| compound.get("Count")))
        .is_none_or(|count| count <= 0)
    {
        return None;
    }
    let stack = ItemStack::from_nbt(value, data_version)?;
    (stack.id != "minecraft:air").then_some(stack)
}

#[cfg(test)]
mod tests {
    use super::frame_orientation;
    use crate::Transform;

    #[test]
    fn frame_orientations_point_the_local_z_axis_at_each_face() {
        let cases = [
            (0, [0.0, -1.0, 0.0]),
            (1, [0.0, 1.0, 0.0]),
            (2, [0.0, 0.0, -1.0]),
            (3, [0.0, 0.0, 1.0]),
            (4, [-1.0, 0.0, 0.0]),
            (5, [1.0, 0.0, 0.0]),
        ];
        for (facing, expected) in cases {
            let actual = frame_orientation(facing).apply_vector([0.0, 0.0, 1.0]);
            for axis in 0..3 {
                assert!((actual[axis] - expected[axis]).abs() < 1e-9);
            }
        }
        assert!(Transform::IDENTITY.is_identity());
    }
}
