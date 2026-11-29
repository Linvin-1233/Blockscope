use blockscope_item::{
    ItemDiagnostics, ItemMeshKind, ItemModel, ItemStack, legacy_tint, load_legacy_model,
};
use blockscope_material::{AssetSource, ItemDisplayContext, TextureSet};
use blockscope_mesh::{FaceDirection, Rgba};
use blockscope_nbt::{NbtCompound, NbtValue};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn write_png(path: &Path, color: [u8; 4]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&color.repeat(16 * 16)).unwrap();
    writer.finish().unwrap();
}

fn pack(root: &Path) {
    write(
        &root.join("assets/minecraft/models/block/block.json"),
        r#"{
            "display": {
                "fixed": { "translation": [1, 2, 3], "scale": [0.5, 0.5, 0.5] }
            }
        }"#,
    );
    write(
        &root.join("assets/minecraft/models/block/grass_block.json"),
        r##"{
            "parent": "block/block",
            "textures": {
                "top": "block/grass_block_top",
                "side": "block/dirt"
            },
            "elements": [
                {
                    "from": [0, 0, 0],
                    "to": [16, 16, 16],
                    "faces": {
                        "up": { "texture": "#top", "tintindex": 0, "cullface": "up" },
                        "south": { "texture": "#side", "cullface": "south" }
                    }
                }
            ]
        }"##,
    );
    write(
        &root.join("assets/minecraft/models/item/grass_block.json"),
        r#"{ "parent": "block/grass_block" }"#,
    );
    write_png(
        &root.join("assets/minecraft/textures/block/grass_block_top.png"),
        [145, 189, 89, 255],
    );
    write_png(
        &root.join("assets/minecraft/textures/block/dirt.png"),
        [120, 85, 60, 255],
    );
}

fn stack() -> ItemStack {
    let mut compound = NbtCompound::default();
    compound.insert(
        "id".to_string(),
        NbtValue::String("minecraft:grass_block".to_string()),
    );
    compound.insert("Count".to_string(), NbtValue::Byte(1));
    ItemStack::from_compound(&compound).unwrap()
}

#[test]
fn builds_cuboid_block_item_with_tintindex_and_display() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut textures = TextureSet::new();
    let mut diagnostics = ItemDiagnostics::default();
    let stack = stack();
    let model = load_legacy_model(
        &source,
        &stack.id,
        "item/grass_block",
        &mut textures,
        &mut |index| legacy_tint(&stack, index),
        &mut diagnostics,
    )
    .unwrap();

    let ItemModel::Geometry(geometry) = model else {
        panic!("expected cuboid geometry");
    };
    assert_eq!(geometry.kind, ItemMeshKind::Cuboid);
    assert_eq!(geometry.quads.len(), 2);
    assert!(geometry.quads.iter().all(|quad| quad.cullface.is_none()));
    assert!(geometry.quads.iter().all(|quad| !quad.shade));
    let up = geometry
        .quads
        .iter()
        .find(|quad| quad.face == FaceDirection::Up)
        .unwrap();
    assert_eq!(up.tint, Rgba::rgb(0x91, 0xBD, 0x59));
    let south = geometry
        .quads
        .iter()
        .find(|quad| quad.face == FaceDirection::South)
        .unwrap();
    assert_eq!(south.tint, Rgba::WHITE);
    assert_eq!(
        geometry
            .display
            .get(ItemDisplayContext::Fixed)
            .unwrap()
            .translation,
        [1.0, 2.0, 3.0]
    );
}
