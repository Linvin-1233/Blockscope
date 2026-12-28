use super::*;

#[test]
fn seeded_drop_clusters_use_static_spin_in_world_space() {
    // 1.20.1 apple: Item.getId + tag.Damage and ground Z scale of 0.5.
    // 26.2 stone: captured from ItemEntityRenderer.submitMultipleFromCount.
    let cases = [(
        3465,
        "apple",
        759,
        [
            [0.028275929, -0.022093186, 0.046875],
            [0.015687034, -0.026223494, 0.09375],
            [0.068759277, 0.074197926, 0.140625],
        ],
    )]
    .into_iter()
    .chain(
        [
            3837, 3955, 4082, 4189, 4325, 4435, 4554, 4556, 4671, 4786, 4788, 4790, 4903, 5023,
        ]
        .map(|version| {
            (
                version,
                "stone",
                1,
                [
                    [0.069263458, -0.119858056, -0.026975764],
                    [-0.027768070, -0.087685563, -0.139129400],
                    [-0.050184902, 0.047660157, 0.140326768],
                ],
            )
        }),
    );
    let catalog = Box::leak(Box::new(catalog()));
    for (version, id, registry_id, offsets) in cases {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        pack(root);
        if id == "apple" {
            // A tilted generated model is still flat in 1.20.1, even though
            // its ground-space depth exceeds the newer renderer's threshold.
            write(
                root,
                "models/item/apple",
                r#"{"parent":"item/generated","textures":{"layer0":"item/apple"},
                "display":{"ground":{"rotation":[45,0,0],"scale":[0.5,0.5,0.5]}}}"#,
            );
        }
        fs::create_dir_all(root.join("reports")).unwrap();
        fs::write(
            root.join("reports/registries.json"),
            format!(
                r#"{{"minecraft:item":{{"entries":{{"minecraft:{id}":{{"protocol_id":{registry_id}}}}}}}}}"#
            ),
        )
        .unwrap();
        let modern = version != 3465;
        if version == 3837 {
            fs::write(
                root.join("reports/items.json"),
                r#"{"minecraft:stone":{"components":[]}}"#,
            )
            .unwrap();
        } else if (3955..=4671).contains(&version) {
            fs::write(
                root.join("reports/items.json"),
                r#"{"minecraft:stone":{"components":{}}}"#,
            )
            .unwrap();
        } else if modern {
            let components = root.join("reports/minecraft/components/item");
            fs::create_dir_all(&components).unwrap();
            fs::write(components.join("stone.json"), r#"{"components":{}}"#).unwrap();
        }
        let render = |report_version, count, yaw| {
            fs::write(
                root.join("version.json"),
                format!(r#"{{"world_version":{report_version}}}"#),
            )
            .unwrap();
            let mut dropped = entity(id, count, modern);
            dropped.rotation = [yaw, 0.0];
            let scene = scene(dropped, version);
            let snapshot = prepare(root, &scene, catalog);
            let materials = EntityMaterialSet::open_with_catalog(source(root), catalog);
            let mesh = build_entity_mesh(
                &scene,
                &EntityMeshInputs {
                    materials: None,
                    entities: &materials.snapshot(&scene),
                    items: Some(&snapshot),
                    text: None,
                    specials: &SpecialEntityRegistry::default(),
                    limits: Default::default(),
                },
            )
            .unwrap();
            assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
            mesh.pages
                .iter()
                .flat_map(|page| {
                    page.quads.iter().map(|quad| {
                        quad.positions(page).map(|point| {
                            std::array::from_fn::<_, 3, _>(|axis| {
                                f64::from(point[axis]) + page.origin[axis] as f64
                            })
                        })
                    })
                })
                .collect::<Vec<_>>()
        };
        let exact = render(version, 33, 0.0);
        let single = render(version, 1, 0.0);
        let quads_per_copy = single.len();
        assert!(quads_per_copy > 0);
        assert_eq!(exact.len(), quads_per_copy * 4);
        let assert_offset = |positions: &[[[f64; 3]; 4]], copy: usize, expected: [f64; 3]| {
            let first = positions[0][0];
            let other = positions[copy * quads_per_copy][0];
            for (axis, expected) in expected.into_iter().enumerate() {
                let actual = other[axis] - first[axis];
                assert!(
                    (actual - expected).abs() < 5e-6,
                    "{version} {id} axis {axis}: {actual} != {expected}"
                );
            }
        };
        for (copy, expected) in offsets.into_iter().enumerate() {
            assert_offset(&exact, copy + 1, expected);
        }
        assert_eq!(exact, render(version, 33, 90.0));
        // Without report context the fallback keeps its existing yaw transform.
        assert_offset(&render(version + 1, 33, 0.0), 1, [-0.12, 0.04, 0.09]);
        assert_offset(&render(version + 1, 33, 90.0), 1, [-0.09, 0.04, -0.12]);
        let single_turned = render(version, 1, 90.0);
        assert_ne!(single, single_turned);
        assert_eq!(single, render(version + 1, 1, 0.0));
        assert_eq!(single_turned, render(version + 1, 1, 90.0));
    }
}

#[test]
fn dropped_stack_quantity_uses_vanilla_thresholds_and_distinct_static_copies() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let catalog = catalog();
    for id in ["apple", "stone"] {
        for (count, copies) in [
            (1, 1),
            (2, 2),
            (16, 2),
            (17, 3),
            (32, 3),
            (33, 4),
            (48, 4),
            (49, 5),
            (64, 5),
        ] {
            let scene = scene(entity(id, count, false), 3700);
            let snapshot = prepare(dir.path(), &scene, &catalog);
            let entity = &scene.regions[0].entities[0];
            let resolved = catalog.resolve(entity, 3700);
            let VariantModel::Item(variant) = &resolved.variant.model else {
                panic!("not item")
            };
            let stack = &collect_item_stacks(&scene, &catalog)[0].0;
            let base = snapshot.resolve(
                stack,
                3700,
                &ItemRenderContext {
                    display_context: ItemDisplayContext::Ground,
                    ..Default::default()
                },
            );
            let output = item_entity_quads(
                variant,
                entity,
                Some(&snapshot),
                0,
                3700,
                Transform::IDENTITY,
            );
            assert_eq!(
                output.quads.len(),
                base.quads.len() * copies,
                "{id} count {count}"
            );
            assert!(!output.missing_item);
            let again = item_entity_quads(
                variant,
                entity,
                Some(&snapshot),
                0,
                3700,
                Transform::IDENTITY,
            );
            for (a, b) in output.quads.iter().zip(&again.quads) {
                assert_eq!(a.positions, b.positions);
            }
            for copy in 1..copies {
                assert_ne!(
                    output.quads[0].positions,
                    output.quads[copy * base.quads.len()].positions
                );
            }
            for copy in 0..copies {
                let jitter = [
                    [0.0, 0.0, 0.0],
                    [0.12, 0.04, -0.09],
                    [-0.1, 0.08, 0.1],
                    [0.06, -0.04, 0.13],
                    [-0.08, -0.08, -0.12],
                ][copy];
                let depth = f64::from(base.bounds[5] - base.bounds[2]);
                let offset = if id == "apple" {
                    [
                        jitter[0] * 0.5,
                        jitter[1] * 0.5,
                        depth * 1.5 * (copy as f64 - (copies - 1) as f64 / 2.0),
                    ]
                } else {
                    jitter
                };
                for (quad, model) in output.quads[copy * base.quads.len()..][..base.quads.len()]
                    .iter()
                    .zip(&base.quads)
                {
                    for (actual, local) in quad.positions.iter().zip(model.vertices) {
                        let expected = [
                            f64::from(local[0]) + offset[0],
                            f64::from(local[1]) + offset[1] + 0.225,
                            f64::from(local[2]) + offset[2],
                        ];
                        for axis in 0..3 {
                            assert!((actual[axis] - expected[axis]).abs() < 1e-6);
                        }
                    }
                }
            }
        }
    }
}
