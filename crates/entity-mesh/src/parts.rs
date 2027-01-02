use crate::Transform;
use crate::geometry::{BoxSurface, box_quads, texture_layer};
use crate::quad::EntityQuad;
use blockscope_entity::{
    EntityState, ModelBox, ModelFamily, ModelPart, PartsVariant, Predicate, ResolvedPose,
};
use blockscope_material::{EntityTexturePass, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::{NO_TEXTURE, RenderLayer};
use blockscope_scene::Entity;
use std::collections::BTreeMap;

pub struct PartsInput<'a> {
    pub entity: &'a Entity,
    pub state: &'a EntityState,
    pub family: &'a ModelFamily,
    pub parts: &'a PartsVariant,
    pub material: &'a ResolvedEntityMaterial,
    pub pose: &'a ResolvedPose,
    pub textures: &'a TextureSet,
    pub texture_offset: u16,
    pub root: Transform,
}

#[derive(Debug, Default)]
pub struct PartsOutput {
    pub quads: Vec<EntityQuad>,
    pub boxes: u64,
    pub missing_textures: u64,
    pub part_transforms: BTreeMap<String, Transform>,
}

pub fn build_parts(input: &PartsInput<'_>) -> PartsOutput {
    build_parts_cached(input, &mut PartLayers::default())
}

// A record visitor uses one immutable merged texture set. Avoid rescanning the
// entire alpha plane for each box, including boxes of subsequent placements.
#[derive(Default)]
pub(crate) struct PartLayers([Option<(u16, RenderLayer)>; 8]);

impl PartLayers {
    fn get(&mut self, textures: &TextureSet, id: u16) -> RenderLayer {
        let index = usize::from(id) % self.0.len();
        let slot = &mut self.0[index];
        if let Some((cached, layer)) = *slot
            && cached == id
        {
            return layer;
        }
        let layer = textures.get(id).map_or(RenderLayer::Opaque, texture_layer);
        *slot = Some((id, layer));
        layer
    }
}

pub(crate) fn build_parts_cached(input: &PartsInput<'_>, layers: &mut PartLayers) -> PartsOutput {
    let mut output = PartsOutput::default();
    for part in &input.family.parts {
        visit_part(
            input,
            part,
            [0.0; 3],
            input.root,
            true,
            None,
            None,
            layers,
            &mut output,
        );
    }
    for overlay in &input.parts.texture_overlays {
        let present = input
            .material
            .textures
            .get(overlay.texture)
            .is_some_and(|texture| texture.texture.is_some());
        if !present {
            continue;
        }
        for part in &input.family.parts {
            visit_part(
                input,
                part,
                [0.0; 3],
                input.root,
                true,
                Some(overlay.texture),
                overlay.layer,
                layers,
                &mut output,
            );
        }
    }
    let explosion = input
        .material
        .textures
        .get(2)
        .and_then(|texture| texture.texture)
        .and_then(|texture| texture.checked_add(input.texture_offset))
        .filter(|&texture| {
            matches!(
                input.textures.entity_texture_pass(texture),
                Some(EntityTexturePass::DragonExplosion { .. })
            )
        });
    if let Some(texture) = explosion {
        let mut pass: Vec<_> = output
            .quads
            .iter()
            .filter(|quad| {
                input.textures.entity_texture_pass(quad.texture)
                    == Some(EntityTexturePass::DragonDecal)
            })
            .cloned()
            .collect();
        for quad in &mut pass {
            quad.texture = texture;
            quad.shade = false;
        }
        pass.append(&mut output.quads);
        output.quads = pass;
    }
    output
}

#[allow(clippy::too_many_arguments)]
fn visit_part(
    input: &PartsInput<'_>,
    part: &ModelPart,
    parent_pivot: [f64; 3],
    parent_transform: Transform,
    parent_visible: bool,
    texture_override: Option<usize>,
    layer_override: Option<RenderLayer>,
    layers: &mut PartLayers,
    output: &mut PartsOutput,
) {
    // Hidden models still provide hand and equipment anchors, including descendants.
    let part_visible = parent_visible
        && !input.pose.hidden_parts.contains(&part.name)
        && visible(part.visible_when.as_ref(), input.entity) != Some(false);

    let pivot = part.pivot.map(f64::from);
    let mut rotation = input
        .pose
        .part_rotations
        .get(&part.name)
        .copied()
        .unwrap_or(part.rotation);
    if input.pose.head_part.as_deref() == Some(part.name.as_str()) {
        rotation[0] -= input.pose.pitch;
    }
    let mut offset = input
        .pose
        .part_translations
        .get(&part.name)
        .copied()
        .unwrap_or([0.0; 3])
        .map(f64::from);
    if let EntityState::Shulker(shulker) = input.state
        && part.name == "lid"
    {
        offset[1] += f64::from(shulker.lid_translation());
        rotation[1] += shulker.lid_yaw();
    }
    let rotation = rotation.map(f64::from);
    let local = Transform::scale(part.scale.map(f64::from))
        .then(Transform::rotation_xyz(rotation))
        .then(Transform::translation([
            pivot[0] - parent_pivot[0] + offset[0],
            pivot[1] - parent_pivot[1] + offset[1],
            pivot[2] - parent_pivot[2] + offset[2],
        ]));
    let part_transform = local.then(parent_transform);
    let box_transform =
        Transform::translation([-pivot[0], -pivot[1], -pivot[2]]).then(part_transform);
    output
        .part_transforms
        .insert(part.name.clone(), part_transform);

    for model_box in &part.boxes {
        let texture_index = texture_override.unwrap_or(model_box.texture);
        let eyes = input
            .material
            .textures
            .get(texture_index)
            .is_some_and(|texture| {
                texture.path.ends_with("_eyes") || texture.path.ends_with("/eyes")
            });
        // The experimental Breeze renders eyes and wind independently of its
        // body, even though the eyes share the body's atlas.
        let experimental_breeze_layer = input.family.id == "breeze_experimental"
            && texture_override.is_none()
            && matches!(texture_index, 1 | 2);
        if !part_visible
            || (input.pose.body_hidden
                && !part.name.starts_with("armor_")
                && !part.name.starts_with("animal_armor_")
                && !part.name.starts_with("animal_saddle_")
                && !eyes
                && !experimental_breeze_layer)
            || visible(model_box.visible_when.as_ref(), input.entity) == Some(false)
        {
            continue;
        }
        let Some(surface) = surface_for_box(
            input,
            model_box,
            texture_override,
            layer_override,
            layers,
            output,
        ) else {
            continue;
        };
        let texture_size = input
            .family
            .texture_sizes
            .get(&model_box.texture)
            .copied()
            .unwrap_or(input.family.texture_size);
        let mut quads = box_quads(model_box, texture_size, surface);
        let dragon_eyes = matches!(
            input.textures.entity_texture_pass(surface.texture),
            Some(EntityTexturePass::DragonEyes { .. })
        );
        for quad in &mut quads {
            if dragon_eyes {
                quad.shade = false;
            }
            if input.family.id == "arrow" {
                // ArrowRenderer uses the baked layer without the living-model
                // Y flip: the minimum local Y is the first row on every face.
                quad.uv.swap(0, 1);
                quad.uv.swap(2, 3);
                if quad.normal[2] != 0.0 {
                    // Each fin samples its atlas half from the tail edge to
                    // the shared tip at U=0.5.
                    quad.uv.reverse();
                }
            }
            quad.transform(box_transform);
        }
        output.quads.extend(quads);
        output.boxes += 1;
    }

    for child in &part.children {
        visit_part(
            input,
            child,
            pivot,
            part_transform,
            part_visible,
            texture_override,
            layer_override,
            layers,
            output,
        );
    }
}

fn visible(predicate: Option<&Predicate>, entity: &Entity) -> Option<bool> {
    predicate.map(|predicate| predicate.evaluate(entity))
}

fn surface_for_box(
    input: &PartsInput<'_>,
    model_box: &ModelBox,
    texture_override: Option<usize>,
    layer_override: Option<RenderLayer>,
    layers: &mut PartLayers,
    output: &mut PartsOutput,
) -> Option<BoxSurface> {
    let texture_index = texture_override.unwrap_or(model_box.texture);
    let fallback = BoxSurface {
        texture: NO_TEXTURE,
        color: input.material.fallback_color,
        layer: layer_override
            .or(model_box.layer)
            .unwrap_or(RenderLayer::Opaque),
    };
    let Some(entity_texture) = input.material.textures.get(texture_index) else {
        output.missing_textures += 1;
        return Some(fallback);
    };
    let Some(texture) = entity_texture.texture else {
        if entity_texture.optional {
            return None;
        }
        output.missing_textures += 1;
        return Some(fallback);
    };
    let Some(texture) = texture.checked_add(input.texture_offset) else {
        output.missing_textures += 1;
        return Some(fallback);
    };
    let layer = input.textures.entity_texture_pass(texture).map_or_else(
        || {
            layer_override
                .or(model_box.layer)
                .unwrap_or_else(|| layers.get(input.textures, texture))
        },
        EntityTexturePass::layer,
    );
    Some(BoxSurface {
        texture,
        color: entity_texture.tint,
        layer,
    })
}
