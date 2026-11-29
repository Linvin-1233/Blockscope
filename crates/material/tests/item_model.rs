use blockscope_material::{
    AssetSource, BuiltinModel, GuiLight, ItemDisplayContext, ModelChain, build_item_quads,
    resolve_model,
};
use blockscope_mesh::Rgba;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;
use std::sync::Arc;

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(rgba).unwrap();
    writer.finish().unwrap();
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn resolve(root: &Path, path: &str) -> Arc<ModelChain> {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    let mut cache = HashMap::new();
    let mut stack = Vec::new();
    resolve_model(&source, path, &mut cache, &mut stack).unwrap()
}

#[test]
fn inherits_display_gui_light_and_builtin_parent() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path()
            .join("assets/minecraft/models/item/generated.json"),
        r#"{
            "parent": "builtin/generated",
            "gui_light": "front",
            "display": {
                "ground": {
                    "rotation": [0, 0, 0],
                    "translation": [0, 2, 0],
                    "scale": [0.5, 0.5, 0.5]
                }
            }
        }"#,
    );
    write(
        &dir.path().join("assets/minecraft/models/item/apple.json"),
        r#"{
            "parent": "item/generated",
            "textures": { "layer0": "item/apple" },
            "display": {
                "ground": { "translation": [1, 3, 4] }
            }
        }"#,
    );

    let chain = resolve(dir.path(), "item/apple");
    assert_eq!(chain.builtin, BuiltinModel::Generated);
    assert!(chain.is_generated());
    assert_eq!(chain.gui_light, GuiLight::Front);
    let ground = chain
        .display
        .get(ItemDisplayContext::Ground)
        .expect("ground transform");
    assert_eq!(ground.translation, [1.0, 3.0, 4.0]);
    assert_eq!(ground.scale, [1.0; 3]);
}

#[test]
fn builds_item_quads_without_block_culling_or_shading() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        &dir.path().join("assets/minecraft/textures/item/test.png"),
        1,
        1,
        &[255, 255, 255, 255],
    );
    write(
        &dir.path().join("assets/minecraft/models/item/test.json"),
        r##"{
            "textures": { "all": "item/test" },
            "elements": [
                {
                    "from": [0, 0, 0],
                    "to": [16, 16, 16],
                    "faces": {
                        "north": {
                            "texture": "#all",
                            "cullface": "north",
                            "tintindex": 0
                        }
                    }
                }
            ]
        }"##,
    );

    let chain = resolve(dir.path(), "item/test");
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut textures = blockscope_material::TextureSet::new();
    let tint = Rgba::rgb(0x11, 0x22, 0x33);
    let quads = build_item_quads(&chain, &source, &mut textures, |index| {
        assert_eq!(index, Some(0));
        tint
    })
    .unwrap();

    assert_eq!(quads.len(), 1);
    assert_eq!(quads[0].cullface, None);
    assert!(!quads[0].shade);
    assert_eq!(quads[0].tint, tint);
    assert_ne!(quads[0].texture, blockscope_mesh::NO_TEXTURE);
}
