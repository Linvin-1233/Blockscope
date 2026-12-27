use blockscope_entity::{EntityCatalog, VariantModel};
use blockscope_entity_mesh::{
    EntityMeshInputs, SpecialEntityRegistry, Transform, build_entity_mesh, collect_item_stacks,
    item_entity_quads,
};
use blockscope_item::{ItemDisplayContext, ItemRenderContext, ItemRenderer, ItemSnapshot};
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn catalog() -> EntityCatalog {
    // Exercise the real registration without unrelated in-progress model families.
    let mut registry: serde_json::Value =
        serde_json::from_str(include_str!("../../entity/data/entities/misc.json")).unwrap();
    registry["entities"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["id"] == "minecraft:item");
    assert_eq!(registry["entities"].as_array().unwrap().len(), 1);
    let entity = registry.to_string();
    EntityCatalog::from_json(
        r#"{"schemaVersion":1,"versions":[{"label":"1.20","dataVersion":3463}]}"#,
        &[&entity],
        &[],
    )
    .unwrap()
}

fn write(root: &Path, name: &str, content: &str) {
    let path = root.join(format!("assets/minecraft/{name}.json"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn pack(root: &Path) {
    write(
        root,
        "models/item/generated",
        r#"{"parent":"builtin/generated"}"#,
    );
    write(
        root,
        "models/item/apple",
        r#"{"parent":"item/generated",
        "textures":{"layer0":"item/apple"},
        "display":{"ground":{"scale":[0.5,0.5,0.5]},"fixed":{"scale":[2,2,2]}}}"#,
    );
    write(
        root,
        "models/item/stone",
        r##"{"textures":{"all":"item/apple"},
        "display":{"ground":{"scale":[0.5,0.5,0.5]}},
        "elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{
            "down":{"texture":"#all"},"up":{"texture":"#all"},
            "north":{"texture":"#all"},"south":{"texture":"#all"},
            "west":{"texture":"#all"},"east":{"texture":"#all"}}}]}"##,
    );
    for id in ["apple", "stone"] {
        write(
            root,
            &format!("items/{id}"),
            &format!(r#"{{"model":{{"type":"minecraft:model","model":"minecraft:item/{id}"}}}}"#),
        );
    }
    write(
        root,
        "items/special",
        r#"{"model":{"type":"minecraft:special",
        "base":"minecraft:item/stone","model":{"type":"minecraft:end_cube"}}}"#,
    );
    write(
        root,
        "items/empty",
        r#"{"model":{"type":"minecraft:empty"}}"#,
    );
    let path = root.join("assets/minecraft/textures/item/apple.png");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255; 16 * 16 * 4])
        .unwrap();
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

fn entity(id: &str, count: i32, modern: bool) -> Entity {
    let mut stack = NbtCompound::default();
    stack.insert("id".into(), NbtValue::String(format!("minecraft:{id}")));
    stack.insert(
        if modern { "count" } else { "Count" }.into(),
        if modern {
            NbtValue::Int(count)
        } else {
            NbtValue::Byte(count as i8)
        },
    );
    let mut metadata = NbtCompound::default();
    metadata.insert(
        if modern { "minecraft:damage" } else { "Damage" }.into(),
        NbtValue::Int(7),
    );
    stack.insert(
        if modern { "components" } else { "tag" }.into(),
        NbtValue::Compound(metadata),
    );
    let mut data = NbtCompound::default();
    data.insert("Item".into(), NbtValue::Compound(stack));
    Entity {
        id: "minecraft:item".into(),
        local_pos: [2.25, 3.5, 4.75],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn scene(entity: Entity, version: i32) -> Scene {
    Scene::new(
        SceneMetadata {
            minecraft_data_version: version,
            ..Default::default()
        },
        vec![Region {
            name: "drops".into(),
            origin: [16, 32, -16],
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

fn prepare(root: &Path, scene: &Scene, catalog: &EntityCatalog) -> ItemSnapshot {
    let mut renderer = ItemRenderer::open(source(root)).unwrap();
    for (stack, version) in collect_item_stacks(scene, catalog) {
        renderer.prepare(&stack, version);
    }
    renderer.snapshot()
}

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
                            f64::from(local[1]) + offset[1] - f64::from(base.bounds[1]) + 0.1625,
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

#[test]
fn old_and_new_item_nbt_collect_prepare_and_render_ground_geometry_at_entity_position() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let catalog = Box::leak(Box::new(catalog()));
    for (version, modern) in [(3463, false), (4189, true)] {
        let mut scene = scene(entity("apple", 1, modern), version);
        // A zero region version must fall back to the scene metadata.
        scene.regions[0].data_version = 0;
        let stacks = collect_item_stacks(&scene, catalog);
        assert_eq!(stacks.len(), 1);
        let (stack, collected_version) = &stacks[0];
        assert_eq!(*collected_version, version);
        assert_eq!(stack.id, "minecraft:apple");
        assert_eq!(stack.count, 1);
        assert_eq!(stack.damage(), 7);
        assert_eq!(stack.legacy_tag.is_none(), modern);
        let snapshot = prepare(dir.path(), &scene, catalog);
        let materials = EntityMaterialSet::open_with_catalog(source(dir.path()), catalog);
        let entity_snapshot = materials.snapshot(&scene);
        let specials = SpecialEntityRegistry::default();
        let mesh = build_entity_mesh(
            &scene,
            &EntityMeshInputs {
                materials: None,
                entities: &entity_snapshot,
                items: Some(&snapshot),
                text: None,
                specials: &specials,
                limits: Default::default(),
            },
        )
        .unwrap();
        assert_eq!(mesh.statistics.by_kind.item, 1);
        assert_eq!(mesh.statistics.rendered, 1);
        assert_eq!(mesh.statistics.unknown, 0);
        assert_eq!(mesh.statistics.missing_models, 0);
        assert_eq!(mesh.statistics.missing_textures, 0);
        assert!(mesh.diagnostics.is_empty());
        assert!(!mesh.textures.is_empty());
        let ground = snapshot.resolve(
            stack,
            version,
            &ItemRenderContext {
                display_context: ItemDisplayContext::Ground,
                ..Default::default()
            },
        );
        assert_eq!(mesh.statistics.quads as usize, ground.quads.len());
        let world = [18.25, 35.5, -11.25];
        for (page_quad, model_quad) in mesh.pages[0].float_positions.iter().zip(&ground.quads) {
            for (position, local) in page_quad.iter().zip(model_quad.vertices) {
                let expected = [
                    world[0] - f64::from(local[0]),
                    world[1] + f64::from(local[1] - ground.bounds[1]) + 0.1625,
                    world[2] - f64::from(local[2]),
                ];
                for axis in 0..3 {
                    let actual = f64::from(position[axis]) + f64::from(mesh.pages[0].origin[axis]);
                    assert!(
                        (actual - expected[axis]).abs() < 1e-5,
                        "{actual} != {expected:?}"
                    );
                    assert!(actual >= mesh.bounds.min[axis] as f64);
                    assert!(actual <= mesh.bounds.max_exclusive[axis] as f64);
                }
            }
        }
    }
}

#[test]
fn invalid_or_empty_dropped_stacks_never_create_a_fake_item() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let catalog = catalog();
    let mut missing = entity("apple", 1, true);
    missing.data = NbtCompound::default();
    let mut malformed = missing.clone();
    malformed
        .data
        .insert("Item".into(), NbtValue::String("not a stack".into()));
    for entity in [
        missing,
        malformed,
        entity("apple", 0, true),
        entity("apple", -1, false),
        entity("air", 1, true),
    ] {
        let scene = scene(entity, 4189);
        assert!(collect_item_stacks(&scene, &catalog).is_empty());
        let entity = &scene.regions[0].entities[0];
        let resolved = catalog.resolve(entity, 4189);
        let VariantModel::Item(variant) = &resolved.variant.model else {
            panic!("not item")
        };
        let output = item_entity_quads(variant, entity, None, 0, 4189, Transform::IDENTITY);
        assert!(output.missing_item);
        assert!(output.quads.is_empty());
    }
}

#[test]
fn empty_models_and_unsupported_specials_have_explicit_outcomes() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let catalog = Box::leak(Box::new(catalog()));
    for id in ["empty", "special"] {
        let scene = scene(entity(id, 64, true), 4189);
        let snapshot = prepare(dir.path(), &scene, catalog);
        let entity = &scene.regions[0].entities[0];
        let resolved = catalog.resolve(entity, 4189);
        let VariantModel::Item(variant) = &resolved.variant.model else {
            panic!("not item")
        };
        let output = item_entity_quads(
            variant,
            entity,
            Some(&snapshot),
            0,
            4189,
            Transform::IDENTITY,
        );
        assert!(output.quads.is_empty());
        assert!(!output.missing_item);
        assert_eq!(output.special, id == "special");
        assert_eq!(output.missing_special_handler, id == "special");
        let materials = EntityMaterialSet::open_with_catalog(source(dir.path()), catalog);
        let entity_snapshot = materials.snapshot(&scene);
        let specials = SpecialEntityRegistry::default();
        let mesh = build_entity_mesh(
            &scene,
            &EntityMeshInputs {
                materials: None,
                entities: &entity_snapshot,
                items: Some(&snapshot),
                text: None,
                specials: &specials,
                limits: Default::default(),
            },
        )
        .unwrap();
        assert!(mesh.pages.is_empty());
        assert_eq!(mesh.statistics.rendered, 0);
        assert_eq!(mesh.statistics.special, u64::from(id == "special"));
        assert_eq!(
            mesh.statistics.missing_special_handlers,
            u64::from(id == "special")
        );
        assert_eq!(mesh.diagnostics.len(), usize::from(id == "special"));
    }
}

#[test]
fn malformed_stack_reports_missing_item_instead_of_rendering_a_fallback() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let catalog = Box::leak(Box::new(catalog()));
    let scene = scene(entity("apple", 0, true), 4189);
    let snapshot = prepare(dir.path(), &scene, catalog);
    let materials = EntityMaterialSet::open_with_catalog(source(dir.path()), catalog);
    let entity_snapshot = materials.snapshot(&scene);
    let specials = SpecialEntityRegistry::default();
    let mesh = build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: None,
            entities: &entity_snapshot,
            items: Some(&snapshot),
            text: None,
            specials: &specials,
            limits: Default::default(),
        },
    )
    .unwrap();
    assert!(mesh.pages.is_empty());
    assert_eq!(mesh.statistics.by_kind.item, 1);
    assert_eq!(mesh.statistics.rendered, 0);
    assert_eq!(mesh.statistics.missing_models, 1);
    assert_eq!(mesh.diagnostics.len(), 1);
}

#[test]
fn valid_stack_with_absent_model_reports_missing_instead_of_magenta_geometry() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let catalog = Box::leak(Box::new(catalog()));
    let scene = scene(entity("absent", 2, true), 4189);
    let snapshot = prepare(dir.path(), &scene, catalog);
    let materials = EntityMaterialSet::open_with_catalog(source(dir.path()), catalog);
    let entity_snapshot = materials.snapshot(&scene);
    let specials = SpecialEntityRegistry::default();
    let mesh = build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: None,
            entities: &entity_snapshot,
            items: Some(&snapshot),
            text: None,
            specials: &specials,
            limits: Default::default(),
        },
    )
    .unwrap();
    assert!(mesh.pages.is_empty());
    assert_eq!(mesh.statistics.rendered, 0);
    assert_eq!(mesh.statistics.missing_models, 1);
    assert_eq!(mesh.diagnostics.len(), 1);
}

#[test]
fn dropped_items_require_an_explicit_positive_integer_count() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let catalog = catalog();
    for modern in [false, true] {
        for count in [
            None,
            Some(NbtValue::String("2".into())),
            Some(NbtValue::Float(2.0)),
        ] {
            let mut entity = entity("apple", 1, modern);
            let NbtValue::Compound(stack) = entity.data.get("Item").unwrap() else {
                panic!("stack")
            };
            let mut replacement = NbtCompound::default();
            replacement.insert("id".into(), stack.get("id").unwrap().clone());
            if let Some(count) = count {
                replacement.insert(if modern { "count" } else { "Count" }.into(), count);
            }
            entity
                .data
                .insert("Item".into(), NbtValue::Compound(replacement));
            let scene = scene(entity, 4189);
            assert!(collect_item_stacks(&scene, &catalog).is_empty());
            let snapshot = prepare(dir.path(), &scene, &catalog);
            let entity = &scene.regions[0].entities[0];
            let resolved = catalog.resolve(entity, 4189);
            let VariantModel::Item(variant) = &resolved.variant.model else {
                panic!("not item")
            };
            let output = item_entity_quads(
                variant,
                entity,
                Some(&snapshot),
                0,
                4189,
                Transform::IDENTITY,
            );
            assert!(output.missing_item);
            assert!(output.quads.is_empty());
        }
    }
}

#[test]
fn frames_and_item_displays_keep_permissive_stack_counts_for_prepare_and_render() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut registry: serde_json::Value =
        serde_json::from_str(include_str!("../../entity/data/entities/misc.json")).unwrap();
    registry["entities"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| {
            entry["id"] == "minecraft:item_frame" || entry["id"] == "minecraft:item_display"
        });
    let catalog = Box::leak(Box::new(
        EntityCatalog::from_json(
            r#"{"schemaVersion":1,"versions":[{"label":"1.20","dataVersion":3463}]}"#,
            &[&registry.to_string()],
            &[],
        )
        .unwrap(),
    ));
    for id in ["minecraft:item_frame", "minecraft:item_display"] {
        for count in [
            None,
            Some(NbtValue::Int(0)),
            Some(NbtValue::Int(-1)),
            Some(NbtValue::String("2".into())),
        ] {
            let mut entity = entity("apple", 1, true);
            entity.id = id.into();
            let mut stack = NbtCompound::default();
            stack.insert("id".into(), NbtValue::String("minecraft:apple".into()));
            if let Some(count) = count {
                stack.insert("count".into(), count);
            }
            entity.data = NbtCompound::default();
            entity.data.insert(
                if id.ends_with("frame") {
                    "Item"
                } else {
                    "item"
                }
                .into(),
                NbtValue::Compound(stack),
            );
            let scene = scene(entity, 4189);
            let collected = collect_item_stacks(&scene, catalog);
            assert_eq!(collected.len(), 1, "{id}");
            assert_eq!(collected[0].0.count, 1);
            let snapshot = prepare(dir.path(), &scene, catalog);
            let materials = EntityMaterialSet::open_with_catalog(source(dir.path()), catalog);
            let entity_snapshot = materials.snapshot(&scene);
            let specials = SpecialEntityRegistry::default();
            let mesh = build_entity_mesh(
                &scene,
                &EntityMeshInputs {
                    materials: None,
                    entities: &entity_snapshot,
                    items: Some(&snapshot),
                    text: None,
                    specials: &specials,
                    limits: Default::default(),
                },
            )
            .unwrap();
            assert_eq!(mesh.statistics.rendered, 1, "{id}");
            assert_eq!(mesh.statistics.missing_models, 0);
            assert!(mesh.diagnostics.is_empty());
            assert!(!mesh.textures.is_empty());
        }
    }
}

#[test]
fn a_registered_special_name_without_an_entity_mesh_implementation_is_still_unsupported() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let catalog = catalog();
    let scene = scene(entity("special", 1, true), 4189);
    let mut renderer = ItemRenderer::open(source(dir.path())).unwrap();
    renderer.register_special_handler("end_cube");
    for (stack, version) in collect_item_stacks(&scene, &catalog) {
        renderer.prepare(&stack, version);
    }
    let snapshot = renderer.snapshot();
    let entity = &scene.regions[0].entities[0];
    let resolved = catalog.resolve(entity, 4189);
    let VariantModel::Item(variant) = &resolved.variant.model else {
        panic!("not item")
    };
    let output = item_entity_quads(
        variant,
        entity,
        Some(&snapshot),
        0,
        4189,
        Transform::IDENTITY,
    );
    assert!(output.special);
    assert!(output.missing_special_handler);
    assert!(output.quads.is_empty());
}

#[test]
#[ignore = "requires MINECRAFT_CLIENT_JAR pointing to the 26.2 client"]
fn real_26_2_generated_and_block_drops_collect_prepare_and_build_textured_copies() {
    let path = std::env::var("MINECRAFT_CLIENT_JAR").expect("MINECRAFT_CLIENT_JAR");
    let source = || {
        let mut source = AssetSource::new();
        source.add_jar(Path::new(&path)).unwrap();
        source
    };
    let catalog = Box::leak(Box::new(catalog()));
    for id in ["apple", "stone"] {
        let scene = scene(entity(id, 64, true), 4903);
        let collected = collect_item_stacks(&scene, catalog);
        assert_eq!(collected.len(), 1);
        let mut renderer = ItemRenderer::open(source()).unwrap();
        renderer.prepare(&collected[0].0, collected[0].1);
        let snapshot = renderer.snapshot();
        let ground = snapshot.resolve(
            &collected[0].0,
            4903,
            &ItemRenderContext {
                display_context: ItemDisplayContext::Ground,
                ..Default::default()
            },
        );
        assert_eq!(
            ground.kind,
            if id == "apple" {
                blockscope_item::ItemMeshKind::Generated
            } else {
                blockscope_item::ItemMeshKind::Cuboid
            }
        );
        let materials = EntityMaterialSet::open_with_catalog(source(), catalog);
        let entity_snapshot = materials.snapshot(&scene);
        let specials = SpecialEntityRegistry::default();
        let mesh = build_entity_mesh(
            &scene,
            &EntityMeshInputs {
                materials: None,
                entities: &entity_snapshot,
                items: Some(&snapshot),
                text: None,
                specials: &specials,
                limits: Default::default(),
            },
        )
        .unwrap();
        assert_eq!(mesh.statistics.rendered, 1);
        assert_eq!(mesh.statistics.missing_models, 0);
        assert_eq!(mesh.statistics.missing_textures, 0);
        assert_eq!(mesh.statistics.quads as usize, ground.quads.len() * 5);
        assert!(!mesh.textures.is_empty());
        assert!(mesh.diagnostics.is_empty());
        for page in &mesh.pages {
            assert_eq!(page.float_positions.len(), page.quads.len());
            for quad in &page.float_positions {
                for vertex in quad {
                    for (axis, coordinate) in vertex.iter().enumerate() {
                        let world = f64::from(*coordinate) + f64::from(page.origin[axis]);
                        assert!(world.is_finite());
                        assert!(world >= mesh.bounds.min[axis] as f64);
                        assert!(world <= mesh.bounds.max_exclusive[axis] as f64);
                    }
                }
            }
        }
    }
}
