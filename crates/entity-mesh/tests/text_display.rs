use blockscope_entity_mesh::{EntityMeshInputs, SpecialEntityRegistry, build_entity_mesh};
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use blockscope_text::TextRenderer;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn write_glyph_grid(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut rgba = vec![0u8; 16 * 16 * 4];
    for row in 0..2 {
        for column in 0..2 {
            for y in 0..8 {
                for x in 0..4 {
                    let px = column * 8 + x;
                    let py = row * 8 + y;
                    let index = (py * 16 + px) * 4;
                    rgba[index..index + 4].copy_from_slice(&[255, 255, 255, 255]);
                }
            }
        }
    }
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&rgba).unwrap();
    writer.finish().unwrap();
}

fn pack(root: &Path) {
    let font_dir = root.join("assets/minecraft/font");
    fs::create_dir_all(&font_dir).unwrap();
    write(
        &font_dir.join("default.json"),
        r#"{
            "providers": [
                { "type": "space", "advances": { " ": 4 } },
                {
                    "type": "bitmap",
                    "file": "minecraft:font/ascii.png",
                    "ascent": 7,
                    "height": 8,
                    "chars": ["AB", " ?"]
                }
            ]
        }"#,
    );
    write_glyph_grid(&root.join("assets/minecraft/textures/font/ascii.png"));
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

fn scene() -> Scene {
    let mut data = NbtCompound::default();
    data.insert("text".to_string(), NbtValue::String("AB".to_string()));
    data.insert("line_width".to_string(), NbtValue::Int(200));
    data.insert("text_opacity".to_string(), NbtValue::Int(255));
    data.insert("background".to_string(), NbtValue::Int(0x40000000));
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: 3700,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities: vec![Entity {
            id: "minecraft:text_display".to_string(),
            local_pos: [8.0, 8.0, 8.0],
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
fn text_display_emits_background_and_glyph_quads() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let scene = scene();
    let entity_materials = EntityMaterialSet::open(source(dir.path())).unwrap();
    let entity_snapshot = entity_materials.snapshot(&scene);
    let text_renderer = TextRenderer::open(source(dir.path())).unwrap();
    let text_snapshot = text_renderer.snapshot();
    let specials = SpecialEntityRegistry::default();
    let mesh = build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: None,
            entities: &entity_snapshot,
            items: None,
            text: Some(&text_snapshot),
            specials: &specials,
            limits: Default::default(),
        },
    )
    .unwrap();
    assert_eq!(mesh.statistics.by_kind.display, 1);
    assert_eq!(mesh.statistics.missing_models, 0);
    assert!(mesh.statistics.quads >= 3, "background plus two glyphs");
    assert!(
        mesh.pages[0]
            .quads
            .iter()
            .all(|quad| quad.texture != blockscope_mesh::NO_TEXTURE)
    );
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
    assert!(max_x > min_x);
    assert!((min_x - 8.0).abs() < 0.5);
}
