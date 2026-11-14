use crate::Transform;
use crate::geometry::texture_layer;
use crate::quad::EntityQuad;
use blockscope_entity::{BillboardVariant, EntityState};
use blockscope_material::{EntityMaterialKind, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::{BillboardMode, NO_TEXTURE, RenderLayer, Rgba};

pub fn billboard_quads(
    variant: &BillboardVariant,
    state: &EntityState,
    material: &ResolvedEntityMaterial,
    textures: &TextureSet,
    texture_offset: u16,
    root: Transform,
) -> EntityQuad {
    let (width, height) = match material.kind {
        EntityMaterialKind::Billboard { width, height } => (f64::from(width), f64::from(height)),
        _ => (1.0, 1.0),
    };
    let half_width = width * 0.5;
    let half_height = height * 0.5;
    let texture = material.textures.first().and_then(|texture| {
        texture
            .texture
            .and_then(|id| id.checked_add(texture_offset))
    });
    let color = material
        .textures
        .first()
        .map(|texture| texture.tint)
        .unwrap_or(Rgba::WHITE);
    let layer = variant
        .layer
        .or_else(|| texture.and_then(|id| textures.get(id)).map(texture_layer))
        .unwrap_or(RenderLayer::Opaque);
    let mut quad = EntityQuad::new(
        [
            [-half_width, -half_height, 0.0],
            [half_width, -half_height, 0.0],
            [half_width, half_height, 0.0],
            [-half_width, half_height, 0.0],
        ],
        [0.0, 0.0, 1.0],
        sprite_uvs(state),
        texture.unwrap_or(NO_TEXTURE),
        if texture.is_some() {
            color
        } else {
            material.fallback_color
        },
        layer,
        false,
    )
    .with_billboard(BillboardMode::Center);
    let root = root.then(Transform::translation(variant.offset.map(f64::from)));
    quad.transform(root);
    quad
}

fn sprite_uvs(state: &EntityState) -> [[f32; 2]; 4] {
    let EntityState::ExperienceOrb(orb) = state else {
        return [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    };
    let icon = orb.icon();
    let u0 = (icon % 4) as f32 * 0.25;
    let v0 = (icon / 4) as f32 * 0.25;
    let u1 = u0 + 0.25;
    let v1 = v0 + 0.25;
    [[u0, v1], [u1, v1], [u1, v0], [u0, v0]]
}
