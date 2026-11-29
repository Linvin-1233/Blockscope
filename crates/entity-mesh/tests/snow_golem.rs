use blockscope_entity_mesh::{EntityMeshInputs, SpecialEntityRegistry, build_entity_mesh};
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
        &root.join("assets/minecraft/blockstates/carved_pumpkin.json"),
        r#"{"variants":{"":{"model":"minecraft:block/carved_pumpkin"}}}"#,
    );
    write(
        &root.join("assets/minecraft/models/block/carved_pumpkin.json"),
        r##"{
            "textures": {"all": "block/carved_pumpkin"},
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
    write_png(&root.join("assets/minecraft/textures/block/carved_pumpkin.png"));
    write_png(&root.join("assets/minecraft/textures/entity/snow_golem/snow_golem.png"));
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

fn scene(pumpkin: bool) -> Scene {
    let mut data = NbtCompound::default();
    data.insert("Pumpkin".to_string(), NbtValue::Byte(i8::from(pumpkin)));
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: 4903,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities: vec![Entity {
            id: "minecraft:snow_golem".to_string(),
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
    let materials = MaterialSet::open(source(root)).unwrap();
    let block_snapshot = materials.snapshot([BlockStateKey::simple("minecraft:carved_pumpkin")]);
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

fn bounds(mesh: &blockscope_entity_mesh::EntityMesh) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for page in &mesh.pages {
        for quad in &page.quads {
            for position in page.quad_positions(quad) {
                for axis in 0..3 {
                    min[axis] = min[axis].min(position[axis]);
                    max[axis] = max[axis].max(position[axis]);
                }
            }
        }
    }
    (min, max)
}

fn quads_above(mesh: &blockscope_entity_mesh::EntityMesh, y: f32) -> Vec<[f32; 3]> {
    mesh.pages
        .iter()
        .flat_map(|page| {
            page.quads
                .iter()
                .filter(|quad| {
                    page.quad_positions(quad)
                        .iter()
                        .any(|position| position[1] > y)
                })
                .flat_map(|quad| page.quad_positions(quad))
        })
        .collect()
}

#[test]
fn snow_golem_pumpkin_is_a_block_layer_on_the_head() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let with_pumpkin = build(&scene(true), dir.path());
    let without_pumpkin = build(&scene(false), dir.path());

    assert!(
        with_pumpkin.pages[0].quads.len() > without_pumpkin.pages[0].quads.len(),
        "pumpkin should add a six-face block layer"
    );
    let positions = quads_above(&with_pumpkin, 1.75);
    let min_x = positions.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
    let max_x = positions
        .iter()
        .map(|p| p[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let min_y = positions.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let max_y = positions
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max);
    let min_z = positions.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
    let max_z = positions
        .iter()
        .map(|p| p[2])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!((min_x - 7.6875).abs() < 1.0e-5, "min x {min_x}");
    assert!((max_x - 8.3125).abs() < 1.0e-5, "max x {max_x}");
    assert!((min_y - 1.28125).abs() < 1.0e-5, "min y {min_y}");
    assert!((max_y - 1.90625).abs() < 1.0e-5, "max y {max_y}");
    assert!((min_z - 7.6875).abs() < 1.0e-5, "min z {min_z}");
    assert!((max_z - 8.3125).abs() < 1.0e-5, "max z {max_z}");

    let (_, no_pumpkin_max) = bounds(&without_pumpkin);
    assert!(
        (no_pumpkin_max[1] - 1.71875).abs() < 1.0e-5,
        "no-pumpkin max {no_pumpkin_max:?}"
    );
}
