use crate::Transform;
use crate::geometry::texture_layer;
use crate::quad::EntityQuad;
use blockscope_material::{EntityMaterialKind, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::{NO_TEXTURE, RenderLayer, Rgba};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;

pub fn painting_quads(
    entity: &Entity,
    material: &ResolvedEntityMaterial,
    textures: &TextureSet,
    texture_offset: u16,
    world: [f64; 3],
) -> Vec<EntityQuad> {
    let (width, height) = match material.kind {
        EntityMaterialKind::Painting { width, height } => (width as f64, height as f64),
        _ => (1.0, 1.0),
    };
    let half_width = width * 0.5;
    let half_height = height * 0.5;
    let facing = integer(entity.data.get("Facing")).unwrap_or(0);
    let orientation = Transform::rotation_y(180.0 - facing as f64 * 90.0);
    let transform = orientation.then(Transform::translation(world));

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
    let layer = texture
        .and_then(|id| textures.get(id))
        .map(texture_layer)
        .unwrap_or(RenderLayer::Opaque);

    let mut quads = Vec::with_capacity(2);
    // Front face at -Z so the vanilla `180 - facing * 90` rotation points it
    // toward the requested direction.
    let mut front = EntityQuad::new(
        [
            [-half_width, -half_height, -0.03125],
            [-half_width, half_height, -0.03125],
            [half_width, half_height, -0.03125],
            [half_width, -half_height, -0.03125],
        ],
        [0.0, 0.0, -1.0],
        [[0.0, 1.0], [0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
        texture.unwrap_or(NO_TEXTURE),
        if texture.is_some() {
            color
        } else {
            material.fallback_color
        },
        layer,
        true,
    );
    front.transform(transform);
    quads.push(front);

    let mut back = EntityQuad::new(
        [
            [-half_width, -half_height, 0.03125],
            [half_width, -half_height, 0.03125],
            [half_width, half_height, 0.03125],
            [-half_width, half_height, 0.03125],
        ],
        [0.0, 0.0, 1.0],
        [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]],
        NO_TEXTURE,
        Rgba::rgb(0x6B, 0x4A, 0x2F),
        RenderLayer::Opaque,
        true,
    );
    back.transform(transform);
    quads.push(back);
    quads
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
