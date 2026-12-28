use super::*;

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
