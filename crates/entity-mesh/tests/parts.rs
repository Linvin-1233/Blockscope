use blockscope_entity::EntityCatalog;
use blockscope_entity_mesh::{EntityMeshInputs, SpecialEntityRegistry, build_entity_mesh};
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use serde_json::json;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn write_texture(root: &Path, path: &str, color: [u8; 4]) {
    let path = root
        .join("assets/minecraft/textures")
        .join(path)
        .with_extension("png");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for _ in 0..16 * 16 {
        rgba.extend_from_slice(&color);
    }
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&rgba).unwrap();
    writer.finish().unwrap();
}

fn catalog() -> &'static EntityCatalog {
    let versions = json!({
        "schemaVersion": 1,
        "versions": [{ "label": "1.20", "dataVersion": 3700 }]
    })
    .to_string();
    let models = json!({
        "schemaVersion": 1,
        "families": [{
            "id": "test_box",
            "textureSize": [64, 64],
            "parts": [{
                "name": "body",
                "pivot": [0, 0, 0],
                "boxes": [{
                    "from": [0, 0, 0],
                    "to": [16, 16, 16],
                    "uv": [0, 0],
                    "texture": 0
                }]
            }],
            "reviewed": false,
            "sourceVersion": "1.20"
        }]
    })
    .to_string();
    let entities = json!({
        "schemaVersion": 1,
        "entities": [{
            "id": "minecraft:test_box",
            "versions": { "min": 0, "max": null },
            "category": "misc",
            "dimensions": { "width": 1.0, "height": 1.0 },
            "defaultVariant": "default",
            "variants": [{
                "id": "default",
                "model": {
                    "kind": "parts",
                    "family": "test_box",
                    "textures": ["entity/test"]
                },
                "reviewed": false,
                "sourceVersion": "1.20"
            }]
        }]
    })
    .to_string();
    Box::leak(Box::new(
        EntityCatalog::from_json(&versions, &[&entities], &[&models]).unwrap(),
    ))
}

fn source() -> (tempfile::TempDir, AssetSource) {
    let dir = tempfile::tempdir().unwrap();
    write_texture(dir.path(), "entity/test", [255, 0, 0, 255]);
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    (dir, source)
}

fn entity(yaw: f32) -> Entity {
    let mut data = NbtCompound::default();
    data.insert("Color".to_string(), NbtValue::Byte(14));
    Entity {
        id: "minecraft:test_box".to_string(),
        local_pos: [8.0, 0.0, 8.0],
        rotation: [yaw, 0.0],
        motion: None,
        data,
    }
}

fn scene(yaw: f32) -> Scene {
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: 3700,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities: vec![entity(yaw)],
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    Scene::new(
        SceneMetadata {
            litematic_version: 7,
            minecraft_data_version: 3700,
            ..Default::default()
        },
        vec![region],
        Vec::new(),
    )
    .unwrap()
}

#[test]
fn builds_parts_pages_textures_and_bounds() {
    let (_dir, source) = source();
    let scene = scene(0.0);
    let set = EntityMaterialSet::open_with_catalog(source, catalog());
    let snapshot = set.snapshot(&scene);
    let specials = SpecialEntityRegistry::default();
    let mesh = build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: None,
            entities: &snapshot,
            items: None,
            text: None,
            specials: &specials,
            limits: Default::default(),
        },
    )
    .unwrap();

    assert_eq!(mesh.statistics.entities, 1);
    assert_eq!(mesh.statistics.rendered, 1);
    assert_eq!(mesh.statistics.parts, 1);
    assert_eq!(mesh.statistics.boxes, 1);
    assert_eq!(mesh.statistics.quads, 6);
    assert_eq!(mesh.statistics.vertices, 24);
    assert_eq!(mesh.statistics.pages, 1);
    assert_eq!(mesh.statistics.by_kind.parts, 1);
    assert_eq!(mesh.textures.len(), 1);
    assert_eq!(mesh.pages[0].origin, [0, 0, 0]);
    assert_eq!(mesh.pages[0].quads.len(), 6);
    assert!(mesh.pages[0].quads.iter().all(|quad| quad.texture == 0));
    assert!(mesh.bounds.max_exclusive[0] >= 8);
    assert!(mesh.bounds.max_exclusive[2] >= 8);
}

#[test]
fn yaw_rotates_the_box_around_the_entity_origin() {
    let (_dir, source) = source();
    let scene = scene(90.0);
    let set = EntityMaterialSet::open_with_catalog(source, catalog());
    let snapshot = set.snapshot(&scene);
    let specials = SpecialEntityRegistry::default();
    let mesh = build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: None,
            entities: &snapshot,
            items: None,
            text: None,
            specials: &specials,
            limits: Default::default(),
        },
    )
    .unwrap();

    let positions = mesh.pages[0]
        .quads
        .iter()
        .flat_map(|quad| mesh.pages[0].quad_positions(quad))
        .collect::<Vec<_>>();
    let min_x = positions
        .iter()
        .map(|position| position[0])
        .fold(f32::INFINITY, f32::min);
    let max_x = positions
        .iter()
        .map(|position| position[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let min_z = positions
        .iter()
        .map(|position| position[2])
        .fold(f32::INFINITY, f32::min);
    let max_z = positions
        .iter()
        .map(|position| position[2])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!((min_x - 8.0).abs() < 1e-5);
    assert!((max_x - 9.0).abs() < 1e-5);
    assert!((min_z - 7.0).abs() < 1e-5);
    assert!((max_z - 8.0).abs() < 1e-5);
}

#[test]
fn invisible_experimental_breeze_keeps_only_the_eyes_and_wind_layers() {
    let dir = tempfile::tempdir().unwrap();
    write_texture(dir.path(), "entity/breeze/breeze", [255, 0, 0, 255]);
    write_texture(dir.path(), "entity/breeze/breeze_wind", [0, 0, 255, 255]);
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = EntityMaterialSet::open(source).unwrap();
    let specials = SpecialEntityRegistry::default();

    for version in [3698, 3700] {
        let mut scene = scene(0.0);
        scene.metadata.minecraft_data_version = version;
        scene.regions[0].data_version = version;
        let breeze = &mut scene.regions[0].entities[0];
        breeze.id = "minecraft:breeze".into();
        breeze.data.insert("Invisible".into(), NbtValue::Byte(1));
        let mesh = build_entity_mesh(
            &scene,
            &EntityMeshInputs {
                materials: None,
                entities: &materials.snapshot(&scene),
                items: None,
                text: None,
                specials: &specials,
                limits: Default::default(),
            },
        )
        .unwrap();

        assert_eq!(mesh.statistics.boxes, 9, "{version}: two eyes, seven wind");
        assert_eq!(mesh.statistics.missing_textures, 0, "{version}");
        let mut shared_atlas_quads = 0;
        for page in &mesh.pages {
            for quad in &page.quads {
                if mesh.textures.get(quad.texture).unwrap().rgba[0] == 255 {
                    shared_atlas_quads += 1;
                    assert!(
                        page.quad_positions(quad)
                            .iter()
                            .all(|position| position[1] >= 21.0 / 16.0),
                        "{version}: body-atlas quads must be from the eyes"
                    );
                }
            }
        }
        assert_eq!(shared_atlas_quads, 12, "{version}");
    }
}
