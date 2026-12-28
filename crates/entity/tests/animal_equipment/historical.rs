use super::*;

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
