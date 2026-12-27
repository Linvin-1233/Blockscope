use blockscope_item::{
    ItemDisplayContext, ItemMeshKind, ItemRenderContext, ItemRenderer, ItemSnapshot, ItemStack,
};
use blockscope_material::{AssetSource, ItemTransform, ItemTransforms};
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtValue};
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
        &root.join("assets/minecraft/models/item/generated.json"),
        r#"{
            "parent": "builtin/generated",
            "display": {
                "fixed": { "rotation": [0, 180, 0] },
                "ground": { "translation": [0, 2, 0], "scale": [0.5, 0.5, 0.5] }
            }
        }"#,
    );
    write(
        &root.join("assets/minecraft/models/item/apple.json"),
        r#"{ "parent": "item/generated", "textures": { "layer0": "item/apple" } }"#,
    );
    write_png(&root.join("assets/minecraft/textures/item/apple.png"));
}

fn write_texture(root: &Path, name: &str, size: u32) {
    fs::create_dir_all(root.join("assets/minecraft/textures/item").as_path()).unwrap();
    let mut encoder = png::Encoder::new(
        BufWriter::new(
            File::create(root.join(format!("assets/minecraft/textures/item/{name}.png"))).unwrap(),
        ),
        size,
        size,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&vec![255u8; (size * size * 4) as usize])
        .unwrap();
    writer.finish().unwrap();
}

fn write_generated_item(root: &Path, name: &str, texture: &str, size: u32) {
    write(
        &root.join(format!("assets/minecraft/models/item/{name}.json")),
        &format!(
            r#"{{ "parent": "item/generated", "textures": {{ "layer0": "item/{texture}" }} }}"#
        ),
    );
    write_texture(root, texture, size);
}

fn stack(id: &str) -> ItemStack {
    let mut compound = NbtCompound::default();
    compound.insert("id".to_string(), NbtValue::String(id.to_string()));
    compound.insert("Count".to_string(), NbtValue::Byte(1));
    ItemStack::from_compound(&compound).unwrap()
}

#[test]
fn resolves_prepared_apple_to_transformed_quads() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut renderer = ItemRenderer::open(source).unwrap();
    let apple = stack("minecraft:apple");
    renderer.prepare(&apple, 3463);
    let snapshot = renderer.snapshot();
    let mesh = snapshot.resolve(&apple, 3463, &ItemRenderContext::default());

    assert_eq!(mesh.kind, ItemMeshKind::Generated);
    assert!(!mesh.quads.is_empty());
    assert!(mesh.special.is_none());
    assert!(mesh.bounds[0] < mesh.bounds[3]);
    assert!(mesh.bounds[1] < mesh.bounds[4]);

    let ground = ItemRenderContext {
        display_context: ItemDisplayContext::Ground,
        ..ItemRenderContext::default()
    };
    let ground_mesh = snapshot.resolve(&apple, 3463, &ground);
    assert_ne!(ground_mesh.bounds, mesh.bounds);
}

#[test]
fn missing_and_air_items_have_distinct_fallbacks() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut renderer = ItemRenderer::open(source).unwrap();
    let unknown = stack("minecraft:not_a_real_item");
    let air = stack("minecraft:air");
    renderer.prepare(&unknown, 3463);
    renderer.prepare(&air, 3463);
    let snapshot = renderer.snapshot();

    let missing = snapshot.resolve(&unknown, 3463, &ItemRenderContext::default());
    assert_eq!(missing.kind, ItemMeshKind::Missing);
    assert_eq!(missing.quads.len(), 2);
    assert_eq!(missing.quads[0].tint, Rgba::rgb(0xFF, 0x00, 0xFF));

    let empty = snapshot.resolve(&air, 3463, &ItemRenderContext::default());
    assert_eq!(empty.kind, ItemMeshKind::Empty);
    assert!(empty.quads.is_empty());
}

#[test]
fn legacy_overrides_resolve_with_context() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    write_generated_item(dir.path(), "bow", "bow", 16);
    write_generated_item(dir.path(), "bow_pulling_0", "bow_pulling_0", 8);
    write(
        &dir.path()
            .join("assets/minecraft/models/item/bow_pulling_0.json"),
        r#"{"parent":"item/generated","textures":{"layer0":"item/bow_pulling_0"},
         "display":{"ground":{"scale":[1,1,1]}}}"#,
    );
    write(
        &dir.path().join("assets/minecraft/models/item/bow.json"),
        r#"{
            "parent": "item/generated",
            "textures": { "layer0": "item/bow" },
            "display": { "ground": { "scale": [0.5, 0.5, 0.5] } },
            "overrides": [
                { "predicate": { "pulling": 1 }, "model": "item/bow_pulling_0" }
            ]
        }"#,
    );

    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut renderer = ItemRenderer::open(source).unwrap();
    let bow = stack("minecraft:bow");
    renderer.prepare(&bow, 3463);
    let snapshot = renderer.snapshot();

    let idle = snapshot.resolve(&bow, 3463, &ItemRenderContext::default());
    assert_eq!(
        snapshot
            .textures()
            .get(idle.quads[0].texture)
            .unwrap()
            .width,
        16
    );

    let pulling_context = ItemRenderContext {
        using_item: true,
        ..ItemRenderContext::default()
    };
    let pulling = snapshot.resolve(&bow, 3463, &pulling_context);
    assert_eq!(
        snapshot
            .textures()
            .get(pulling.quads[0].texture)
            .unwrap()
            .width,
        8
    );
    assert_eq!(
        snapshot.baked_stack_step(&bow, 3463, &ItemRenderContext::default()),
        Some(Some(0.046875))
    );
    assert_eq!(
        snapshot.baked_stack_step(&bow, 3463, &pulling_context),
        Some(Some(0.09375))
    );
}

#[test]
fn snapshot_is_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ItemSnapshot>();
}

#[test]
fn concurrent_resolves_are_deterministic() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut renderer = ItemRenderer::open(source).unwrap();
    let apple = stack("minecraft:apple");
    renderer.prepare(&apple, 3463);
    let snapshot = std::sync::Arc::new(renderer.snapshot());
    let expected = snapshot.resolve(&apple, 3463, &ItemRenderContext::default());
    assert_eq!(expected.kind, ItemMeshKind::Generated);

    let mut handles = Vec::new();
    for _ in 0..4 {
        let snapshot = std::sync::Arc::clone(&snapshot);
        let apple = apple.clone();
        handles.push(std::thread::spawn(move || {
            snapshot.resolve(&apple, 3463, &ItemRenderContext::default())
        }));
    }
    for handle in handles {
        let mesh = handle.join().unwrap();
        assert_eq!(mesh.kind, expected.kind);
        assert_eq!(mesh.bounds, expected.bounds);
        assert_eq!(mesh.quads.len(), expected.quads.len());
    }
}

#[test]
fn display_types_are_publicly_reusable() {
    let transforms = ItemTransforms {
        fixed: Some(ItemTransform::IDENTITY),
        ..ItemTransforms::default()
    };
    assert!(transforms.fixed.is_some());
}
