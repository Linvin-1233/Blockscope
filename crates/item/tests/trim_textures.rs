use blockscope_item::{ItemRenderContext, ItemRenderer, ItemStack};
use blockscope_material::AssetSource;
use blockscope_mesh::NO_TEXTURE;
use blockscope_nbt::{NbtCompound, NbtValue};
use std::{fs, path::Path};

const TRIM: &str = "trims/items/chestplate_trim_diamond_darker";

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let path = root.join("assets/minecraft").join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn png(root: &Path, path: &str, pixels: &[[u8; 4]]) {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, pixels.len() as u32, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(pixels.as_flattened())
        .unwrap();
    write(root, &format!("textures/{path}.png"), &bytes);
}

fn fixture(root: &Path) -> AssetSource {
    write(
        root,
        "atlases/items.json",
        br#"{"sources":[{"type":"minecraft:paletted_permutations",
            "textures":["minecraft:trims/items/chestplate_trim"],
            "palette_key":"minecraft:trims/color_palettes/trim_palette",
            "permutations":{"diamond_darker":"minecraft:trims/color_palettes/dark"}}]}"#,
    );
    write(
        root,
        "items/diamond_chestplate.json",
        br#"{"model":{"type":"minecraft:select","property":"minecraft:trim_material",
             "cases":[{"when":"minecraft:diamond",
                       "model":{"type":"minecraft:model","model":"item/trimmed"}}],
             "fallback":{"type":"minecraft:model","model":"item/plain"}}}"#,
    );
    write(
        root,
        "models/item/plain.json",
        br#"{"parent":"builtin/generated","textures":{"layer0":"item/base"}}"#,
    );
    write(
        root,
        "models/item/trimmed.json",
        format!(r#"{{"parent":"item/plain","textures":{{"layer1":"minecraft:{TRIM}"}}}}"#)
            .as_bytes(),
    );
    png(root, "item/base", &[[1, 2, 3, 255]]);
    png(
        root,
        "trims/items/chestplate_trim",
        &[
            [64, 64, 64, 255],
            [32, 32, 32, 128],
            [64, 64, 64, 0],
            [7, 6, 5, 255],
            [16, 16, 16, 255],
        ],
    );
    png(
        root,
        "trims/color_palettes/trim_palette",
        &[[64, 64, 64, 255], [32, 32, 32, 255], [16, 16, 16, 0]],
    );
    png(
        root,
        "trims/color_palettes/dark",
        &[[10, 20, 30, 255], [40, 50, 60, 127], [80, 90, 100, 255]],
    );
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

fn stack(material: Option<&str>) -> ItemStack {
    let mut components = NbtCompound::default();
    if let Some(material) = material {
        let mut trim = NbtCompound::default();
        trim.insert("material".into(), NbtValue::String(material.into()));
        components.insert("minecraft:trim".into(), NbtValue::Compound(trim));
    }
    let mut stack = NbtCompound::default();
    stack.insert(
        "id".into(),
        NbtValue::String("minecraft:diamond_chestplate".into()),
    );
    stack.insert("components".into(), NbtValue::Compound(components));
    ItemStack::from_compound(&stack).unwrap()
}

#[test]
fn selected_trim_recolors_only_mapped_pixels_and_reuses_one_sprite() {
    let dir = tempfile::tempdir().unwrap();
    let mut renderer = ItemRenderer::open(fixture(dir.path())).unwrap();
    let plain = stack(None);
    let trimmed = stack(Some("minecraft:diamond"));
    renderer.prepare(&plain, 4903);
    let before = renderer.textures().len();
    renderer.prepare(&trimmed, 4903);
    let snapshot = renderer.snapshot();
    assert!(snapshot.textures().missing_paths().is_empty());
    assert_eq!(snapshot.textures().len(), before);
    let ctx = ItemRenderContext::default();
    let plain_mesh = snapshot.resolve(&plain, 4903, &ctx);
    let trimmed_mesh = snapshot.resolve(&trimmed, 4903, &ctx);
    let overlay = trimmed_mesh.quads[plain_mesh.quads.len()].texture;
    assert!(plain_mesh.quads.iter().all(|quad| quad.texture != overlay));
    assert_eq!(
        snapshot.textures().get(overlay).unwrap().rgba,
        [
            [10, 20, 30, 255],
            [40, 50, 60, 63],
            [64, 64, 64, 0],
            [7, 6, 5, 255],
            [16, 16, 16, 255],
        ]
        .as_flattened()
    );
}

#[test]
fn explicit_overlay_wins_and_missing_palette_reports_requested_sprite() {
    let dir = tempfile::tempdir().unwrap();
    let overlay = tempfile::tempdir().unwrap();
    let mut source = fixture(dir.path());
    let palette = dir
        .path()
        .join("assets/minecraft/textures/trims/color_palettes/dark.png");
    let palette_bytes = fs::read(&palette).unwrap();
    fs::remove_file(&palette).unwrap();
    let trimmed = stack(Some("minecraft:diamond"));
    let ctx = ItemRenderContext::default();
    let mut missing = ItemRenderer::open(source.fork().unwrap()).unwrap();
    missing.prepare(&trimmed, 4903);
    let snapshot = missing.snapshot();
    assert_eq!(snapshot.textures().missing_paths(), &[TRIM]);
    assert!(
        snapshot
            .resolve(&trimmed, 4903, &ctx)
            .quads
            .iter()
            .any(|quad| quad.texture == NO_TEXTURE)
    );

    fs::write(&palette, palette_bytes).unwrap();
    png(overlay.path(), TRIM, &[[9, 8, 7, 255]]);
    source.add_overlay_dir(overlay.path()).unwrap();
    let mut renderer = ItemRenderer::open(source).unwrap();
    renderer.prepare(&trimmed, 4903);
    let snapshot = renderer.snapshot();
    assert!(snapshot.textures().missing_paths().is_empty());
    let mesh = snapshot.resolve(&trimmed, 4903, &ctx);
    assert_eq!(
        snapshot
            .textures()
            .get(mesh.quads.last().unwrap().texture)
            .unwrap()
            .rgba,
        [9, 8, 7, 255]
    );
}

#[test]
fn generated_trim_consumes_the_shared_budget_and_can_retry() {
    let dir = tempfile::tempdir().unwrap();
    let source = fixture(dir.path());
    let mut renderer = ItemRenderer::open(source.fork().unwrap()).unwrap();
    let trimmed = stack(Some("minecraft:diamond"));
    // Exactly enough for the base, mask and palettes (4 + 20 + 12 + 12).
    {
        let budget = source.texture_budget_scope(48);
        renderer.prepare(&trimmed, 4903);
        assert!(budget.check().is_err());
    }
    renderer.prepare(&trimmed, 4903);
    assert!(renderer.textures().missing_paths().is_empty());
    assert_eq!(renderer.textures().len(), 2);
}
