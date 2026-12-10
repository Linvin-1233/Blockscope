use blockscope_entity::{
    Attachment, AttachmentKind, EntityState, NbtPath, PartsVariant, TransformSpec,
};
use blockscope_entity_mesh::{Transform, build_attachments};
use blockscope_material::{AssetSource, MaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity};
use std::collections::BTreeMap;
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

#[test]
fn block_attachment_translation_uses_model_units_once() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let state = BlockStateKey::simple("minecraft:test_block");
    let materials = MaterialSet::open(source).unwrap();
    let snapshot = materials.snapshot([state]);

    let mut data = NbtCompound::default();
    let mut block = NbtCompound::default();
    block.insert(
        "Name".to_string(),
        NbtValue::String("minecraft:test_block".to_string()),
    );
    data.insert("Block".to_string(), NbtValue::Compound(block));
    let entity = Entity {
        id: "minecraft:test".to_string(),
        local_pos: [0.0; 3],
        rotation: [0.0, 0.0],
        motion: None,
        data,
    };
    let parts = PartsVariant {
        family: "test".to_string(),
        textures: vec!["entity/test".to_string()],
        texture_selectors: Vec::new(),
        texture_overlays: Vec::new(),
        texture_tints: Vec::new(),
        tint: None,
        scale: 1.0,
        pose: None,
        attachments: vec![Attachment {
            part: Some("body".to_string()),
            kind: AttachmentKind::Block,
            source: NbtPath::parse("Block").unwrap(),
            when: None,
            transform: TransformSpec {
                translation: [16.0, 0.0, 0.0],
                rotation: [0.0; 3],
                scale: [1.0; 3],
            },
            default_state: None,
            display_offset: None,
            centered: true,
            item_context: Default::default(),
        }],
    };
    let root = Transform::scale([1.0 / 16.0; 3]).then(Transform::translation([1.0, 0.0, 0.0]));
    let mut part_transforms = BTreeMap::new();
    part_transforms.insert("body".to_string(), root);

    let output = build_attachments(
        &entity,
        &EntityState::Default,
        &parts,
        &part_transforms,
        Some(&snapshot),
        None,
        None,
        root,
        0,
        0,
        3700,
    );

    assert_eq!(output.attachments, 1);
    assert!(output.quads.len() == 6);
    let min_x = output
        .quads
        .iter()
        .flat_map(|quad| quad.positions)
        .map(|position| position[0])
        .fold(f64::INFINITY, f64::min);
    let max_x = output
        .quads
        .iter()
        .flat_map(|quad| quad.positions)
        .map(|position| position[0])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!((min_x - 1.5).abs() < 1e-9, "min x {min_x}");
    assert!((max_x - 2.5).abs() < 1e-9, "max x {max_x}");
}
