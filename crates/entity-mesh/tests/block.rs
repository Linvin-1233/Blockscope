use blockscope_entity::EntityCatalog;
use blockscope_entity_mesh::{
    EntityMeshInputs, SpecialEntityRegistry, build_entity_mesh, collect_block_states,
};
use blockscope_material::{AssetSource, EntityMaterialSet, MaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use serde_json::json;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn write_texture(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255u8; 16 * 16 * 4]).unwrap();
    writer.finish().unwrap();
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

fn pack(root: &Path) {
    write(
        &root.join("assets/minecraft/blockstates/test_block.json"),
        r#"{"variants":{"":{"model":"minecraft:block/test_block"}}}"#,
    );
    write(
        &root.join("assets/minecraft/models/block/test_block.json"),
        r##"{
            "textures": {"all": "block/test_block"},
            "elements": [{
                "from": [0, 0, 0],
                "to": [16, 16, 16],
                "faces": {
                    "down": {"texture": "#all"},
                    "up": {"texture": "#all"},
                    "north": {"texture": "#all"},
                    "south": {"texture": "#all"},
                    "west": {"texture": "#all"},
                    "east": {"texture": "#all"}
                }
            }]
        }"##,
    );
    write_texture(&root.join("assets/minecraft/textures/block/test_block.png"));
}

fn catalog() -> &'static EntityCatalog {
    let versions = json!({
        "schemaVersion": 1,
        "versions": [{ "label": "1.20", "dataVersion": 3700 }]
    })
    .to_string();
    let models = json!({"schemaVersion": 1, "families": []}).to_string();
    let entities = json!({
        "schemaVersion": 1,
        "entities": [{
            "id": "minecraft:falling_block",
            "versions": { "min": 0, "max": null },
            "category": "misc",
            "dimensions": { "width": 0.98, "height": 0.98 },
            "defaultVariant": "default",
            "variants": [{
                "id": "default",
                "model": { "kind": "block", "state": "BlockState" },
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

fn scene() -> Scene {
    let mut data = NbtCompound::default();
    data.insert(
        "BlockState".to_string(),
        NbtValue::String("minecraft:test_block".to_string()),
    );
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: 3700,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities: vec![Entity {
            id: "minecraft:falling_block".to_string(),
            local_pos: [8.0, 0.0, 8.0],
            rotation: [0.0, 0.0],
            motion: None,
            data,
        }],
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
fn falling_block_uses_the_material_snapshot_and_centers_the_model() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let state = BlockStateKey::simple("minecraft:test_block");
    let materials = MaterialSet::open(source(dir.path())).unwrap();
    let snapshot = materials.snapshot([state.clone()]);
    let scene = scene();
    let entity_materials = EntityMaterialSet::open_with_catalog(source(dir.path()), catalog());
    let entity_snapshot = entity_materials.snapshot(&scene);
    let specials = SpecialEntityRegistry::default();
    let mesh = build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: Some(&snapshot),
            entities: &entity_snapshot,
            items: None,
            text: None,
            specials: &specials,
            limits: Default::default(),
        },
    )
    .unwrap();

    assert_eq!(mesh.statistics.by_kind.block, 1);
    assert_eq!(mesh.statistics.rendered, 1);
    assert_eq!(mesh.statistics.quads, 6);
    assert_eq!(mesh.pages[0].origin, [0, 0, 0]);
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
    assert!((min_x - 7.5).abs() < 1e-5);
    assert!((max_x - 8.5).abs() < 1e-5);

    let states = collect_block_states(&scene, catalog());
    assert_eq!(states, vec![state]);
}

#[test]
fn parses_legacy_name_and_properties_for_block_entities() {
    let state = blockscope_entity_mesh::block_state_from_nbt(&NbtValue::Compound({
        let mut properties = NbtCompound::default();
        properties.insert("level".to_string(), NbtValue::String("3".to_string()));
        let mut compound = NbtCompound::default();
        compound.insert(
            "Name".to_string(),
            NbtValue::String("minecraft:composter".to_string()),
        );
        compound.insert("Properties".to_string(), NbtValue::Compound(properties));
        compound
    }))
    .unwrap();
    assert_eq!(state.name, "minecraft:composter");
    assert_eq!(state.properties.get("level").unwrap(), "3");
}
