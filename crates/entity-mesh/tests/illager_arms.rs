use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
use blockscope_entity_mesh::{PartsInput, PartsOutput, Transform, build_parts};
use blockscope_material::{EntityMaterialKind, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

fn arms(id: &str, version: i32) -> PartsOutput {
    let entity = Entity {
        id: id.into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: Default::default(),
    };
    arm_parts(&entity, version, true)
}

fn arm_parts(entity: &Entity, version: i32, crossed: bool) -> PartsOutput {
    let mut resolved = EntityCatalog::builtin().unwrap().resolve(entity, version);
    if crossed {
        // Audit shared geometry even when this entity selects independent arms.
        resolved.pose.hidden_parts.remove("arms");
    }
    let ResolvedModel::Parts { family } = resolved.model else {
        panic!("parts required")
    };
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts required")
    };
    let mut family = (*family).clone();
    family.parts.retain(|p| {
        if crossed {
            p.name == "arms"
        } else {
            p.name.ends_with("_arm")
        }
    });
    let material = ResolvedEntityMaterial {
        entity_id: entity.id.clone(),
        variant_id: "default".into(),
        kind: EntityMaterialKind::Parts,
        textures: Vec::new(),
        fallback_color: Rgba::WHITE,
        known: true,
    };
    build_parts(&PartsInput {
        entity,
        state: &resolved.state,
        family: &family,
        parts,
        material: &material,
        pose: &resolved.pose,
        textures: &TextureSet::new(),
        texture_offset: 0,
        root: Transform::scale([f64::from(resolved.pose.scale); 3]),
    })
}

#[test]
fn pillager_independent_arm_vertices_and_uvs_match_original_neutral_and_hold_poses() {
    for holding in [false, true] {
        let mut entity = Entity {
            id: "minecraft:pillager".into(),
            local_pos: [0.0; 3],
            rotation: [0.0, -12.7958],
            motion: None,
            data: Default::default(),
        };
        if holding {
            entity.data.entries.insert(
                "HandItems".into(),
                NbtValue::List(NbtList::new(
                    NbtTagType::Compound,
                    vec![NbtValue::Compound(NbtCompound {
                        entries: [
                            ("id".into(), NbtValue::String("minecraft:crossbow".into())),
                            ("Count".into(), NbtValue::Byte(1)),
                        ]
                        .into(),
                    })],
                )),
            );
        }
        for version in [3465, 4671, 4903, 5023] {
            let output = arm_parts(&entity, version, false);
            assert_eq!(output.boxes, 2);
            let actual: Vec<_> = output.quads.iter().flat_map(|q| q.positions).collect();
            let mut expected = Vec::new();
            for (pivot_x, from_x, hold_x, hold_y) in [
                (-5.0, -3.0, -std::f64::consts::FRAC_PI_2 + 0.1, -0.3f64),
                (5.0, -1.0, -1.5, 0.6f64),
            ] {
                let pitch = f64::from(entity.rotation[1]).to_radians();
                let (sx, cx) = if holding { hold_x + pitch } else { 0.0 }.sin_cos();
                let (sy, cy) = if holding { hold_y } else { 0.0 }.sin_cos();
                for x in [from_x, from_x + 4.0] {
                    for y in [-2.0, 10.0] {
                        for z in [-2.0, 2.0] {
                            let yz = sx * y + cx * z;
                            expected.push([
                                (pivot_x + cy * x + sy * yz) * 0.9375,
                                (24.0 - (2.0 + cx * y - sx * z)) * 0.9375,
                                (-sy * x + cy * yz) * 0.9375,
                            ]);
                        }
                    }
                }
            }
            let close = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 0.0001);
            for p in &expected {
                assert!(actual.iter().any(|a| close(*a, *p)), "missing {p:?}");
            }
            for p in actual {
                assert!(expected.iter().any(|a| close(*a, p)), "unexpected {p:?}");
            }
            assert_eq!(
                output.quads[2]
                    .uv
                    .iter()
                    .map(|p| p[0])
                    .fold(f32::INFINITY, f32::min),
                44.0 / 64.0
            );
            assert_eq!(
                output.quads[2]
                    .uv
                    .iter()
                    .map(|p| p[1])
                    .fold(f32::NEG_INFINITY, f32::max),
                62.0 / 64.0
            );
        }
    }
}

#[test]
fn crossed_arm_vertices_match_original_joint_transform_across_versions() {
    let angle = -0.75f64;
    let (sin, cos) = angle.sin_cos();
    let raw_boxes = [
        ([-8.0, -2.0, -2.0], [4.0, 8.0, 4.0]),
        ([-4.0, 2.0, -2.0], [8.0, 4.0, 4.0]),
        ([4.0, -2.0, -2.0], [4.0, 8.0, 4.0]),
    ];
    let mut expected = Vec::new();
    for (from, size) in raw_boxes {
        for x in [from[0], from[0] + size[0]] {
            for y in [from[1], from[1] + size[1]] {
                for z in [from[2], from[2] + size[2]] {
                    expected.push([
                        x * 0.9375,
                        (24.0 - (3.0 + cos * y - sin * z)) * 0.9375,
                        (-1.0 + sin * y + cos * z) * 0.9375,
                    ]);
                }
            }
        }
    }
    let close = |a: [f64; 3], b: [f64; 3]| (0..3).all(|axis| (a[axis] - b[axis]).abs() < 0.0001);
    for version in [3465, 4671, 4903, 5023] {
        for id in [
            "minecraft:pillager",
            "minecraft:vindicator",
            "minecraft:evoker",
            "minecraft:illusioner",
        ] {
            let output = arms(id, version);
            assert_eq!(output.boxes, 3);
            let actual: Vec<_> = output.quads.iter().flat_map(|q| q.positions).collect();
            for p in &expected {
                assert!(
                    actual.iter().any(|a| close(*a, *p)),
                    "{id} {version} missing {p:?}"
                );
            }
            for p in actual {
                assert!(
                    expected.iter().any(|e| close(*e, p)),
                    "{id} {version} unexpected {p:?}"
                );
            }
        }
    }
}

#[test]
fn crossed_arm_uvs_use_original_four_by_eight_by_four_pixels() {
    for version in [3465, 4671, 4903, 5023] {
        let output = arms("minecraft:pillager", version);
        // Original first arm cube: texOffs(44,22), dimensions (4,8,4).
        let north = &output.quads[2];
        let (min_u, max_u) = north
            .uv
            .iter()
            .map(|uv| uv[0])
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), x| {
                (a.min(x), b.max(x))
            });
        let (min_v, max_v) = north
            .uv
            .iter()
            .map(|uv| uv[1])
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), x| {
                (a.min(x), b.max(x))
            });
        assert_eq!(
            [min_u, max_u, min_v, max_v],
            [48.0 / 64.0, 52.0 / 64.0, 26.0 / 64.0, 34.0 / 64.0],
            "{version}"
        );
    }
}

#[test]
fn renderer_hides_pillager_hat_but_preserves_illusioner_hat() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3465, 4671, 4903, 5023] {
        for name in ["pillager", "vindicator", "evoker", "illusioner"] {
            let entity = Entity {
                id: format!("minecraft:{name}"),
                local_pos: [0.0; 3],
                rotation: [0.0; 2],
                motion: None,
                data: Default::default(),
            };
            let resolved = catalog.resolve(&entity, version);
            assert_eq!(
                resolved.pose.hidden_parts.contains("hat"),
                name != "illusioner",
                "{name} {version}"
            );
        }
    }
}
