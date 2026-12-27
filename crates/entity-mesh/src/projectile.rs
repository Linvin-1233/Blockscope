use crate::{EntityQuad, Transform};
use blockscope_entity::ResolvedEntity;
use blockscope_material::ResolvedEntityMaterial;
use blockscope_mesh::{NO_TEXTURE, RenderLayer};

pub(crate) fn root(entity: &ResolvedEntity, world: [f64; 3]) -> Option<Transform> {
    let roll = match entity.entity_type.id.as_str() {
        "minecraft:arrow" | "minecraft:spectral_arrow" => f64::from(entity.pose.pitch),
        "minecraft:trident" => f64::from(entity.pose.pitch) + 90.0,
        _ => return None,
    };
    Some(
        Transform::scale([1.0 / 16.0; 3])
            .then(Transform::rotation_z(roll))
            .then(Transform::rotation_y(f64::from(entity.pose.yaw) - 90.0))
            .then(Transform::translation(world)),
    )
}

pub(crate) fn legacy_arrow(
    entity: &ResolvedEntity,
    material: &ResolvedEntityMaterial,
    texture_offset: u16,
    world: [f64; 3],
) -> Vec<EntityQuad> {
    let Some(root) = root(entity, world) else {
        return Vec::new();
    };
    let texture = material.textures.first();
    let id = texture
        .and_then(|t| t.texture)
        .and_then(|id| id.checked_add(texture_offset));
    let color = texture.map(|t| t.tint).unwrap_or(material.fallback_color);
    let mut quads = Vec::new();
    // ArrowRenderer (1.20.1): translate -4 source pixels, scale 0.05625,
    // roll 45 degrees, then four one-sided fins and two end-cap faces.
    let base = Transform::translation([-4.0, 0.0, 0.0])
        .then(Transform::scale([0.9; 3]))
        .then(Transform::rotation_x(45.0));
    let mut push = |positions, normal, uv, transform| {
        let mut quad = EntityQuad::new(
            positions,
            normal,
            uv,
            id.unwrap_or(NO_TEXTURE),
            color,
            RenderLayer::Cutout,
            true,
        );
        quad.transform(transform);
        quads.push(quad);
    };
    let cap = [
        [-7.0, -2.0, -2.0],
        [-7.0, -2.0, 2.0],
        [-7.0, 2.0, 2.0],
        [-7.0, 2.0, -2.0],
    ];
    let uv = [
        [0.0, 0.15625],
        [0.15625, 0.15625],
        [0.15625, 0.3125],
        [0.0, 0.3125],
    ];
    push(cap, [-1.0, 0.0, 0.0], uv, base.then(root));
    let mut cap = cap;
    cap.reverse();
    let mut uv = uv;
    uv.reverse();
    push(cap, [1.0, 0.0, 0.0], uv, base.then(root));
    for angle in [90.0, 180.0, 270.0, 360.0] {
        let transform = Transform::rotation_x(angle).then(base).then(root);
        push(
            [
                [-8.0, -2.0, 0.0],
                [8.0, -2.0, 0.0],
                [8.0, 2.0, 0.0],
                [-8.0, 2.0, 0.0],
            ],
            [0.0, 0.0, 1.0],
            [[0.0, 0.0], [0.5, 0.0], [0.5, 0.15625], [0.0, 0.15625]],
            transform,
        );
    }
    quads
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PartsInput, build_parts};
    use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
    use blockscope_material::{EntityMaterialKind, TextureSet};
    use blockscope_mesh::Rgba;
    use blockscope_scene::Entity;

    fn entity(id: &str, rotation: [f32; 2]) -> ResolvedEntity {
        let entity = Entity {
            id: id.into(),
            local_pos: [0.0; 3],
            rotation,
            motion: None,
            data: Default::default(),
        };
        blockscope_entity::EntityCatalog::builtin()
            .unwrap()
            .resolve(&entity, 4903)
    }

    #[test]
    fn saved_arrow_pitch_and_heading_point_along_projectile_axes() {
        for (rotation, expected) in [
            ([0.0, 0.0], [0.0, 0.0, 1.0]),
            ([90.0, 0.0], [1.0, 0.0, 0.0]),
            ([0.0, 90.0], [0.0, 1.0, 0.0]),
        ] {
            let actual = root(&entity("minecraft:arrow", rotation), [0.0; 3])
                .unwrap()
                .apply_point([16.0, 0.0, 0.0]);
            for axis in 0..3 {
                assert!((actual[axis] - expected[axis]).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn modern_arrow_fins_sample_the_atlas_edges_at_the_tail_and_center_at_the_tip() {
        let catalog = EntityCatalog::builtin().unwrap();
        for id in ["minecraft:arrow", "minecraft:spectral_arrow"] {
            let entity = Entity {
                id: id.into(),
                local_pos: [0.0; 3],
                rotation: [0.0; 2],
                motion: None,
                data: Default::default(),
            };
            let resolved = catalog.resolve(&entity, 4903);
            let (ResolvedModel::Parts { family }, VariantModel::Parts(parts)) =
                (&resolved.model, &resolved.variant.model)
            else {
                panic!("{id} should use the baked parts model");
            };
            let material = ResolvedEntityMaterial {
                entity_id: id.into(),
                variant_id: resolved.variant.id.clone(),
                kind: EntityMaterialKind::Parts,
                textures: Vec::new(),
                fallback_color: Rgba::WHITE,
                known: true,
            };
            let output = build_parts(&PartsInput {
                entity: &entity,
                state: &resolved.state,
                family,
                parts,
                material: &material,
                pose: &resolved.pose,
                textures: &TextureSet::default(),
                texture_offset: 0,
                root: Transform::IDENTITY,
            });
            // After the two baked X rotations, the north faces point up and
            // use the left atlas half; the south faces point down and use the right half.
            for (normal_y, tail_u) in [(1.0, 0.0), (-1.0, 1.0)] {
                let faces: Vec<_> = output
                    .quads
                    .iter()
                    .filter(|quad| quad.normal[1].signum() == normal_y && quad.normal[0] == 0.0)
                    .collect();
                assert_eq!(faces.len(), 2, "{id}: expected both fins");
                for quad in faces {
                    for (position, [u, _]) in quad.positions.into_iter().zip(quad.uv) {
                        let expected_u = if position[0] < 0.0 { tail_u } else { 0.5 };
                        assert_eq!(u, expected_u, "{id} {:?} {position:?}", quad.normal);
                    }
                }
            }
        }
    }

    #[test]
    fn trident_pole_uses_extra_quarter_turn_before_heading() {
        let point = root(&entity("minecraft:trident", [0.0, 0.0]), [2.0, 3.0, 4.0])
            .unwrap()
            .apply_point([0.0, 16.0, 0.0]);
        assert!((point[2] - 3.0).abs() < 1e-9);
        assert!((point[1] - 3.0).abs() < 1e-9);
    }
}
