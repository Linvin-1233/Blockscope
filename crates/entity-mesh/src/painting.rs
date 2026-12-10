use crate::Transform;
use crate::geometry::texture_layer;
use crate::quad::EntityQuad;
use blockscope_material::{EntityMaterialKind, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::{NO_TEXTURE, RenderLayer};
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
    let orientation = Transform::rotation_y(180.0 - facing_value(entity) as f64 * 90.0);
    let transform = orientation.then(Transform::translation(world));
    let surface = |slot: usize| {
        let entry = material.textures.get(slot);
        let texture = entry
            .and_then(|t| t.texture)
            .and_then(|id| id.checked_add(texture_offset));
        let color = entry.map(|t| t.tint).unwrap_or(material.fallback_color);
        let layer = texture
            .and_then(|id| textures.get(id))
            .map(texture_layer)
            .unwrap_or(RenderLayer::Opaque);
        (texture.unwrap_or(NO_TEXTURE), color, layer)
    };
    let front = surface(0);
    let back = surface(1);
    let mut quads = Vec::new();
    let mut push = |positions, normal, uv, (texture, color, layer)| {
        let mut quad = EntityQuad::new(positions, normal, uv, texture, color, layer, true);
        quad.transform(transform);
        quads.push(quad);
    };
    // Vanilla repeats the backing once per block; only the outside has edges.
    let z = 1.0 / 32.0;
    for x in 0..width as u32 {
        for y in 0..height as u32 {
            let x0 = x as f64 - width / 2.0;
            let x1 = x0 + 1.0;
            let y0 = y as f64 - height / 2.0;
            let y1 = y0 + 1.0;
            let u0 = ((width - x as f64) / width) as f32;
            let u1 = ((width - (x + 1) as f64) / width) as f32;
            let v0 = ((height - y as f64) / height) as f32;
            let v1 = ((height - (y + 1) as f64) / height) as f32;
            push(
                [[x1, y0, -z], [x0, y0, -z], [x0, y1, -z], [x1, y1, -z]],
                [0.0, 0.0, -1.0],
                [[u1, v0], [u0, v0], [u0, v1], [u1, v1]],
                front,
            );
            push(
                [[x1, y1, z], [x0, y1, z], [x0, y0, z], [x1, y0, z]],
                [0.0, 0.0, 1.0],
                [[1.0, 0.0], [0.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
                back,
            );
            let edge_uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 0.0625], [0.0, 0.0625]];
            if y + 1 == height as u32 {
                push(
                    [[x1, y1, -z], [x0, y1, -z], [x0, y1, z], [x1, y1, z]],
                    [0.0, 1.0, 0.0],
                    edge_uv,
                    back,
                );
            }
            if y == 0 {
                push(
                    [[x1, y0, z], [x0, y0, z], [x0, y0, -z], [x1, y0, -z]],
                    [0.0, -1.0, 0.0],
                    edge_uv,
                    back,
                );
            }
            let edge_uv = [[0.0625, 0.0], [0.0625, 1.0], [0.0, 1.0], [0.0, 0.0]];
            if x + 1 == width as u32 {
                push(
                    [[x1, y1, z], [x1, y0, z], [x1, y0, -z], [x1, y1, -z]],
                    [1.0, 0.0, 0.0],
                    edge_uv,
                    back,
                );
            }
            if x == 0 {
                push(
                    [[x0, y1, -z], [x0, y0, -z], [x0, y0, z], [x0, y1, z]],
                    [-1.0, 0.0, 0.0],
                    edge_uv,
                    back,
                );
            }
        }
    }
    quads
}

fn facing_value(entity: &Entity) -> i64 {
    integer(
        entity
            .data
            .get("Facing")
            .or_else(|| entity.data.get("facing")),
    )
    .unwrap_or(0)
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

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_nbt::NbtCompound;

    fn entity(data: NbtCompound) -> Entity {
        Entity {
            id: "minecraft:painting".to_string(),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data,
        }
    }

    #[test]
    fn accepts_uppercase_and_lowercase_facing_tags() {
        for key in ["Facing", "facing"] {
            let mut data = NbtCompound::default();
            data.insert(key.to_string(), NbtValue::Byte(1));
            assert_eq!(facing_value(&entity(data)), 1);
        }
    }
}
