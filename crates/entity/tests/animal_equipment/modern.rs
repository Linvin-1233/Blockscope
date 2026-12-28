use super::*;

#[test]
fn baby_sitting_is_consumed_only_for_verified_catalog_versions() {
    for version in [3464, 3466, 4190, 4555, 4557, 4670, 4672] {
        for id in ["cat", "wolf"] {
            let saved = resolve(id, -1, version, &[("Sitting", NbtValue::Byte(1))]);
            assert!(!saved.code_paths.contains("Sitting"), "{id}/{version}");
            assert!(saved.version_fallback, "{id}/{version}");
        }
    }
    for &(_, version) in EntityCatalog::builtin().unwrap().versions() {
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
