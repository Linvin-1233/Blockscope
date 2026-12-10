use blockscope_item::{ItemDiagnostics, ItemMeshKind, ItemModel, Transform, load_legacy_model};
use blockscope_material::{
    AssetSource, ItemDisplayContext, ItemTransform, ItemTransforms, TextureSet,
};
use blockscope_mesh::{RenderLayer, Rgba};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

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

fn write_apple_pack(root: &Path) {
    write(
        &root.join("assets/minecraft/models/item/generated.json"),
        r#"{
            "parent": "builtin/generated",
            "gui_light": "front",
            "display": {
                "ground": {
                    "translation": [0, 2, 0],
                    "scale": [0.5, 0.5, 0.5]
                }
            }
        }"#,
    );
    write(
        &root.join("assets/minecraft/models/item/apple.json"),
        r#"{
            "parent": "item/generated",
            "textures": { "layer0": "item/apple" }
        }"#,
    );
    let mut rgba = vec![0u8; 16 * 16 * 4];
    for y in 4..12 {
        for x in 4..12 {
            let index = (y * 16 + x) * 4;
            rgba[index..index + 4].copy_from_slice(&[255, 0, 0, 255]);
        }
    }
    write_png(
        &root.join("assets/minecraft/textures/item/apple.png"),
        16,
        16,
        &rgba,
    );
}

fn load(root: &Path, path: &str) -> (ItemModel, ItemDiagnostics) {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    let mut textures = TextureSet::new();
    let mut diagnostics = ItemDiagnostics::default();
    let model = load_legacy_model(
        &source,
        "minecraft:apple",
        path,
        &mut textures,
        &mut |_| Rgba::WHITE,
        &mut diagnostics,
    )
    .unwrap();
    (model, diagnostics)
}

#[test]
fn builds_generated_apple_with_alpha_sides() {
    let dir = tempfile::tempdir().unwrap();
    write_apple_pack(dir.path());
    let (model, diagnostics) = load(dir.path(), "item/apple");

    let ItemModel::Geometry(geometry) = model else {
        panic!("expected geometry");
    };
    assert_eq!(geometry.kind, ItemMeshKind::Generated);
    assert_eq!(geometry.gui_light, blockscope_material::GuiLight::Front);
    assert!(geometry.quads.len() > 2);
    assert!(geometry.quads.iter().all(|quad| quad.cullface.is_none()));
    assert!(geometry.quads.iter().all(|quad| !quad.shade));
    assert!(
        geometry
            .quads
            .iter()
            .all(|quad| quad.layer == Some(RenderLayer::Cutout))
    );
    assert!(
        geometry
            .quads
            .iter()
            .any(|quad| quad.face == blockscope_mesh::FaceDirection::South)
    );
    assert!(
        geometry
            .quads
            .iter()
            .any(|quad| quad.face == blockscope_mesh::FaceDirection::North)
    );
    assert!(diagnostics.generated_models >= 1);
}

#[test]
fn generated_display_transform_matches_ground_translation() {
    let transform = ItemTransform {
        rotation: [0.0; 3],
        translation: [0.0, 2.0, 0.0],
        scale: [0.5; 3],
    };
    let applied = Transform::from_display(Some(transform), ItemDisplayContext::Ground)
        .apply_point([8.0, 8.0, 8.5]);
    // Display translation follows rotation/scale and is not scaled itself.
    assert!((applied[1] - 0.125).abs() < 1e-6);
    assert!((applied[0] - 0.0).abs() < 1e-6);
    assert!((applied[2] - 0.015625).abs() < 1e-6);
}

#[test]
fn entity_parent_becomes_a_special_descriptor() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("assets/minecraft/models/item/chest.json"),
        r#"{
            "parent": "builtin/entity",
            "display": {
                "fixed": { "translation": [0, 0, 0] }
            }
        }"#,
    );
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut textures = TextureSet::new();
    let mut diagnostics = ItemDiagnostics::default();
    let model = load_legacy_model(
        &source,
        "minecraft:chest",
        "item/chest",
        &mut textures,
        &mut |_| Rgba::WHITE,
        &mut diagnostics,
    )
    .unwrap();

    let ItemModel::Special(special) = model else {
        panic!("expected special");
    };
    assert_eq!(special.kind, "chest");
    assert!(special.display.get(ItemDisplayContext::Fixed).is_some());
    assert_eq!(diagnostics.special_models, 1);
}

#[test]
fn overrides_keep_their_predicates_and_skip_self_references() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path()
            .join("assets/minecraft/models/item/generated.json"),
        r#"{ "parent": "builtin/generated" }"#,
    );
    write(
        &dir.path().join("assets/minecraft/models/item/bow.json"),
        r#"{
            "parent": "item/generated",
            "textures": { "layer0": "item/bow" },
            "overrides": [
                { "predicate": { "pulling": 1 }, "model": "item/bow" },
                { "predicate": { "pulling": 1, "pull": 0.65 }, "model": "item/bow_pulling_0" }
            ]
        }"#,
    );
    write(
        &dir.path()
            .join("assets/minecraft/models/item/bow_pulling_0.json"),
        r#"{
            "parent": "item/bow",
            "textures": { "layer0": "item/bow_pulling_0" }
        }"#,
    );
    let mut rgba = vec![255u8; 16 * 16 * 4];
    write_png(
        &dir.path().join("assets/minecraft/textures/item/bow.png"),
        16,
        16,
        &rgba,
    );
    rgba.fill(128);
    write_png(
        &dir.path()
            .join("assets/minecraft/textures/item/bow_pulling_0.png"),
        16,
        16,
        &rgba,
    );

    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut textures = TextureSet::new();
    let mut diagnostics = ItemDiagnostics::default();
    let model = load_legacy_model(
        &source,
        "minecraft:bow",
        "item/bow",
        &mut textures,
        &mut |_| Rgba::WHITE,
        &mut diagnostics,
    )
    .unwrap();

    let ItemModel::LegacySelect(select) = model else {
        panic!("expected overrides");
    };
    assert_eq!(select.overrides.len(), 1);
    assert_eq!(select.overrides[0].predicate.get("pull"), Some(&0.65));
    assert!(matches!(*select.overrides[0].model, ItemModel::Geometry(_)));
    assert!(diagnostics.legacy_predicates >= 1);
}

#[test]
fn display_merge_keeps_parent_contexts() {
    let mut transforms = ItemTransforms {
        ground: Some(ItemTransform::IDENTITY),
        fixed: Some(ItemTransform::IDENTITY),
        ..ItemTransforms::default()
    };

    let child = ItemTransforms {
        fixed: Some(ItemTransform {
            rotation: [0.0, 180.0, 0.0],
            translation: [1.0, 2.0, 3.0],
            scale: [0.5; 3],
        }),
        ..ItemTransforms::default()
    };
    transforms.merge_from(&child);

    assert!(transforms.get(ItemDisplayContext::Ground).is_some());
    assert_eq!(
        transforms
            .get(ItemDisplayContext::Fixed)
            .unwrap()
            .translation,
        [1.0, 2.0, 3.0]
    );
}
