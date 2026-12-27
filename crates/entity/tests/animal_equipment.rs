use blockscope_entity::{EntityCatalog, ModelFamily, ResolvedEntity, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

fn compound(fields: &[(&str, NbtValue)]) -> NbtValue {
    NbtValue::Compound(NbtCompound {
        entries: fields
            .iter()
            .map(|(key, value)| ((*key).into(), value.clone()))
            .collect(),
    })
}
fn stack(id: &str, count: i32, modern: bool) -> NbtValue {
    compound(&[
        ("id", NbtValue::String(format!("minecraft:{id}"))),
        (
            if modern { "count" } else { "Count" },
            if modern {
                NbtValue::Int(count)
            } else {
                NbtValue::Byte(count as i8)
            },
        ),
    ])
}
fn resolve(id: &str, age: i32, version: i32, fields: &[(&str, NbtValue)]) -> ResolvedEntity {
    let mut data = NbtCompound::default();
    data.insert("Age".into(), NbtValue::Int(age));
    for (key, value) in fields {
        data.insert((*key).into(), value.clone());
    }
    EntityCatalog::builtin().unwrap().resolve(
        &Entity {
            id: format!("minecraft:{id}"),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data,
        },
        version,
    )
}
fn family(entity: &ResolvedEntity) -> &ModelFamily {
    let ResolvedModel::Parts { family } = &entity.model else {
        panic!("parts required")
    };
    family
}
fn textures(entity: &ResolvedEntity) -> &[String] {
    let VariantModel::Parts(parts) = &entity.variant.model else {
        panic!("parts required")
    };
    &parts.textures
}
#[test]
fn one_twenty_one_eleven_uses_its_own_adult_and_baby_equipment_layers() {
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
        for age in [0, -1] {
            for modern in [false, true] {
                let key = if modern {
                    "equipment"
                } else if matches!(id, "pig" | "strider") {
                    "Saddle"
                } else {
                    "SaddleItem"
                };
                let value = if modern {
                    compound(&[("saddle", stack("saddle", 1, true))])
                } else if matches!(id, "pig" | "strider") {
                    NbtValue::Byte(1)
                } else {
                    stack("saddle", 1, false)
                };
                let resolved = resolve(id, age, 4671, &[(key, value)]);
                assert_eq!(family(&resolved).source_version, "1.21.11", "{id}/{age}");
                assert!(
                    textures(&resolved)
                        .iter()
                        .any(|path| path == &format!("entity/equipment/{id}_saddle/saddle")),
                    "{id}/{age}"
                );
                assert_eq!(
                    resolved.pose.scale, 1.0,
                    "baked historical age transforms must not be applied twice"
                );
            }
        }
        for count in [0, -1] {
            let resolved = resolve(
                id,
                -1,
                4671,
                &[(
                    "equipment",
                    compound(&[("saddle", stack("saddle", count, true))]),
                )],
            );
            assert!(
                !textures(&resolved)
                    .iter()
                    .any(|path| path.contains("_saddle/"))
            );
        }
    }
    for (id, armor, path) in [
        (
            "horse",
            "copper_horse_armor",
            "entity/equipment/horse_body/copper",
        ),
        (
            "wolf",
            "wolf_armor",
            "entity/equipment/wolf_body/armadillo_scute",
        ),
    ] {
        for age in [0, -1] {
            let resolved = resolve(
                id,
                age,
                4671,
                &[("equipment", compound(&[("body", stack(armor, 1, true))]))],
            );
            assert!(textures(&resolved).iter().any(|texture| texture == path));
        }
    }
}

#[test]
fn autumn_pigs_use_historical_coats_and_age_specific_saddles() {
    for age in [0, -1] {
        for coat in ["temperate", "warm", "cold"] {
            let pig = resolve(
                "pig",
                age,
                4556,
                &[
                    ("variant", NbtValue::String(format!("minecraft:{coat}"))),
                    (
                        "equipment",
                        compound(&[("saddle", stack("saddle", 1, true))]),
                    ),
                ],
            );
            assert_eq!(textures(&pig)[0], format!("entity/pig/{coat}_pig"));
            assert!(!pig.version_fallback);
            assert!(pig.code_paths.contains("equipment"));
            assert_eq!(family(&pig).texture_size, [64, 64]);
            assert_eq!(textures(&pig)[1], "entity/equipment/pig_saddle/saddle");
            for name in ["body", "animal_saddle_body"] {
                let part = family(&pig).parts.iter().find(|p| p.name == name).unwrap();
                assert_eq!(part.scale, if age < 0 { [0.5; 3] } else { [1.0; 3] });
            }
        }
    }
}

#[test]
fn historical_armadillos_keep_the_scaled_body_children_inside_the_shell() {
    for version in [4556, 4671] {
        for age in [0, -1] {
            for state in ["idle", "rolling", "scared", "unrolling"] {
                let animal = resolve(
                    "armadillo",
                    age,
                    version,
                    &[("state", NbtValue::String(state.into()))],
                );
                assert_eq!(textures(&animal), ["entity/armadillo"]);
                assert!(!animal.version_fallback);
                assert!(animal.code_paths.contains("state"));
                let parts = &family(&animal).parts;
                let limbs = if age < 0 { &parts[0].children } else { parts };
                let body = limbs.iter().find(|p| p.name == "body").unwrap();
                let closed = matches!(state, "scared" | "unrolling");
                assert_eq!(body.boxes.is_empty(), closed);
                assert_eq!(animal.pose.hidden_parts.contains("cube"), !closed);
                assert_eq!(animal.pose.hidden_parts.contains("tail"), closed);
                assert!(body.children.iter().any(|p| p.name == "head"));
                if closed {
                    let expected = if state == "scared" { 5.2 } else { 5.0 };
                    assert_eq!(animal.pose.part_translations["head"][2], expected);
                }
            }
        }
    }
}

#[test]
fn baby_sitting_is_consumed_only_for_verified_catalog_versions() {
    for version in [3463, 3464, 3466, 4554, 4555, 4557, 4670, 4672] {
        for id in ["cat", "wolf"] {
            let saved = resolve(id, -1, version, &[("Sitting", NbtValue::Byte(1))]);
            assert!(!saved.code_paths.contains("Sitting"), "{id}/{version}");
            assert_eq!(
                saved.version_fallback,
                !(3463..=3465).contains(&version),
                "{id}/{version}"
            );
        }
    }
    for version in [3465, 4556, 4671, 4903] {
        for id in ["cat", "wolf"] {
            let saved = resolve(id, -1, version, &[("Sitting", NbtValue::Byte(1))]);
            assert!(saved.code_paths.contains("Sitting"), "{id}/{version}");
            assert!(!saved.version_fallback, "{id}/{version}");
        }
    }
}

#[test]
fn modern_saddles_use_independent_species_layers_and_ignore_empty_or_baby_stacks() {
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
        let texture = format!("entity/equipment/{id}_saddle/saddle");
        let equipped = resolve(
            id,
            0,
            4903,
            &[(
                "equipment",
                compound(&[("saddle", stack("saddle", 1, true))]),
            )],
        );
        assert!(textures(&equipped).contains(&texture), "{id}");
        let slot = textures(&equipped)
            .iter()
            .position(|path| path == &texture)
            .unwrap();
        assert_eq!(
            family(&equipped).texture_sizes[&slot],
            if id == "camel" {
                [128, 128]
            } else if id == "strider" {
                [64, 128]
            } else {
                [64, 64]
            }
        );
        for (age, count) in [(-1, 1), (0, 0), (0, -1)] {
            let hidden = resolve(
                id,
                age,
                4903,
                &[(
                    "equipment",
                    compound(&[("saddle", stack("saddle", count, true))]),
                )],
            );
            assert!(
                !textures(&hidden).contains(&texture),
                "{id}, age={age}, count={count}"
            );
        }
        let old = resolve(
            id,
            0,
            4903,
            &[(
                if matches!(id, "pig" | "strider") {
                    "Saddle"
                } else {
                    "SaddleItem"
                },
                if matches!(id, "pig" | "strider") {
                    NbtValue::Byte(1)
                } else {
                    stack("saddle", 1, false)
                },
            )],
        );
        assert!(
            textures(&old).contains(&texture),
            "legacy saved saddle for {id}"
        );
        let cleared = resolve(
            id,
            0,
            4903,
            &[
                ("SaddleItem", stack("saddle", 1, false)),
                ("equipment", compound(&[])),
            ],
        );
        assert!(
            !textures(&cleared).contains(&texture),
            "modern equipment takes precedence for {id}"
        );
    }
}
#[test]
fn legacy_saddle_atlases_and_baby_visibility_do_not_borrow_modern_layers() {
    for id in ["pig", "strider"] {
        for age in [-1, 0] {
            let legacy = resolve(id, age, 3465, &[("Saddle", NbtValue::Byte(1))]);
            let path = format!("entity/{id}/{id}_saddle");
            let slot = textures(&legacy)
                .iter()
                .position(|texture| texture == &path)
                .unwrap();
            assert_eq!(
                family(&legacy).texture_sizes[&slot],
                if id == "pig" { [64, 32] } else { [64, 128] }
            );
            assert!(
                family(&legacy)
                    .parts
                    .iter()
                    .any(|part| part.name.starts_with("animal_saddle_"))
            );
            let absent = resolve(id, age, 3465, &[("Saddle", NbtValue::Byte(0))]);
            assert!(!textures(&absent).contains(&path));
        }
    }
}

#[test]
fn horse_armor_and_wolf_armor_read_both_stack_formats_and_damage_layers() {
    for modern in [false, true] {
        let armor = stack("diamond_horse_armor", 1, modern);
        let fields = if modern {
            vec![("equipment", compound(&[("body", armor)]))]
        } else {
            vec![("ArmorItem", armor)]
        };
        let horse = resolve("horse", 0, 4903, &fields);
        assert!(
            textures(&horse)
                .iter()
                .any(|path| path == "entity/equipment/horse_body/diamond")
        );
        assert!(
            !textures(&resolve("horse", -1, 4903, &fields))
                .iter()
                .any(|path| path.contains("horse_body"))
        );
        let armor = compound(&[
            ("id", NbtValue::String("minecraft:wolf_armor".into())),
            (if modern { "count" } else { "Count" }, NbtValue::Int(1)),
            (
                if modern { "components" } else { "tag" },
                compound(&[(
                    if modern { "minecraft:damage" } else { "Damage" },
                    NbtValue::Int(60),
                )]),
            ),
        ]);
        let fields = if modern {
            vec![("equipment", compound(&[("body", armor)]))]
        } else {
            vec![("body_armor_item", armor)]
        };
        let wolf = resolve("wolf", 0, 4903, &fields);
        assert!(
            textures(&wolf)
                .iter()
                .any(|path| path == "entity/equipment/wolf_body/armadillo_scute")
        );
        assert!(
            textures(&wolf)
                .iter()
                .any(|path| path == "entity/wolf/wolf_armor_crackiness_high")
        );
        assert!(
            !textures(&resolve("wolf", -1, 4903, &fields))
                .iter()
                .any(|path| path.contains("armadillo_scute"))
        );
    }
}
#[test]
fn historical_equines_keep_their_own_saddle_and_armor_layers_and_stack_counts() {
    for age in [-1, 0] {
        let horse = resolve(
            "horse",
            age,
            3465,
            &[("ArmorItem", stack("diamond_horse_armor", 1, false))],
        );
        assert!(
            textures(&horse)
                .iter()
                .any(|path| path == "entity/horse/armor/horse_armor_diamond")
        );
        let empty = resolve(
            "horse",
            age,
            3465,
            &[("ArmorItem", stack("diamond_horse_armor", 0, false))],
        );
        assert!(
            !textures(&empty)
                .iter()
                .any(|path| path.contains("horse/armor"))
        );
        let camel = resolve(
            "camel",
            age,
            3465,
            &[("SaddleItem", stack("saddle", 0, false))],
        );
        assert!(camel.pose.hidden_parts.contains("saddle"));
        assert!(camel.pose.hidden_parts.contains("bridle"));
    }
    for id in ["donkey", "mule", "skeleton_horse", "zombie_horse"] {
        let saddled = resolve(id, 0, 3465, &[("SaddleItem", stack("saddle", 1, false))]);
        assert!(!saddled.pose.hidden_parts.contains("saddle"), "{id}");
        let empty = resolve(id, 0, 3465, &[("SaddleItem", stack("saddle", 0, false))]);
        assert!(empty.pose.hidden_parts.contains("saddle"), "{id}");
    }
}

#[test]
fn baby_cat_collar_keeps_independent_root_scale_without_resizing_uvs() {
    let cat = resolve(
        "cat",
        -1,
        4903,
        &[("Owner", NbtValue::IntArray(vec![1, 2, 3, 4]))],
    );
    let root = family(&cat)
        .parts
        .iter()
        .find(|part| part.name == "animal_collar___jar_root__")
        .expect("independent collar root");
    assert_eq!(root.scale, [1.01; 3]);
    let head = root
        .children
        .iter()
        .find(|part| part.name == "animal_collar_head")
        .unwrap();
    assert_eq!(head.boxes[0].to[0] - head.boxes[0].from[0], 5.0);
    assert_eq!(head.boxes[0].uv, [0.0, 0.0]);
    assert!(
        textures(&cat)
            .iter()
            .any(|path| path == "entity/cat/cat_collar_baby")
    );
    let wild = resolve("cat", -1, 4903, &[]);
    assert!(
        !family(&wild)
            .parts
            .iter()
            .any(|part| part.name.starts_with("animal_collar_"))
    );
}
#[test]
fn saved_armadillo_shell_uses_exact_reload_frames_for_each_age() {
    for baby in [false, true] {
        let age = if baby { -1 } else { 0 };
        for state in ["scared", "unrolling"] {
            let armadillo = resolve(
                "armadillo",
                age,
                4903,
                &[("state", NbtValue::String(state.into()))],
            );
            let shell = family(&armadillo)
                .parts
                .iter()
                .find(|part| part.name == "cube")
                .unwrap();
            assert_eq!(
                shell.boxes[0].uv,
                if baby { [0.0, 25.0] } else { [0.0, 0.0] }
            );
            assert_eq!(shell.boxes[0].inflate, if baby { 0.3 } else { 0.0 });
            assert!(
                family(&armadillo)
                    .parts
                    .iter()
                    .find(|part| part.name == "body")
                    .unwrap()
                    .boxes
                    .is_empty()
            );
            assert!(armadillo.pose.hidden_parts.contains("tail"));
            assert!(
                !armadillo.pose.hidden_parts.contains("head"),
                "skipDraw must retain body children"
            );
            assert_eq!(
                armadillo.pose.part_rotations["head"][0],
                if state == "scared" { 70.0 } else { 50.0 }
            );
        }
        for state in ["idle", "rolling", "unknown"] {
            let armadillo = resolve(
                "armadillo",
                age,
                4903,
                &[("state", NbtValue::String(state.into()))],
            );
            assert!(
                !family(&armadillo)
                    .parts
                    .iter()
                    .any(|part| part.name == "cube")
            );
        }
    }
}

#[test]
fn legacy_baby_goat_horns_respect_saved_loss_without_changing_new_geometry() {
    for version in [3465, 4671, 4903] {
        for age in [-1, 0] {
            let goat = resolve(
                "goat",
                age,
                version,
                &[
                    ("HasLeftHorn", NbtValue::Byte(0)),
                    ("HasRightHorn", NbtValue::Byte(1)),
                ],
            );
            assert!(goat.pose.hidden_parts.contains("left_horn"));
            assert!(!goat.pose.hidden_parts.contains("right_horn"));
        }
    }
}

#[test]
fn fox_and_dolphin_held_items_require_nonempty_mainhand_and_panda_flags_are_not_invented() {
    for id in ["fox", "dolphin"] {
        for baby in [false, true] {
            for modern in [false, true] {
                for count in [0, 1, -1] {
                    let hand = stack("cod", count, modern);
                    let fields = if modern {
                        vec![("equipment", compound(&[("mainhand", hand)]))]
                    } else {
                        vec![(
                            "HandItems",
                            NbtValue::List(blockscope_nbt::NbtList::new(
                                blockscope_nbt::NbtTagType::Compound,
                                vec![hand],
                            )),
                        )]
                    };
                    let entity = resolve(id, if baby { -1 } else { 0 }, 4903, &fields);
                    let VariantModel::Parts(parts) = &entity.variant.model else {
                        panic!("parts required")
                    };
                    assert_eq!(
                        parts.attachments.len(),
                        usize::from(count > 0),
                        "{id} baby={baby} modern={modern}"
                    );
                    if count > 0 {
                        assert_eq!(
                            parts.attachments[0].item_context,
                            blockscope_entity::AttachmentItemContext::Ground
                        );
                    }
                }
            }
        }
    }
    let panda = resolve(
        "panda",
        0,
        4903,
        &[
            (
                "equipment",
                compound(&[("mainhand", stack("bamboo", 1, true))]),
            ),
            ("Sitting", NbtValue::Byte(1)),
        ],
    );
    let VariantModel::Parts(parts) = &panda.variant.model else {
        panic!("parts required")
    };
    assert!(
        parts.attachments.is_empty(),
        "Panda.Sitting is not a saved field"
    );
}

#[test]
fn historical_fox_uses_the_release_mainhand_at_its_posed_head() {
    for (version, source, equipment) in [
        (3578, "HandItems[0]", false),
        (4080, "HandItems[0]", false),
        (4189, "HandItems[0]", false),
        (4325, "equipment.mainhand", true),
        (4556, "equipment.mainhand", true),
    ] {
        for has_item in [true, false] {
            let main_count = i32::from(has_item);
            let fox = resolve(
                "fox",
                -24000,
                version,
                &[
                    ("Sleeping", NbtValue::Byte(1)),
                    ("LeftHanded", NbtValue::Byte(1)),
                    (
                        "HandItems",
                        NbtValue::List(blockscope_nbt::NbtList::new(
                            blockscope_nbt::NbtTagType::Compound,
                            vec![
                                stack(
                                    "sweet_berries",
                                    if equipment { 1 } else { main_count },
                                    version >= 3837,
                                ),
                                stack("cod", 1, version >= 3837),
                            ],
                        )),
                    ),
                    (
                        "equipment",
                        compound(&[
                            (
                                "mainhand",
                                stack(
                                    "sweet_berries",
                                    if equipment { main_count } else { 1 },
                                    true,
                                ),
                            ),
                            ("offhand", stack("cod", 1, true)),
                        ]),
                    ),
                ],
            );
            let VariantModel::Parts(parts) = &fox.variant.model else {
                panic!("expected fox model");
            };
            assert_eq!(
                parts.attachments.len(),
                usize::from(has_item),
                "version={version}"
            );
            if let Some(item) = parts.attachments.first() {
                assert_eq!(item.source.to_string(), source);
                assert_eq!(
                    item.item_context,
                    blockscope_entity::AttachmentItemContext::Ground
                );
                assert_eq!(item.transform.rotation, [0.0, -90.0, -90.0]);
                assert_eq!(item.transform.scale, [0.75, -0.75, 0.75]);
                let model = family(&fox);
                let anchor = model
                    .parts
                    .iter()
                    .find(|p| Some(p.name.as_str()) == item.part.as_deref())
                    .unwrap();
                let head = model.parts.iter().find(|p| p.name == "head").unwrap();
                let saved = fox
                    .pose
                    .part_translations
                    .get("head")
                    .copied()
                    .unwrap_or_default();
                assert_eq!(
                    anchor.pivot,
                    std::array::from_fn(|axis| head.pivot[axis] + saved[axis])
                );
            }
        }
    }
}

#[test]
fn historical_fox_pose_uses_legacy_group_scales_and_no_nonexistent_baby_texture() {
    let fox = resolve("fox", -1, 3465, &[("Sleeping", NbtValue::Byte(1))]);
    assert_eq!(textures(&fox)[0], "entity/fox/fox_sleep");
    assert_eq!(fox.pose.part_translations["head"], [1.5, -2.2425, 0.0]);
    assert_eq!(fox.pose.part_translations["body"], [0.0, -2.5, 2.0]);
    assert_eq!(fox.pose.part_rotations["tail"], [125.0, 0.0, 0.0]);
    let sitting = resolve("fox", -1, 3465, &[("Sitting", NbtValue::Byte(1))]);
    assert_eq!(
        sitting.pose.part_translations["head"],
        [0.0, 2.625, -0.5625]
    );
    assert_ne!(
        sitting.pose.part_translations["head"],
        resolve("fox", -1, 4903, &[("Sitting", NbtValue::Byte(1))])
            .pose
            .part_translations["head"]
    );
}

#[test]
fn dolphin_selects_physical_right_until_1_21_2_then_mainhand_at_the_same_mouth_anchor() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, right_handed_source, left_handed_source, uses_equipment) in [
        (3465, "HandItems[0]", "HandItems[1]", false),
        (3578, "HandItems[0]", "HandItems[1]", false),
        (3955, "HandItems[0]", "HandItems[1]", false),
        (4080, "HandItems[0]", "HandItems[0]", false),
        (4189, "HandItems[0]", "HandItems[0]", false),
        (4325, "equipment.mainhand", "equipment.mainhand", true),
        (4556, "equipment.mainhand", "equipment.mainhand", true),
        (4671, "equipment.mainhand", "equipment.mainhand", true),
        (4903, "equipment.mainhand", "equipment.mainhand", true),
    ] {
        for (left_handed, expected_source) in
            [(false, right_handed_source), (true, left_handed_source)]
        {
            for (main, off) in [(1, 1), (1, 0), (0, 1), (0, 0)] {
                let mut data = NbtCompound::default();
                data.insert("LeftHanded".into(), NbtValue::Byte(i8::from(left_handed)));
                if uses_equipment {
                    data.insert(
                        "equipment".into(),
                        compound(&[
                            ("mainhand", stack("cod", main, true)),
                            ("offhand", stack("salmon", off, true)),
                        ]),
                    );
                } else {
                    data.insert(
                        "HandItems".into(),
                        NbtValue::List(blockscope_nbt::NbtList::new(
                            blockscope_nbt::NbtTagType::Compound,
                            vec![
                                stack("cod", main, version >= 3837),
                                stack("salmon", off, version >= 3837),
                            ],
                        )),
                    );
                }
                let selected_count = if expected_source == "HandItems[1]" {
                    off
                } else {
                    main
                };
                for (pitch, anchor) in [
                    (-30.0, [0.0, 12.0, -12.0]),
                    (0.0, [0.0, 8.0, -16.0]),
                    (30.0, [0.0, 1.6, -14.4]),
                ] {
                    let dolphin = catalog.resolve(
                        &Entity {
                            id: "minecraft:dolphin".into(),
                            local_pos: [0.0; 3],
                            rotation: [0.0, pitch],
                            motion: None,
                            data: data.clone(),
                        },
                        version,
                    );
                    let VariantModel::Parts(parts) = &dolphin.variant.model else {
                        panic!("parts required")
                    };
                    assert_eq!(
                        parts.attachments.len(),
                        selected_count as usize,
                        "version={version} left_handed={left_handed} main={main} off={off}"
                    );
                    if let Some(item) = parts.attachments.first() {
                        assert_eq!(
                            item.source.to_string(),
                            expected_source,
                            "version={version}"
                        );
                        assert_eq!(
                            item.item_context,
                            blockscope_entity::AttachmentItemContext::Ground
                        );
                        assert_eq!(
                            item.part, None,
                            "the animated body must not rotate the item"
                        );
                        assert_eq!(item.transform.rotation, [0.0; 3]);
                        assert_eq!(item.transform.scale, [1.0, -1.0, 1.0]);
                        for (actual, expected) in item.transform.translation.into_iter().zip(anchor)
                        {
                            assert!((actual - expected).abs() < 0.00001, "pitch={pitch}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn saddles_do_not_repaint_horse_markings_on_equipment() {
    let horse = resolve(
        "horse",
        0,
        4903,
        &[
            ("Variant", NbtValue::Int(260)),
            (
                "equipment",
                compound(&[("saddle", stack("saddle", 1, true))]),
            ),
        ],
    );
    let VariantModel::Parts(parts) = &horse.variant.model else {
        panic!("parts required")
    };
    assert!(
        parts.texture_overlays.is_empty(),
        "markings must be materialized before appending equipment"
    );
    assert!(
        family(&horse)
            .parts
            .iter()
            .any(|part| part.name.starts_with("animal_saddle_"))
    );
}
