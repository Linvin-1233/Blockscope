use super::*;

#[test]
fn carried_items_use_ground_display_and_exact_fox_and_dolphin_layer_matrices() {
    use blockscope_entity_mesh::build_attachments;
    use blockscope_item::{ItemDisplayContext, ItemRenderContext, ItemRenderer, ItemStack};
    for id in ["fox", "dolphin"] {
        for baby in [false, true] {
            for sleeping in [false, true] {
                for pitch in [-30.0_f32, 0.0, 30.0] {
                    let hand = stack("probe");
                    let mut animal = entity(
                        id,
                        baby,
                        &[
                            ("equipment", compound(&[("mainhand", hand.clone())])),
                            ("Sleeping", NbtValue::Byte(i8::from(sleeping))),
                        ],
                    );
                    animal.rotation[1] = pitch;
                    let dir = pack(&animal);
                    let model = dir.path().join("assets/minecraft/models/item/probe.json");
                    fs::create_dir_all(model.parent().unwrap()).unwrap();
                    fs::write(model,r##"{"textures":{"all":"item/probe"},"display":{"fixed":{"scale":[3,3,3]},"ground":{"translation":[1,2,3],"scale":[0.5,0.6,0.7]}},"elements":[{"from":[2,3,4],"to":[7,11,13],"faces":{"north":{"texture":"#all"}}}]}"##).unwrap();
                    let item = dir.path().join("assets/minecraft/items/probe.json");
                    fs::create_dir_all(item.parent().unwrap()).unwrap();
                    fs::write(
                        item,
                        r#"{"model":{"type":"minecraft:model","model":"minecraft:item/probe"}}"#,
                    )
                    .unwrap();
                    png(&dir.path().join("assets/minecraft/textures/item/probe.png"));
                    let mut source = AssetSource::new();
                    source.add_dir(dir.path()).unwrap();
                    let (geometry, _) = build(&animal, source);
                    let mut source = AssetSource::new();
                    source.add_dir(dir.path()).unwrap();
                    let mut renderer = ItemRenderer::open(source).unwrap();
                    let stack = ItemStack::from_nbt(&hand, 4903).unwrap();
                    renderer.prepare(&stack, 4903);
                    let items = renderer.snapshot();
                    let reference = items.resolve(
                        &stack,
                        4903,
                        &ItemRenderContext::for_stack(&stack, ItemDisplayContext::Ground),
                    );
                    let resolved = EntityCatalog::builtin().unwrap().resolve(&animal, 4903);
                    let VariantModel::Parts(parts) = &resolved.variant.model else {
                        panic!("parts required")
                    };
                    let attached = build_attachments(
                        &animal,
                        &resolved.state,
                        parts,
                        &geometry.part_transforms,
                        None,
                        Some(&items),
                        None,
                        Transform::IDENTITY,
                        0,
                        0,
                        4903,
                    );
                    assert!(!attached.missing_item);
                    assert_eq!(attached.quads.len(), 1);
                    for vertex in reference.quads[0].vertices {
                        let [x, y, z] = vertex.map(f64::from);
                        let expected = if id == "fox" {
                            let scale = if baby { 0.75 } else { 1.0 };
                            let (mut h, offset) = if baby {
                                (
                                    [0.0, 5.875, 0.125],
                                    if sleeping {
                                        [0.4, -0.26, 0.15]
                                    } else {
                                        [0.06, -0.26, -0.5]
                                    },
                                )
                            } else {
                                (
                                    [-1.0, 7.5, -3.0],
                                    if sleeping {
                                        [0.46, -0.26, 0.22]
                                    } else {
                                        [0.06, -0.27, -0.5]
                                    },
                                )
                            };
                            if sleeping {
                                let change = if baby {
                                    [-2.0, -2.8, -4.0]
                                } else {
                                    [2.0, -2.99, 0.0]
                                };
                                for axis in 0..3 {
                                    h[axis] += change[axis];
                                }
                            }
                            let p = if sleeping {
                                [-16.0 * y, 16.0 * z, 16.0 * x]
                            } else {
                                [16.0 * x, 16.0 * z, 16.0 * y]
                            };
                            let p: [f64; 3] =
                                std::array::from_fn(|axis| scale * (p[axis] + offset[axis] * 16.0));
                            let (s, c) = f64::from(pitch).to_radians().sin_cos();
                            [
                                h[0] + p[0],
                                h[1] + c * p[1] + s * p[2],
                                h[2] - s * p[1] + c * p[2],
                            ]
                        } else {
                            let ratio = f64::from(pitch).abs() / 60.0;
                            let (dy, dz) = if pitch < 0.0 {
                                (1.0 - ratio * 0.5, -1.0 + ratio * 0.5)
                            } else {
                                (1.0 + ratio * 0.8, -1.0 + ratio * 0.2)
                            };
                            [16.0 * x, 24.0 - 16.0 * (dy + y), 16.0 * (dz + z)]
                        };
                        assert!(
                            attached.quads[0].positions.iter().any(|actual| actual
                                .iter()
                                .zip(expected)
                                .all(|(a, b)| (a - b).abs() < 2e-5)),
                            "{id} baby={baby} sleeping={sleeping} pitch={pitch}: {expected:?} vs {:?}",
                            attached.quads[0].positions
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn mooshroom_blocks_keep_pack_geometry_and_all_three_original_layer_matrices() {
    use blockscope_entity_mesh::{build_attachments, collect_block_states};
    use blockscope_material::MaterialSet;
    for brown in [false, true] {
        let mut animal = entity(
            "mooshroom",
            false,
            &[(
                "Type",
                NbtValue::String(if brown { "brown" } else { "red" }.into()),
            )],
        );
        animal.rotation[1] = 30.0;
        let dir = pack(&animal);
        let kind = if brown { "brown" } else { "red" };
        let state = dir
            .path()
            .join(format!("assets/minecraft/blockstates/{kind}_mushroom.json"));
        fs::create_dir_all(state.parent().unwrap()).unwrap();
        fs::write(
            state,
            format!(r#"{{"variants":{{"":{{"model":"minecraft:block/{kind}_probe"}}}}}}"#),
        )
        .unwrap();
        let model = dir
            .path()
            .join(format!("assets/minecraft/models/block/{kind}_probe.json"));
        fs::create_dir_all(model.parent().unwrap()).unwrap();
        fs::write(model,r##"{"textures":{"all":"block/probe"},"elements":[{"from":[2,3,4],"to":[7,11,13],"faces":{"north":{"texture":"#all"}}}]}"##).unwrap();
        png(&dir.path().join("assets/minecraft/textures/block/probe.png"));
        let mut source = AssetSource::new();
        source.add_dir(dir.path()).unwrap();
        let (geometry, _) = build(&animal, source);
        let scene = scene(animal.clone());
        let states = collect_block_states(&scene, EntityCatalog::builtin().unwrap());
        assert_eq!(
            states,
            vec![BlockStateKey::simple(format!("minecraft:{kind}_mushroom"))]
        );
        let mut source = AssetSource::new();
        source.add_dir(dir.path()).unwrap();
        let materials = MaterialSet::open(source).unwrap().snapshot(states.clone());
        let resolved = EntityCatalog::builtin().unwrap().resolve(&animal, 4903);
        let VariantModel::Parts(parts) = &resolved.variant.model else {
            panic!("parts required")
        };
        let result = build_attachments(
            &animal,
            &resolved.state,
            parts,
            &geometry.part_transforms,
            Some(&materials),
            None,
            None,
            Transform::IDENTITY,
            0,
            0,
            4903,
        );
        assert!(!result.missing_block);
        assert_eq!(result.quads.len(), 3);
        let reference = &materials.resolve(&states[0]).model.quads[0];
        let rotate = |p: [f64; 3], degrees: f64| {
            let (s, c) = degrees.to_radians().sin_cos();
            [c * p[0] + s * p[2], p[1], -s * p[0] + c * p[2]]
        };
        for vertex in reference.vertices {
            let [x, y, z] = vertex.map(f64::from);
            let block = [8.0 - x, y - 8.0, z - 8.0];
            for (index, quad) in result.quads.iter().enumerate() {
                let expected = match index {
                    0 => {
                        let p = rotate(block, -48.0);
                        [p[0] + 3.2, p[1] + 29.6, p[2] + 8.0]
                    }
                    1 => {
                        let p = rotate(block, -48.0);
                        let p = rotate([p[0] + 1.6, p[1], p[2] - 9.6], 42.0);
                        [p[0] + 3.2, p[1] + 29.6, p[2] + 8.0]
                    }
                    _ => {
                        let p = rotate(block, -78.0);
                        let p = [p[0], p[1] + 11.2, p[2] - 3.2];
                        let (s, c) = 30.0_f64.to_radians().sin_cos();
                        [p[0], 20.0 + c * p[1] + s * p[2], -8.0 - s * p[1] + c * p[2]]
                    }
                };
                assert!(
                    quad.positions.iter().any(|actual| actual
                        .iter()
                        .zip(expected)
                        .all(|(a, b)| (a - b).abs() < 2e-5)),
                    "mushroom {index}: {expected:?} vs {:?}",
                    quad.positions
                );
            }
        }
        let baby = entity(
            "mooshroom",
            true,
            &[("Type", NbtValue::String(kind.into()))],
        );
        let baby = EntityCatalog::builtin().unwrap().resolve(&baby, 4903);
        let VariantModel::Parts(parts) = &baby.variant.model else {
            panic!("parts required")
        };
        assert!(parts.attachments.is_empty());
    }
}
