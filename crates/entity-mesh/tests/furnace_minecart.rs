use blockscope_entity::EntityCatalog;
use blockscope_entity_mesh::{
    EntityMeshInputs, SpecialEntityRegistry, build_entity_mesh, collect_block_states,
};
use blockscope_material::{AssetSource, EntityMaterialSet, MaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn write_png(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255u8; 16 * 16 * 4]).unwrap();
    writer.finish().unwrap();
}

fn pack(root: &Path) {
    write(
        &root.join("assets/minecraft/blockstates/furnace.json"),
        r#"{"variants":{
            "lit=false":{"model":"minecraft:block/furnace_off"},
            "lit=true":{"model":"minecraft:block/furnace_on"}
        }}"#,
    );
    write(
        &root.join("assets/minecraft/models/block/furnace_off.json"),
        r##"{
            "textures": {"all": "block/furnace"},
            "elements": [{
                "from": [0, 0, 0],
                "to": [16, 8, 16],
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
    write(
        &root.join("assets/minecraft/models/block/furnace_on.json"),
        r##"{
            "textures": {"all": "block/furnace"},
            "elements": [
                {
                    "from": [0, 0, 0],
                    "to": [16, 8, 16],
                    "faces": {
                        "down": {"texture": "#all"},
                        "up": {"texture": "#all"},
                        "north": {"texture": "#all"},
                        "south": {"texture": "#all"},
                        "west": {"texture": "#all"},
                        "east": {"texture": "#all"}
                    }
                },
                {
                    "from": [0, 8, 0],
                    "to": [16, 16, 16],
                    "faces": {
                        "down": {"texture": "#all"},
                        "up": {"texture": "#all"},
                        "north": {"texture": "#all"},
                        "south": {"texture": "#all"},
                        "west": {"texture": "#all"},
                        "east": {"texture": "#all"}
                    }
                }
            ]
        }"##,
    );
    write_png(&root.join("assets/minecraft/textures/block/furnace.png"));
    write_png(&root.join("assets/minecraft/textures/entity/minecart/minecart.png"));
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

fn scene(fuel: i16) -> Scene {
    let mut data = NbtCompound::default();
    data.insert("Fuel".to_string(), NbtValue::Short(fuel));
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: 4903,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities: vec![Entity {
            id: "minecraft:furnace_minecart".to_string(),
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
            minecraft_data_version: 4903,
            ..Default::default()
        },
        vec![region],
        Vec::new(),
    )
    .unwrap()
}

fn build(scene: &Scene, root: &Path) -> blockscope_entity_mesh::EntityMesh {
    let states = collect_block_states(scene, EntityCatalog::builtin().unwrap());
    let materials = MaterialSet::open(source(root)).unwrap();
    let block_snapshot = materials.snapshot(states);
    let entity_materials = EntityMaterialSet::open(source(root)).unwrap();
    let snapshot = entity_materials.snapshot(scene);
    let specials = SpecialEntityRegistry::default();
    build_entity_mesh(
        scene,
        &EntityMeshInputs {
            materials: Some(&block_snapshot),
            entities: &snapshot,
            items: None,
            text: None,
            specials: &specials,
            limits: Default::default(),
        },
    )
    .unwrap()
}

#[test]
fn furnace_minecart_fuel_selects_the_lit_display_model() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let cold_scene = scene(0);
    let hot_scene = scene(1);

    let cold_states = collect_block_states(&cold_scene, EntityCatalog::builtin().unwrap());
    let hot_states = collect_block_states(&hot_scene, EntityCatalog::builtin().unwrap());
    assert_eq!(
        cold_states
            .iter()
            .find(|state| state.name == "minecraft:furnace")
            .and_then(|state| state.properties.get("lit"))
            .map(String::as_str),
        Some("false")
    );
    assert_eq!(
        hot_states
            .iter()
            .find(|state| state.name == "minecraft:furnace")
            .and_then(|state| state.properties.get("lit"))
            .map(String::as_str),
        Some("true")
    );

    let cold = build(&cold_scene, dir.path());
    let hot = build(&hot_scene, dir.path());
    assert_eq!(hot.statistics.quads, cold.statistics.quads + 6);
    assert_eq!(hot.statistics.missing_textures, 0);
}
