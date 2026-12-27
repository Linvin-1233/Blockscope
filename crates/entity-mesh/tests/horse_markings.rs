use blockscope_entity_mesh::{EntityMeshInputs, SpecialEntityRegistry, build_entity_mesh};
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn write_png(path: &Path, rgba: [u8; 4]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let mut pixels = Vec::new();
    for _ in 0..16 * 16 {
        pixels.extend_from_slice(&rgba);
    }
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
}

fn pack(root: &Path) {
    write_png(
        &root.join("assets/minecraft/textures/entity/horse/horse_black.png"),
        [0, 0, 0, 255],
    );
    write_png(
        &root.join("assets/minecraft/textures/entity/horse/horse_markings_white.png"),
        [255, 255, 255, 0],
    );
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

fn scene(variant: i32, version: i32) -> Scene {
    let mut data = NbtCompound::default();
    data.insert("Variant".to_string(), NbtValue::Int(variant));
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: version,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities: vec![Entity {
            id: "minecraft:horse".to_string(),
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
            minecraft_data_version: version,
            ..Default::default()
        },
        vec![region],
        Vec::new(),
    )
    .unwrap()
}

fn build(scene: &Scene, root: &Path) -> blockscope_entity_mesh::EntityMesh {
    let materials = EntityMaterialSet::open(source(root)).unwrap();
    let snapshot = materials.snapshot(scene);
    let specials = SpecialEntityRegistry::default();
    build_entity_mesh(
        scene,
        &EntityMeshInputs {
            materials: None,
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
fn horse_markings_repeat_the_model_with_the_overlay_texture() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());

    let plain = build(&scene(4, 4903), dir.path());
    let marked = build(&scene(260, 4903), dir.path());
    assert_eq!(marked.statistics.quads, plain.statistics.quads * 2);
    assert_eq!(marked.textures.len(), 2);
    assert_eq!(plain.textures.len(), 1);

    let textures = marked
        .pages
        .iter()
        .flat_map(|page| page.quads.iter().map(|quad| quad.texture))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(textures.len(), 2);
}

#[test]
fn historical_horse_markings_ignore_bits_above_the_marking_byte() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());

    let build = |variant| build(&scene(variant, 4556), dir.path());
    let plain = build(4);
    let marked = build(260);
    let high_marked = build(65536 + 260);
    let high_plain = build(65536 + 4);
    assert_eq!(high_marked.statistics.quads, marked.statistics.quads);
    assert_eq!(high_marked.textures.len(), 2);
    assert_eq!(high_plain.statistics.quads, plain.statistics.quads);
    assert_eq!(high_plain.textures.len(), 1);
}
