use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
use blockscope_entity_mesh::{PartsInput, Transform, build_parts};
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_mesh::BlockCatalog;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::fs;
use std::path::Path;

fn compound(fields: &[(&str, NbtValue)]) -> NbtValue {
    NbtValue::Compound(NbtCompound {
        entries: fields
            .iter()
            .map(|(key, value)| ((*key).into(), value.clone()))
            .collect(),
    })
}
fn stack(id: &str) -> NbtValue {
    compound(&[
        ("id", NbtValue::String(format!("minecraft:{id}"))),
        ("count", NbtValue::Int(1)),
    ])
}
fn entity(id: &str, baby: bool, fields: &[(&str, NbtValue)]) -> Entity {
    let mut data = NbtCompound::default();
    data.insert("Age".into(), NbtValue::Int(if baby { -1 } else { 0 }));
    for (key, value) in fields {
        data.insert((*key).into(), value.clone());
    }
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}
fn scene(entity: Entity) -> Scene {
    scene_version(entity, 4903)
}
fn scene_version(entity: Entity, version: i32) -> Scene {
    Scene::new(
        SceneMetadata {
            minecraft_data_version: version,
            ..Default::default()
        },
        vec![Region {
            name: "main".into(),
            origin: [0; 3],
            size: [1; 3],
            data_version: version,
            palette: vec![BlockStateKey::simple("minecraft:air")],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            block_entities: vec![],
            entities: vec![entity],
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        vec![],
    )
    .unwrap()
}
fn png(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255; 4])
        .unwrap();
}
fn pack(entity: &Entity) -> tempfile::TempDir {
    pack_version(entity, 4903)
}
fn pack_version(entity: &Entity, version: i32) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let resolved = EntityCatalog::builtin().unwrap().resolve(entity, version);
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts required")
    };
    for texture in parts.textures.iter().chain(
        parts
            .texture_selectors
            .iter()
            .flat_map(|selector| selector.cases.values().chain(selector.default.iter())),
    ) {
        png(&dir
            .path()
            .join(format!("assets/minecraft/textures/{texture}.png")));
    }
    dir
}
fn build(
    entity: &Entity,
    source: AssetSource,
) -> (
    blockscope_entity_mesh::PartsOutput,
    Vec<blockscope_material::EntityTexture>,
) {
    build_version(entity, source, 4903)
}
fn build_version(
    entity: &Entity,
    source: AssetSource,
    version: i32,
) -> (
    blockscope_entity_mesh::PartsOutput,
    Vec<blockscope_material::EntityTexture>,
) {
    let materials = EntityMaterialSet::open(source).unwrap();
    let snapshot = materials.snapshot(&scene_version(entity.clone(), version));
    let resolved = snapshot.resolved(entity, version);
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("parts required")
    };
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts required")
    };
    let material = snapshot.resolve(entity, version).unwrap();
    let output = build_parts(&PartsInput {
        entity,
        state: &resolved.state,
        family,
        parts,
        material: &material,
        pose: &resolved.pose,
        textures: snapshot.textures(),
        texture_offset: 0,
        root: Transform::IDENTITY,
    });
    assert_eq!(output.missing_textures, 0);
    (output, material.textures.clone())
}
fn synthetic(
    entity: &Entity,
) -> (
    blockscope_entity_mesh::PartsOutput,
    Vec<blockscope_material::EntityTexture>,
) {
    let dir = pack(entity);
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    build(entity, source)
}
fn close(actual: [f64; 3], expected: [f64; 3]) {
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 2e-5),
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn legacy_llama_baby_turns_its_head_inside_the_scaled_coat_and_decor_groups() {
    for (id, carpet) in [
        ("llama", None),
        ("llama", Some("red_carpet")),
        ("trader_llama", None),
        ("trader_llama", Some("red_carpet")),
    ] {
        let mut animal = entity(id, true, &[]);
        if let Some(carpet) = carpet {
            animal.data.insert("DecorItem".into(), stack(carpet));
        }
        animal.rotation[1] = 30.0;
        let version = 3465;
        let dir = pack_version(&animal, version);
        let mut source = AssetSource::new();
        source.add_dir(dir.path()).unwrap();
        let (geometry, textures) = build_version(&animal, source, version);
        let decor = match (id, carpet) {
            (_, Some(_)) => Some("entity/llama/decor/red"),
            ("trader_llama", _) => Some("entity/llama/decor/trader_llama"),
            _ => None,
        };
        assert_eq!(geometry.boxes, if decor.is_some() { 18 } else { 9 });
        let layers = [("entity/llama/creamy", 0.0)]
            .into_iter()
            .chain(decor.map(|path| (path, 0.5)));
        for (path, grow) in layers {
            // The baked muzzle corner is [-2, 14, -10] relative to the head
            // pivot in Y-up. 1.20.1 rotates it before the outer scale/translation.
            let (sin, cos) = 30.0_f64.to_radians().sin_cos();
            let (y, z) = (14.0 + grow, -10.0 - grow);
            let expected = [
                (-2.0 - grow) * 0.71428573,
                24.0 - 28.0 * 0.64935064 + (cos * y + sin * z) * 0.64935064,
                (-6.0 + 0.22 * 16.0) * 0.7936508 + (-sin * y + cos * z) * 0.7936508,
            ];
            let texture = textures
                .iter()
                .find(|texture| texture.path == path)
                .and_then(|texture| texture.texture)
                .unwrap();
            assert!(
                geometry.quads.iter().any(|quad| quad.texture == texture
                    && quad.positions.iter().any(|actual| actual
                        .iter()
                        .zip(expected)
                        .all(|(a, b)| (a - b).abs() < 2e-5))),
                "{id}: no {path} muzzle corner at {expected:?}"
            );
        }
    }
}

#[test]
fn each_species_saddle_reaches_final_geometry_and_material_not_just_variant_selection() {
    for id in [
        "pig",
        "strider",
        "camel",
        "horse",
        "donkey",
        "mule",
        "skeleton_horse",
        "zombie_horse",
    ] {
        let entity = entity(
            id,
            false,
            &[("equipment", compound(&[("saddle", stack("saddle"))]))],
        );
        let (output, materials) = synthetic(&entity);
        let material = materials
            .iter()
            .find(|m| m.path == format!("entity/equipment/{id}_saddle/saddle"))
            .unwrap();
        assert!(!material.missing, "{id}");
        assert!(
            output
                .quads
                .iter()
                .any(|q| Some(q.texture) == material.texture),
            "{id} saddle has no emitted geometry"
        );
    }
}
#[test]
fn invisible_animals_keep_equipment_but_not_coats_or_collars() {
    for (id, slot, item, path) in [
        (
            "pig",
            "saddle",
            "saddle",
            "entity/equipment/pig_saddle/saddle",
        ),
        (
            "horse",
            "body",
            "diamond_horse_armor",
            "entity/equipment/horse_body/diamond",
        ),
        (
            "wolf",
            "body",
            "wolf_armor",
            "entity/equipment/wolf_body/armadillo_scute",
        ),
    ] {
        let entity = entity(
            id,
            false,
            &[
                ("Invisible", NbtValue::Byte(1)),
                ("equipment", compound(&[(slot, stack(item))])),
            ],
        );
        let (output, materials) = synthetic(&entity);
        let gear = materials
            .iter()
            .find(|material| material.path == path)
            .unwrap()
            .texture
            .unwrap();
        assert!(!output.quads.is_empty(), "{id} equipment disappeared");
        assert!(
            output.quads.iter().all(|quad| quad.texture == gear),
            "{id} invisible body leaked"
        );
    }
}

#[test]
fn one_twenty_one_eleven_baby_gear_reaches_final_mesh_and_uses_older_atlases() {
    for (id, slot, item, path) in [
        (
            "pig",
            "saddle",
            "saddle",
            "entity/equipment/pig_saddle/saddle",
        ),
        (
            "horse",
            "body",
            "copper_horse_armor",
            "entity/equipment/horse_body/copper",
        ),
        (
            "wolf",
            "body",
            "wolf_armor",
            "entity/equipment/wolf_body/armadillo_scute",
        ),
    ] {
        let entity = entity(id, true, &[("equipment", compound(&[(slot, stack(item))]))]);
        let dir = pack_version(&entity, 4671);
        let mut source = AssetSource::new();
        source.add_dir(dir.path()).unwrap();
        let (output, materials) = build_version(&entity, source, 4671);
        let gear = materials
            .iter()
            .find(|material| material.path == path)
            .unwrap()
            .texture
            .unwrap();
        assert!(
            output.quads.iter().any(|quad| quad.texture == gear),
            "{id} baby gear missing"
        );
        assert!(
            materials
                .iter()
                .all(|material| !material.path.ends_with("_baby"))
        );
    }
}

#[test]
fn pig_saddle_preserves_undeformed_uvs_and_exact_inflated_rotated_body_vertices() {
    let entity = entity("pig", false, &[("Saddle", NbtValue::Byte(1))]);
    let (output, materials) = synthetic(&entity);
    let texture = materials
        .iter()
        .find(|m| m.path.contains("pig_saddle"))
        .unwrap()
        .texture
        .unwrap();
    let body = &output
        .quads
        .iter()
        .filter(|q| q.texture == texture)
        .take(6)
        .collect::<Vec<_>>();
    assert_eq!(body.len(), 6);
    // Independently audited PIG_SADDLE body: pivot(0,13,2), Rx(-90),
    // undeformed dimensions10x16x8, deformation0.5, atlas64x64.
    let points = body.iter().flat_map(|q| q.positions).collect::<Vec<_>>();
    assert!(points.iter().any(|p| {
        p.iter()
            .zip([-5.5, 5.5, -8.5])
            .all(|(a, b)| (*a - b).abs() < 2e-5)
    }));
    let widths = body
        .iter()
        .map(|q| {
            let lo = q.uv.iter().map(|uv| uv[0]).fold(f32::INFINITY, f32::min);
            let hi =
                q.uv.iter()
                    .map(|uv| uv[0])
                    .fold(f32::NEG_INFINITY, f32::max);
            hi - lo
        })
        .collect::<Vec<_>>();
    assert!(widths.iter().any(|w| (*w - 10.0 / 64.0).abs() < 1e-6));
    assert!(widths.iter().any(|w| (*w - 8.0 / 64.0).abs() < 1e-6));
}
#[test]
fn legacy_pig_saddles_keep_the_native_atlas_and_age_specific_vertices() {
    for version in [
        3465, 3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189,
    ] {
        for baby in [false, true] {
            let pig = entity("pig", baby, &[("Saddle", NbtValue::Byte(1))]);
            let dir = pack_version(&pig, version);
            let mut source = AssetSource::new();
            source.add_dir(dir.path()).unwrap();
            let (output, materials) = build_version(&pig, source, version);
            let saddle = materials
                .iter()
                .find(|m| m.path == "entity/pig/pig_saddle")
                .unwrap_or_else(|| panic!("missing pig saddle at {version}, baby={baby}"))
                .texture
                .unwrap();
            let expected = if baby {
                [-2.75, 2.75, -4.25]
            } else {
                [-5.5, 5.5, -8.5]
            };
            let gear = output
                .quads
                .iter()
                .filter(|q| q.texture == saddle)
                .collect::<Vec<_>>();
            assert!(gear.iter().flat_map(|q| q.positions).any(|p| {
                p.into_iter()
                    .zip(expected)
                    .all(|(a, b)| (a - b).abs() < 2e-5)
            }));
            // Head remains full-sized in 1.20.1 PigModel; only its body scales.
            let min = gear
                .iter()
                .flat_map(|q| q.positions)
                .map(|p| p[0])
                .fold(f64::INFINITY, f64::min);
            assert!(
                (min + if baby { 4.5 } else { 5.5 }).abs() < 1e-5,
                "body has the widest adult cube; baby head still has half-width4.5"
            );
        }
    }
}

#[test]
fn legacy_fox_pose_reaches_final_vertices_with_historical_baby_scaling() {
    for baby in [false, true] {
        let fox = entity("fox", baby, &[("Sleeping", NbtValue::Byte(1))]);
        let dir = pack_version(&fox, 3465);
        let mut source = AssetSource::new();
        source.add_dir(dir.path()).unwrap();
        let (output, materials) = build_version(&fox, source, 3465);
        assert!(materials.iter().any(|m| m.path == "entity/fox/fox_sleep"));
        close(
            output.part_transforms["head"].apply_point([0.0; 3]),
            if baby {
                [0.75, 3.3825, 0.2625]
            } else {
                [1.0, 4.51, -3.0]
            },
        );
    }
}

#[test]
fn historical_horse_family_live_rest_pivots_apply_before_armor_and_saddles() {
    for (id, scale) in [
        ("horse", 1.1),
        ("donkey", 0.87),
        ("mule", 0.92),
        ("skeleton_horse", 1.0),
        ("zombie_horse", 1.0),
    ] {
        for baby in [false, true] {
            let mount = entity(id, baby, &[("SaddleItem", stack("saddle"))]);
            let dir = pack_version(&mount, 3465);
            let mut source = AssetSource::new();
            source.add_dir(dir.path()).unwrap();
            let (output, _) = build_version(&mount, source, 3465);
            // fbq.prepareMobModel sets body.y=0/10.8 and frontLeg.z=-10.
            close(
                output.part_transforms["body"].apply_point([0.0; 3]),
                [
                    0.0,
                    scale * if baby { 8.6 } else { 24.0 },
                    scale * if baby { 2.5 } else { 5.0 },
                ],
            );
            let leg = if baby {
                "right_front_baby_leg"
            } else {
                "right_front_leg"
            };
            close(
                output.part_transforms[leg].apply_point([0.0; 3]),
                [
                    scale * if baby { -2.0 } else { -4.0 },
                    scale * if baby { 7.0 } else { 10.0 },
                    scale * if baby { -5.0 } else { -10.0 },
                ],
            );
            // Saddle is in the coat pass and follows the corrected body pivot.
            close(
                output.part_transforms["saddle"].apply_point([0.0; 3]),
                output.part_transforms["body"].apply_point([0.0; 3]),
            );
        }
    }
}

#[test]
fn historical_horse_armor_has_exact_root_scaled_body_corners_for_both_ages() {
    for baby in [false, true] {
        let horse = entity(
            "horse",
            baby,
            &[("ArmorItem", stack("diamond_horse_armor"))],
        );
        let dir = pack_version(&horse, 3465);
        let mut source = AssetSource::new();
        source.add_dir(dir.path()).unwrap();
        let (output, materials) = build_version(&horse, source, 3465);
        let armor = materials
            .iter()
            .find(|m| m.path == "entity/horse/armor/horse_armor_diamond")
            .unwrap()
            .texture
            .unwrap();
        let expected = if baby {
            [-2.7775, 8.3325, -6.6275]
        } else {
            [-5.555, 24.145, -13.255]
        };
        assert!(
            output
                .quads
                .iter()
                .filter(|q| q.texture == armor)
                .flat_map(|q| q.positions)
                .any(|p| p
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| (a - b).abs() < 2e-5))
        );
        assert_eq!(
            output.quads.iter().filter(|q| q.texture == armor).count(),
            72,
            "unsaddled armor must not draw saddle cuboids"
        );
    }
}

#[test]
fn baby_cat_collar_scales_vertices_about_its_own_root_and_preserves_head_uvs() {
    for sitting in [false, true] {
        let entity = entity(
            "cat",
            true,
            &[
                ("Owner", NbtValue::IntArray(vec![1, 2, 3, 4])),
                ("Sitting", NbtValue::Byte(i8::from(sitting))),
                ("CollarColor", NbtValue::Int(3)),
            ],
        );
        let (output, materials) = synthetic(&entity);
        let collar = materials
            .iter()
            .find(|m| m.path == "entity/cat/cat_collar_baby")
            .unwrap();
        assert_eq!(collar.tint.to_array(), [58, 179, 218, 255]);
        let anchor = output.part_transforms["animal_collar_head"].apply_point([0.0; 3]);
        let expected_z = if sitting {
            -3.15625 + 0.75 * 1.01
        } else {
            -3.15625
        };
        close(anchor, [0.0, 4.04015978, expected_z]);
        let quads = output
            .quads
            .iter()
            .filter(|q| Some(q.texture) == collar.texture)
            .collect::<Vec<_>>();
        assert!(!quads.is_empty());
        assert!(
            quads
                .iter()
                .flat_map(|q| q.uv)
                .all(|uv| uv[0].is_finite() && uv[1].is_finite())
        );
    }
}
#[test]
fn saved_shell_keeps_body_children_and_exact_adult_and_baby_shell_faces() {
    for baby in [false, true] {
        let entity = entity(
            "armadillo",
            baby,
            &[("state", NbtValue::String("scared".into()))],
        );
        let (output, _) = synthetic(&entity);
        let expected = if baby {
            [-3.3, 0.0, -2.8]
        } else {
            [-5.0, 0.0, -6.0]
        };
        assert!(output.quads.iter().flat_map(|q| q.positions).any(|p| {
            p.into_iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-5)
        }));
        assert!(
            output.part_transforms.contains_key("head"),
            "skipDraw must not hide children"
        );
        assert_eq!(
            output.boxes, 6,
            "shell, two front legs and three retained head/ear cubes only"
        );
        assert_eq!(
            output.quads.len(),
            28,
            "zero-depth ears retain only their two faces"
        );
        let expected = if baby {
            [0.0, 2.1, 1.4]
        } else {
            [0.0, 5.1, -1.8]
        };
        close(
            output.part_transforms["head"].apply_point([0.0; 3]),
            expected,
        );
    }
}
#[test]
fn wolf_dye_and_damage_and_horse_leather_overlay_reach_final_materials() {
    let armor = compound(&[
        ("id", NbtValue::String("minecraft:wolf_armor".into())),
        ("count", NbtValue::Int(1)),
        (
            "components",
            compound(&[
                ("minecraft:damage", NbtValue::Int(60)),
                ("minecraft:dyed_color", NbtValue::Int(0x123456)),
            ]),
        ),
    ]);
    let wolf = entity(
        "wolf",
        false,
        &[
            ("equipment", compound(&[("body", armor)])),
            ("Sitting", NbtValue::Byte(1)),
        ],
    );
    let (output, materials) = synthetic(&wolf);
    for path in [
        "entity/equipment/wolf_body/armadillo_scute",
        "entity/equipment/wolf_body/armadillo_scute_overlay",
        "entity/wolf/wolf_armor_crackiness_high",
    ] {
        let material = materials.iter().find(|m| m.path == path).unwrap();
        assert!(
            output
                .quads
                .iter()
                .any(|q| Some(q.texture) == material.texture)
        );
        if path.ends_with("_overlay") {
            assert_eq!(material.tint.to_array(), [18, 52, 86, 255]);
        }
    }
    close(
        output.part_transforms["animal_armor_body"].apply_point([0.0; 3]),
        [0.0, 6.0, 0.0],
    );
    let horse = entity(
        "horse",
        false,
        &[("ArmorItem", stack("leather_horse_armor"))],
    );
    let (output, materials) = synthetic(&horse);
    let base = materials
        .iter()
        .find(|m| m.path == "entity/equipment/horse_body/leather")
        .unwrap();
    let overlay = materials
        .iter()
        .find(|m| m.path == "entity/equipment/horse_body/leather_overlay")
        .unwrap();
    assert_ne!(base.tint, overlay.tint);
    assert_eq!(
        output
            .quads
            .iter()
            .filter(|q| Some(q.texture) == base.texture)
            .count(),
        output
            .quads
            .iter()
            .filter(|q| Some(q.texture) == overlay.texture)
            .count()
    );
}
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

#[test]
#[ignore = "requires MINECRAFT_CLIENT_JAR=the supplied 26.2 client"]
fn independently_audited_equipment_layers_find_every_real_texture() {
    let path = std::env::var("MINECRAFT_CLIENT_JAR").expect("MINECRAFT_CLIENT_JAR");
    for (id, body) in [
        ("pig", None),
        ("strider", None),
        ("camel", None),
        ("horse", Some("diamond_horse_armor")),
        ("donkey", None),
        ("mule", None),
        ("skeleton_horse", None),
        ("zombie_horse", None),
        ("wolf", Some("wolf_armor")),
    ] {
        let mut equipment = vec![("saddle", stack("saddle"))];
        if let Some(body) = body {
            equipment.push(("body", stack(body)));
        }
        let entity = entity(id, false, &[("equipment", compound(&equipment))]);
        let mut source = AssetSource::new();
        source.add_jar(Path::new(&path)).unwrap();
        let (output, materials) = build(&entity, source);
        assert!(materials.iter().all(|m| !m.missing), "{id}");
        assert!(output.boxes > 0);
    }
}
