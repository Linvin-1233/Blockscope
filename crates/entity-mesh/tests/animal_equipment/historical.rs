use super::*;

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
