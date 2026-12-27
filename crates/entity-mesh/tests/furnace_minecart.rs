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

fn write_png(path: &Path, rgba: [u8; 4]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&rgba.repeat(16 * 16)).unwrap();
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
    write_png(
        &root.join("assets/minecraft/textures/block/furnace.png"),
        [255, 0, 0, 255],
    );
    for texture in ["minecart", "minecart/minecart"] {
        write_png(
            &root.join(format!("assets/minecraft/textures/entity/{texture}.png")),
            [255; 4],
        );
    }
    write(
        &root.join("assets/minecraft/blockstates/gold_block.json"),
        r#"{"variants":{"":{"model":"minecraft:block/furnace_off"}}}"#,
    );
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

fn scene(fuel: i16) -> Scene {
    let mut data = NbtCompound::default();
    data.insert("Fuel".to_string(), NbtValue::Short(fuel));
    cart_scene("minecraft:furnace_minecart", data, 4903)
}

fn cart_scene(id: &str, data: NbtCompound, data_version: i32) -> Scene {
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities: vec![Entity {
            id: id.to_string(),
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
            minecraft_data_version: data_version,
            ..Default::default()
        },
        vec![region],
        Vec::new(),
    )
    .unwrap()
}

fn saved_display(name: &str, offset: Option<i32>, legacy_flag: bool) -> NbtCompound {
    let mut state = NbtCompound::default();
    state.insert("Name".into(), NbtValue::String(name.into()));
    let mut data = NbtCompound::default();
    data.insert("DisplayState".into(), NbtValue::Compound(state));
    if let Some(offset) = offset {
        data.insert("DisplayOffset".into(), NbtValue::Int(offset));
    }
    if legacy_flag {
        data.insert("CustomDisplayTile".into(), NbtValue::Byte(1));
    }
    data
}

fn payload_y(mesh: &blockscope_entity_mesh::EntityMesh) -> Vec<f32> {
    mesh.pages
        .iter()
        .flat_map(|page| {
            page.quads
                .iter()
                .filter(|quad| {
                    mesh.textures
                        .get(quad.texture)
                        .is_some_and(|texture| texture.rgba.starts_with(&[255, 0, 0, 255]))
                })
                .flat_map(|quad| page.quad_positions(quad))
                .map(|vertex| vertex[1] + page.origin[1] as f32)
        })
        .collect()
}

#[test]
fn plain_minecart_renders_its_saved_display_at_the_saved_height() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    for version in [3463, 4189, 4325, 5023] {
        let old = version < 4325;
        let render = |data| build(&cart_scene("minecraft:minecart", data, version), dir.path());
        let empty = render(NbtCompound::default());
        assert_eq!(empty.statistics.attachments, 0, "{version}");
        assert_eq!(empty.statistics.quads, 30, "{version}");
        let gold = |offset| render(saved_display("minecraft:gold_block", offset, old));
        let default_height = gold(Some(6));
        let raised = gold(Some(12));
        assert_eq!(raised.statistics.attachments, 1, "{version}");
        assert_eq!(raised.statistics.quads, 36, "{version}");
        let expected_shift = 0.75 * 6.0 / 16.0;
        let bottom = |mesh| payload_y(mesh).into_iter().fold(f32::INFINITY, f32::min);
        assert_eq!(
            bottom(&raised) - bottom(&default_height),
            expected_shift,
            "{version}"
        );
        assert_eq!(
            bottom(&gold(None)),
            bottom(&gold(Some(if old { 0 } else { 6 }))),
            "{version}"
        );
        if old {
            let ignored = render(saved_display("minecraft:gold_block", Some(12), false));
            assert_eq!(ignored.statistics.attachments, 0, "{version}");
            assert_eq!(ignored.statistics.quads, 30, "{version}");
        }
    }
}

#[test]
fn minecart_subclass_distinguishes_default_payload_from_air_and_invalid_state() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    for version in [4189, 4325, 5023] {
        let old = version < 4325;
        let cart = |data| {
            build(
                &cart_scene("minecraft:furnace_minecart", data, version),
                dir.path(),
            )
        };
        let default = cart(NbtCompound::default());
        let mut offset_only = NbtCompound::default();
        offset_only.insert("DisplayOffset".into(), NbtValue::Int(12));
        let air = cart(saved_display("minecraft:air", Some(12), old));
        let wrong_id = cart(saved_display(
            "minecraft:unknown_minecart_test",
            Some(12),
            old,
        ));
        let mut malformed = saved_display("minecraft:gold_block", Some(12), old);
        malformed.insert(
            "DisplayState".into(),
            NbtValue::Compound(NbtCompound::default()),
        );
        let malformed = cart(malformed);
        let offset_only = cart(offset_only);

        assert_eq!(default.statistics.quads, 36, "{version}");
        assert_eq!(air.statistics.quads, 30, "{version}");
        assert_eq!(air.statistics.attachments, 0, "{version}");
        let expected = if old { &air } else { &offset_only };
        assert_eq!(payload_y(&wrong_id), payload_y(expected), "{version}");
        assert_eq!(payload_y(&malformed), payload_y(expected), "{version}");
        assert_eq!(
            wrong_id.statistics.quads, expected.statistics.quads,
            "{version}"
        );
        assert_eq!(
            malformed.statistics.quads, expected.statistics.quads,
            "{version}"
        );
        let shift = if old { 0.0 } else { 0.75 * 6.0 / 16.0 };
        let bottom = |mesh| payload_y(mesh).into_iter().fold(f32::INFINITY, f32::min);
        assert_eq!(bottom(&offset_only) - bottom(&default), shift, "{version}");
    }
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
