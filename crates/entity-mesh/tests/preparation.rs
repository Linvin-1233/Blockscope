#[path = "preparation/stream.rs"]
mod stream;

use blockscope_entity_mesh::{
    EntityContentOptions, PreparedSceneMesh, ScenePreparationError, ScenePreparationOptions,
    has_supplemental_geometry, prepare_scene_mesh, prepare_scene_stream,
};
use blockscope_material::{AssetSource, MaterialSet};
use blockscope_mesh::{MeshBuildOptions, MeshLimits, MeshStatistics};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::{
    BlockEntity, BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata,
};
use std::collections::BTreeMap;
use std::ops::ControlFlow;

fn scene(block: &str, with_entity: bool, with_text: bool) -> Scene {
    let mut data = NbtCompound::default();
    data.insert("Text1".into(), NbtValue::String("visible text".into()));
    Scene::new(
        SceneMetadata {
            minecraft_data_version: 4903,
            litematic_version: 7,
            ..Default::default()
        },
        vec![Region {
            name: "main".into(),
            origin: [-1, 0, -1],
            size: [1; 3],
            data_version: 4903,
            palette: vec![BlockStateKey::new(block.to_string(), BTreeMap::new())],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            block_entities: if with_text {
                vec![BlockEntity {
                    id: "minecraft:sign".into(),
                    local_pos: [0; 3],
                    data,
                }]
            } else {
                Vec::new()
            },
            entities: if with_entity {
                vec![Entity {
                    id: "minecraft:zombie".into(),
                    local_pos: [32.0, 0.0, 32.0],
                    rotation: [0.0; 2],
                    motion: None,
                    data: NbtCompound::default(),
                }]
            } else {
                Vec::new()
            },
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        Vec::new(),
    )
    .unwrap()
}

fn compare_stream(
    scene: &Scene,
    materials: Option<&MaterialSet>,
    options: ScenePreparationOptions,
    full: &PreparedSceneMesh,
) {
    let stream = prepare_scene_stream(scene, materials, &MeshLimits::default(), options).unwrap();
    assert_eq!(stream.render_bounds, full.render_bounds);
    assert_eq!(
        serde_json::to_value(&stream.report).unwrap(),
        serde_json::to_value(&full.report).unwrap()
    );
    assert_eq!(stream.textures.len(), full.textures.len());
    for id in 0..full.textures.len() as u16 {
        assert_eq!(
            stream.textures.get(id).unwrap().rgba,
            full.textures.get(id).unwrap().rgba
        );
        assert_eq!(
            stream.textures.entity_texture_pass(id),
            full.textures.entity_texture_pass(id)
        );
    }
    assert_eq!(
        stream.requires_cpu,
        full.mesh.has_billboards()
            || full
                .mesh
                .pages
                .iter()
                .flat_map(|p| &p.quads)
                .any(|q| { full.textures.entity_texture_pass(q.texture).is_some() })
    );
    for _ in 0..2 {
        let mut pages = Vec::new();
        let flow = stream
            .try_stream_pages(None, |batch| {
                pages.extend(batch);
                ControlFlow::<()>::Continue(())
            })
            .unwrap();
        assert_eq!(flow, ControlFlow::Continue(full.mesh.statistics.clone()));
        assert_eq!(pages, full.mesh.pages);
    }
}

#[test]
fn switches_do_not_load_or_report_disabled_content() {
    let scene = scene("minecraft:oak_sign", true, true);
    let hash = scene.scene_hash();
    for include_entities in [false, true] {
        for include_block_entity_details in [false, true] {
            let content = EntityContentOptions {
                include_entities,
                include_block_entity_details,
            };
            let options = ScenePreparationOptions {
                content,
                threads: 1,
                ..Default::default()
            };
            let prepared =
                prepare_scene_mesh(&scene, None, &MeshLimits::default(), options, None).unwrap();
            compare_stream(&scene, None, options, &prepared);
            assert_eq!(
                prepared.report.entities.entities,
                u64::from(include_entities)
            );
            assert_eq!(prepared.report.content, content);
            let missing_text = prepared
                .report
                .diagnostics
                .iter()
                .any(|d| d.code == "ENTITY_MESH_MISSING_TEXT");
            assert_eq!(missing_text, include_block_entity_details);
            assert_eq!(
                prepared.render_bounds.max_exclusive[0] > 30,
                include_entities
            );
            assert_eq!(
                has_supplemental_geometry(&scene, content),
                include_entities || include_block_entity_details
            );
        }
    }
    assert_eq!(
        scene.scene_hash(),
        hash,
        "preparation never changes parser identity"
    );
}

#[test]
fn base_geometry_overhang_expands_camera_bounds_without_nbt() {
    let scene = scene("minecraft:red_banner", false, false);
    let prepared = prepare_scene_mesh(
        &scene,
        None,
        &MeshLimits::default(),
        ScenePreparationOptions {
            threads: 1,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert!(blockscope_entity_mesh::requires_prepared_bounds(&scene));
    assert!(prepared.render_bounds.max_exclusive[1] > scene.bounds.max_exclusive[1]);
    assert_eq!(scene.bounds.max_exclusive[1], 1);
    assert_eq!(
        blockscope_entity_mesh::static_block_render_bounds(&scene).unwrap(),
        prepared.render_bounds
    );
    assert_eq!(
        prepared.report.render_bounds.max_exclusive,
        prepared.render_bounds.max_exclusive
    );
}

fn write_pixel(path: std::path::PathBuf, value: u8) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[value; 4])
        .unwrap();
}

#[test]
fn static_overhang_bounds_report_integer_overflow_without_panicking() {
    let mut scene = scene("minecraft:red_banner", false, false);
    scene.regions[0].origin[1] = i64::MAX - 1;
    let scene = Scene::new(scene.metadata, scene.regions, Vec::new()).unwrap();
    let error = blockscope_entity_mesh::static_block_render_bounds(&scene).unwrap_err();
    assert_eq!(error.code, "ENTITY_MESH_COORDINATE");
}

#[test]
fn later_air_regions_hide_base_overhangs_from_ray_path_bounds() {
    let scene = scene("minecraft:red_banner", false, false);
    let mut regions = scene.regions.clone();
    let mut air = regions[0].clone();
    air.name = "later-air".into();
    air.palette[0] = BlockStateKey::simple("minecraft:air");
    regions.push(air);
    let scene = Scene::new(scene.metadata, regions, Vec::new()).unwrap();
    assert_eq!(
        blockscope_entity_mesh::static_block_render_bounds(&scene).unwrap(),
        scene.bounds
    );
}

#[test]
fn saved_text_display_loads_nested_custom_fonts_before_snapshotting() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("assets/minecraft");
    std::fs::create_dir_all(root.join("font")).unwrap();
    std::fs::create_dir_all(root.join("textures/font")).unwrap();
    for font in ["default", "custom"] {
        std::fs::write(root.join(format!("font/{font}.json")),
            r#"{"providers":[{"type":"bitmap","file":"minecraft:font/test.png","ascent":1,"height":1,"chars":["A"]}]}"#).unwrap();
    }
    let file = std::fs::File::create(root.join("textures/font/test.png")).unwrap();
    let mut encoder = png::Encoder::new(file, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255; 4])
        .unwrap();
    let mut source = blockscope_material::AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = blockscope_material::MaterialSet::open(source).unwrap();
    let mut scene = scene("minecraft:air", true, false);
    scene.regions[0].entities[0].id = "minecraft:text_display".into();
    scene.regions[0].entities[0].data.insert(
        "text".into(),
        NbtValue::String(r#"{"text":"","extra":[{"text":"A","font":"minecraft:custom"}]}"#.into()),
    );
    let prepared = prepare_scene_mesh(
        &scene,
        Some(&materials),
        &MeshLimits::default(),
        ScenePreparationOptions {
            threads: 1,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(prepared.report.resources.text.fonts_loaded, 2);
    compare_stream(
        &scene,
        Some(&materials),
        ScenePreparationOptions {
            threads: 1,
            ..Default::default()
        },
        &prepared,
    );
    assert!(prepared.mesh.statistics.quads > 0);
    assert!(
        !prepared
            .report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "ENTITY_MESH_MISSING_TEXT")
    );
}

#[test]
fn pure_block_report_keeps_missing_texture_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("assets/minecraft");
    std::fs::create_dir_all(root.join("blockstates")).unwrap();
    std::fs::create_dir_all(root.join("models/block")).unwrap();
    std::fs::write(
        root.join("blockstates/probe.json"),
        r#"{"variants":{"":{"model":"minecraft:block/probe"}}}"#,
    )
    .unwrap();
    std::fs::write(root.join("models/block/probe.json"), r##"{"textures":{"all":"block/not_here"},"elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{"up":{"texture":"#all"}}}]}"##).unwrap();
    let mut source = blockscope_material::AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = blockscope_material::MaterialSet::open(source).unwrap();
    let scene = scene("minecraft:probe", false, false);
    let prepared = prepare_scene_mesh(
        &scene,
        Some(&materials),
        &MeshLimits::default(),
        ScenePreparationOptions {
            threads: 1,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert!(
        prepared
            .report
            .resources
            .missing_texture_paths
            .iter()
            .any(|path| path.contains("block/not_here")),
        "{:?}",
        prepared.report.resources
    );
}

#[test]
fn structured_preparation_keeps_unused_palette_models_and_portal_asset_policy() {
    let original = scene("minecraft:stone", false, false);
    let unused = BlockStateKey::simple("minecraft:oak_slab");
    let portal = BlockStateKey::simple("minecraft:end_gateway");
    let mut region = original.regions[0].clone();
    region.palette.extend([unused.clone(), portal.clone()]);
    let scene = Scene::new(original.metadata, vec![region], Vec::new()).unwrap();
    let materials =
        blockscope_material::MaterialSet::open(blockscope_material::AssetSource::new()).unwrap();
    for source in [None, Some(&materials)] {
        let prepared = prepare_scene_mesh(
            &scene,
            source,
            &MeshLimits::default(),
            ScenePreparationOptions {
                mesh: blockscope_mesh::MeshBuildOptions {
                    structured: true,
                    ..Default::default()
                },
                threads: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert_eq!(prepared.snapshot.is_some(), source.is_some());
        if let Some(snapshot) = &prepared.snapshot {
            assert!(snapshot.contains(&unused));
            assert!(!snapshot.contains(&portal));
        }
        let direct = match source {
            Some(materials) => blockscope_mesh::BlockCatalog::resolve(materials, &unused),
            None => blockscope_mesh::BlockCatalog::resolve(
                &blockscope_mesh::ColorBlockCatalog::default(),
                &unused,
            ),
        };
        let id = prepared.mesh.state_id(&unused.name).unwrap();
        assert_eq!(
            prepared.mesh.state_model(id).unwrap(),
            direct.model.as_ref()
        );
        assert_eq!(prepared.mesh.states[id as usize].color, direct.color);
    }
}

#[test]
fn unused_palette_entries_do_not_request_textures_or_expand_bounds() {
    let original = scene("minecraft:stone", false, false);
    let mut region = original.regions[0].clone();
    region.size = [2, 1, 1];
    region.states = PackedIndices::from_values(2, &[0, 0]).unwrap();
    region.palette.extend([
        BlockStateKey::simple("minecraft:end_gateway"),
        BlockStateKey::simple("minecraft:end_portal"),
        BlockStateKey::simple("minecraft:red_banner"),
        BlockStateKey::simple("example:unused_missing_model"),
    ]);
    let scene = Scene::new(original.metadata, vec![region], Vec::new()).unwrap();
    let materials =
        blockscope_material::MaterialSet::open(blockscope_material::AssetSource::new()).unwrap();
    let prepared = prepare_scene_mesh(
        &scene,
        Some(&materials),
        &MeshLimits::default(),
        Default::default(),
        None,
    )
    .unwrap();
    assert_eq!(prepared.mesh.statistics.blocks_rendered, 2);
    assert_eq!(
        prepared.report.resources.missing_texture_paths,
        ["block/stone"]
    );
    assert_eq!(materials.textures().missing_paths(), ["block/stone"]);
    assert_eq!(prepared.render_bounds, scene.bounds);
    assert!(!blockscope_entity_mesh::requires_prepared_bounds(&scene));
    assert_eq!(
        blockscope_entity_mesh::static_block_render_bounds(&scene).unwrap(),
        scene.bounds
    );
}

#[test]
fn asset_free_carried_blocks_render_without_loading_unneeded_fonts() {
    let mut scene = scene("minecraft:air", true, false);
    scene.regions[0].entities[0].id = "minecraft:enderman".into();
    let options = ScenePreparationOptions {
        max_texture_bytes: 0,
        threads: 1,
        ..Default::default()
    };
    let base = prepare_scene_mesh(&scene, None, &MeshLimits::default(), options, None).unwrap();
    let mut state = NbtCompound::default();
    state.insert("Name".into(), NbtValue::String("minecraft:stone".into()));
    scene.regions[0].entities[0]
        .data
        .insert("carriedBlockState".into(), NbtValue::Compound(state));
    let carried = prepare_scene_mesh(&scene, None, &MeshLimits::default(), options, None).unwrap();
    assert_eq!(
        carried.mesh.statistics.quads,
        base.mesh.statistics.quads + 6
    );
    assert_eq!(carried.report.resources.text.fonts_loaded, 0);
    assert_eq!(carried.textures.bytes(), 0);
    assert!(
        !carried
            .report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "ENTITY_MESH_MISSING_BLOCK")
    );
}

#[test]
fn pure_block_preparation_does_not_allocate_font_or_item_textures() {
    let scene = scene("minecraft:stone", false, false);
    let prepared = prepare_scene_mesh(
        &scene,
        None,
        &MeshLimits::default(),
        ScenePreparationOptions {
            max_texture_bytes: 0,
            threads: 1,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(prepared.textures.bytes(), 0);
    assert_eq!(prepared.report.resources.items.items_loaded, 0);
    assert_eq!(prepared.report.resources.text.fonts_loaded, 0);
    assert!(!has_supplemental_geometry(
        &scene,
        EntityContentOptions::default()
    ));
}
