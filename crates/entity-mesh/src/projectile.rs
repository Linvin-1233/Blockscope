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
    // Immediate-mode ArrowRenderer: translate -4 source pixels, scale 0.05625,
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
    // Vanilla reverses the cap winding and keeps the UV corner order.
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
    fn baked_arrow_planes_keep_vanillas_geometry_and_uv_orientation() {
        let catalog = EntityCatalog::builtin().unwrap();
        for (id, version) in [
            ("minecraft:arrow", 4080),
            ("minecraft:spectral_arrow", 4554),
            ("minecraft:arrow", 4903),
            ("minecraft:spectral_arrow", 5023),
        ] {
            let entity = Entity {
                id: id.into(),
                local_pos: [0.0; 3],
                rotation: [0.0; 2],
                motion: None,
                data: Default::default(),
            };
            let resolved = catalog.resolve(&entity, version);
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
            assert_eq!(output.quads.len(), 6, "{id}/{version}");
            for normal_y in [-1.0, 1.0] {
                let fins = output
                    .quads
                    .iter()
                    .filter(|quad| quad.normal[0] == 0.0 && quad.normal[1].signum() == normal_y)
                    .count();
                assert_eq!(fins, 2, "{id}/{version}: fins facing Y sign {normal_y}");
            }
            for quad in output.quads {
                let cap = quad.normal[0] != 0.0;
                // Undo only the baked cross-plane or cap rotation, leaving the
                // scaled coordinates and the exact UVs paired at each corner.
                let roll = if !cap && quad.normal[1].signum() == quad.normal[2].signum() {
                    -135.0
                } else {
                    -45.0
                };
                for (position, uv) in quad.positions.into_iter().zip(quad.uv) {
                    let [x, y, z] = Transform::rotation_x(roll).apply_point(position);
                    assert!((y.abs() - 1.8).abs() < 1e-6, "{id}/{version}");
                    let expected_uv = if cap {
                        assert!((x + 9.9).abs() < 1e-6 && (z.abs() - 1.8).abs() < 1e-6);
                        let u = match (quad.normal[0] > 0.0, z > 0.0) {
                            (true, true) => 0.3125,
                            (false, true) => 0.0,
                            (_, false) => 0.15625,
                        };
                        [u, if y < 0.0 { 0.15625 } else { 0.3125 }]
                    } else {
                        let expected_x = if x < 0.0 { -10.8 } else { 3.6 };
                        assert!((x - expected_x).abs() < 1e-6 && z.abs() < 1e-6);
                        let u = if x > 0.0 {
                            0.5
                        } else if quad.normal[1] > 0.0 {
                            0.0
                        } else {
                            1.0
                        };
                        [u, if y < 0.0 { 0.0 } else { 0.15625 }]
                    };
                    assert_eq!(uv, expected_uv, "{id}/{version}, local {x} {y} {z}");
                }
            }
        }
    }

    #[test]
    fn immediate_arrow_faces_share_the_fin_strip_and_flip_only_the_second_cap_v() {
        let catalog = EntityCatalog::builtin().unwrap();
        for (id, version) in [
            ("minecraft:arrow", 3463),
            ("minecraft:spectral_arrow", 3955),
        ] {
            let entity = Entity {
                id: id.into(),
                local_pos: [0.0; 3],
                rotation: [90.0, 0.0],
                motion: None,
                data: Default::default(),
            };
            let resolved = catalog.resolve(&entity, version);
            assert!(matches!(resolved.model, ResolvedModel::Billboard));
            let material = ResolvedEntityMaterial {
                entity_id: id.into(),
                variant_id: resolved.variant.id.clone(),
                kind: EntityMaterialKind::Billboard {
                    width: 0.5,
                    height: 0.5,
                },
                textures: Vec::new(),
                fallback_color: Rgba::WHITE,
                known: true,
            };
            let quads = legacy_arrow(&resolved, &material, 0, [0.0; 3]);
            assert_eq!(quads.len(), 6);
            for quad in quads {
                let cap = quad.normal[0] != 0.0;
                let roll = if cap {
                    -45.0
                } else {
                    quad.normal[1].atan2(quad.normal[2]).to_degrees()
                };
                for (position, uv) in quad.positions.into_iter().zip(quad.uv) {
                    let [x, y, z] = Transform::rotation_x(roll).apply_point(position);
                    let expected = if cap {
                        assert!((x + 0.61875).abs() < 1e-9);
                        let first_row = (y < 0.0) == (quad.normal[0] < 0.0);
                        [
                            if z < 0.0 { 0.0 } else { 0.15625 },
                            if first_row { 0.15625 } else { 0.3125 },
                        ]
                    } else {
                        let expected_x = if x < 0.0 { -0.675 } else { 0.225 };
                        assert!((x - expected_x).abs() < 1e-9);
                        [
                            if x < 0.0 { 0.0 } else { 0.5 },
                            if y < 0.0 { 0.0 } else { 0.15625 },
                        ]
                    };
                    assert_eq!(uv, expected, "{id}/{version}, local {x} {y} {z}");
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
