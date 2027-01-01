use blockscope_entity::{EntityCatalog, VariantModel};
use blockscope_entity_mesh::{Transform, collect_item_stacks, item_entity_quads};
use blockscope_item::{ItemRenderer, legacy_tint};
use blockscope_material::AssetSource;
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::fs;
use std::io::{BufWriter, Write};

fn scene(entity: Entity, data_version: i32) -> Scene {
    Scene::new(
        SceneMetadata {
            minecraft_data_version: data_version,
            ..Default::default()
        },
        vec![Region {
            name: "test".into(),
            origin: [0; 3],
            size: [1; 3],
            data_version,
            palette: vec![BlockStateKey::simple("minecraft:air")],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            entities: vec![entity],
            block_entities: vec![],
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        vec![],
    )
    .unwrap()
}

fn entity(id: &str) -> Entity {
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: Default::default(),
    }
}

/// One resolvable cube element per item model, plus the texture it references.
fn write_item_model(root: &std::path::Path, item_id: &str) {
    let path = root.join(format!("assets/minecraft/models/item/{item_id}.json"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        r##"{"textures":{"all":"item/thrown"},"elements":[{"from":[0,0,0],"to":[16,16,16],
            "faces":{"north":{"texture":"#all"}}}]}"##,
    )
    .unwrap();
    let texture = root.join("assets/minecraft/textures/item/thrown.png");
    fs::create_dir_all(texture.parent().unwrap()).unwrap();
    let file = fs::File::create(texture).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(file), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255u8; 16 * 16 * 4]).unwrap();
    writer.finish().unwrap();
    let _ = std::io::stdout().flush();
}

#[test]
fn stream_replays_camera_facing_item_models_with_page_local_offsets() {
    use blockscope_entity_mesh::{
        PreparedSceneStream, ScenePreparationOptions, prepare_scene_mesh, prepare_scene_stream,
    };
    use std::ops::ControlFlow;

    let dir = tempfile::tempdir().unwrap();
    write_item_model(dir.path(), "snowball");
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = blockscope_material::MaterialSet::open(source).unwrap();
    let mut scene = scene(entity("snowball"), 3465);
    let options = Default::default();
    let limits = Default::default();
    let full = prepare_scene_mesh(&scene, Some(&materials), &limits, options, None).unwrap();
    let stream = prepare_scene_stream(&scene, Some(&materials), &limits, options).unwrap();
    assert!(stream.requires_cpu);
    assert_eq!(stream.render_bounds, full.render_bounds);
    let mut pages = Vec::new();
    let flow = stream
        .try_stream_pages(None, |batch| {
            pages.extend(batch);
            ControlFlow::<()>::Continue(())
        })
        .unwrap();
    assert_eq!(flow, ControlFlow::Continue(full.mesh.statistics));
    assert_eq!(pages, full.mesh.pages);
    assert!(pages[0].quads[0].model_billboard(&pages[0]).is_some());

    scene.regions[0].entities.resize(512, entity("snowball"));
    let (parallel, complete) = PreparedSceneStream::prepare_with_faces(
        &scene,
        Some(&materials),
        &limits,
        ScenePreparationOptions {
            threads: 2,
            ..options
        },
        |_: &mut (), _, _| panic!("model billboards require their camera-local offsets"),
        |_, ()| true,
    )
    .unwrap();
    assert!(!complete);
    assert_eq!(
        parallel.report.entities.billboards,
        full.report.entities.billboards * 512
    );
}

#[test]
fn thrown_items_default_from_entity_type_without_saved_item_compounds() {
    let catalog = EntityCatalog::builtin().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        ("snowball", "snowball"),
        ("egg", "egg"),
        ("ender_pearl", "ender_pearl"),
        ("eye_of_ender", "ender_eye"),
        ("experience_bottle", "experience_bottle"),
        ("potion", "splash_potion"),
        ("fireball", "fire_charge"),
        ("small_fireball", "fire_charge"),
        ("firework_rocket", "firework_rocket"),
    ];
    for (entity_id, item_id) in cases {
        write_item_model(dir.path(), item_id);
        let scene = scene(entity(entity_id), 3465);
        let stacks = collect_item_stacks(&scene, catalog);
        assert_eq!(stacks.len(), 1, "{entity_id}");
        assert_eq!(stacks[0].0.id, format!("minecraft:{item_id}"));
        let mut source = AssetSource::new();
        source.add_dir(dir.path()).unwrap();
        let mut renderer = ItemRenderer::open(source).unwrap();
        renderer.prepare(&stacks[0].0, 3465);
        let resolved = catalog.resolve(&scene.regions[0].entities[0], 3465);
        let VariantModel::Item(item) = &resolved.variant.model else {
            panic!("item")
        };
        let output = item_entity_quads(
            item,
            &scene.regions[0].entities[0],
            Some(&renderer.snapshot()),
            0,
            3465,
            Transform::IDENTITY,
        );
        assert!(!output.missing_item, "{entity_id}");
        assert_eq!(output.quads.len(), 1, "{entity_id}");
        // Thrown items do not use dropped-item hover, stack copies or bobbing:
        // the model stays centred on the saved position.
        let lowest = output.quads[0]
            .positions
            .iter()
            .map(|p| p[1])
            .fold(f64::INFINITY, f64::min);
        let highest = output.quads[0]
            .positions
            .iter()
            .map(|p| p[1])
            .fold(f64::NEG_INFINITY, f64::max);
        let midpoint = (lowest + highest) / 2.0;
        assert!(midpoint.abs() < 1e-6, "{entity_id} midpoint {midpoint}");
    }
}

#[test]
fn empty_thrown_potion_uses_the_default_tint_for_its_version() {
    let catalog = EntityCatalog::builtin().unwrap();
    let empty_legacy = Rgba::rgb(0xf8, 0x00, 0xf8);
    let component_default = Rgba::rgb(0x38, 0x5d, 0xc6);
    for (version, expected) in [
        (3463, empty_legacy),
        (3700, empty_legacy),
        (3837, component_default),
    ] {
        let stacks = collect_item_stacks(&scene(entity("potion"), version), catalog);
        assert_eq!(
            legacy_tint(&stacks[0].0, Some(0)),
            expected,
            "empty potion at DataVersion {version}"
        );
    }
}

#[test]
fn saved_thrown_potion_keeps_its_item_and_custom_tint() {
    let catalog = EntityCatalog::builtin().unwrap();
    let color = Rgba::rgb(0x5a, 0xa1, 0x46);
    let mut stack = NbtCompound::default();
    stack.insert(
        "id".into(),
        NbtValue::String("minecraft:lingering_potion".into()),
    );
    stack.insert("Count".into(), NbtValue::Byte(1));
    let mut tag = NbtCompound::default();
    tag.insert("CustomPotionColor".into(), NbtValue::Int(0x5aa146));
    stack.insert("tag".into(), NbtValue::Compound(tag));
    let mut saved = entity("potion");
    saved.data.insert("Item".into(), NbtValue::Compound(stack));
    let stacks = collect_item_stacks(&scene(saved, 3700), catalog);
    assert_eq!(stacks[0].0.id, "minecraft:lingering_potion");
    assert_eq!(legacy_tint(&stacks[0].0, Some(0)), color);
}

#[test]
fn saved_projectile_stack_overrides_the_default_without_fabricating_unknown_items() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut saved = entity("snowball");
    saved.data.insert(
        "Item".into(),
        NbtValue::Compound(NbtCompound {
            entries: [
                ("id".into(), NbtValue::String("minecraft:apple".into())),
                ("count".into(), NbtValue::Int(17)),
            ]
            .into(),
        }),
    );
    let stacks = collect_item_stacks(&scene(saved, 3465), catalog);
    assert_eq!(stacks[0].0.id, "minecraft:apple");
    assert_eq!(stacks[0].0.count, 17);
    assert!(collect_item_stacks(&scene(entity("item"), 3465), catalog).is_empty());
}
