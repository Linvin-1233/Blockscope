use blockscope_material::{AssetSource, TextureFilter};
use blockscope_mesh::{RenderLayer, Rgba};
use blockscope_text::{TextAlignment, TextComponent, TextOptions, TextRenderer, TextSnapshot};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

#[test]
fn texture_budget_preflights_generated_glyphs_and_recovers_next_request() {
    let dir = tempfile::tempdir().unwrap();
    let font_dir = dir.path().join("assets/minecraft/font");
    fs::create_dir_all(&font_dir).unwrap();
    fs::write(font_dir.join("default.json"), r#"{"providers":[]}"#).unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    {
        let scope = source.texture_budget_scope(7);
        assert!(TextRenderer::open(source.fork().unwrap()).is_err());
        assert_eq!(
            scope.check().unwrap_err().code,
            blockscope_material::MaterialErrorCode::AssetLimit
        );
    }
    let scope = source.texture_budget_scope(8);
    let renderer = TextRenderer::open(source.fork().unwrap()).unwrap();
    assert_eq!(renderer.textures().bytes(), 8);
    scope.check().unwrap();
}

#[test]
fn texture_budget_includes_bitmap_fonts_and_generated_glyphs() {
    let dir = tempfile::tempdir().unwrap();
    write_font_pack(dir.path());
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let scope = source.texture_budget_scope(8 + 16 * 16 * 4 - 1);
    let renderer = TextRenderer::open(source.fork().unwrap()).unwrap();
    // Existing Option-based font loading can fall back; the request guard must
    // reject that result instead of returning partial preparation success.
    assert_eq!(renderer.textures().bytes(), 8);
    assert_eq!(
        scope.check().unwrap_err().code,
        blockscope_material::MaterialErrorCode::AssetLimit
    );
}

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(rgba).unwrap();
    writer.finish().unwrap();
}

fn write_glyph_grid(path: &Path) {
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
    write_png(path, 16, 16, &rgba);
}

fn write_alt_glyph(path: &Path) {
    let mut rgba = vec![0u8; 8 * 8 * 4];
    for y in 0..8 {
        for x in 0..4 {
            let index = (y * 8 + x) * 4;
            rgba[index..index + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    write_png(path, 8, 8, &rgba);
}

fn write_font_pack(root: &Path) {
    let font_dir = root.join("assets/minecraft/font");
    let texture_dir = root.join("assets/minecraft/textures/font");
    fs::create_dir_all(&font_dir).unwrap();
    fs::create_dir_all(&texture_dir).unwrap();
    write_glyph_grid(&texture_dir.join("ascii.png"));
    write_alt_glyph(&texture_dir.join("alt.png"));

    fs::write(
        font_dir.join("default.json"),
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
    )
    .unwrap();

    fs::write(
        font_dir.join("alt.json"),
        r#"{
            "providers": [
                {
                    "type": "bitmap",
                    "file": "minecraft:font/alt.png",
                    "ascent": 7,
                    "height": 8,
                    "chars": ["C"]
                }
            ]
        }"#,
    )
    .unwrap();
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

fn renderer() -> (tempfile::TempDir, TextRenderer) {
    let dir = tempfile::tempdir().unwrap();
    write_font_pack(dir.path());
    let renderer = TextRenderer::open(source(dir.path())).unwrap();
    (dir, renderer)
}

fn layout_text(
    renderer: &TextRenderer,
    component: TextComponent,
    options: TextOptions,
) -> blockscope_text::TextLayout {
    renderer.snapshot().layout(&component, &options)
}

#[test]
fn lays_out_ascii_and_quads() {
    let (_dir, renderer) = renderer();
    let snapshot = renderer.snapshot();
    let layout = snapshot.layout(&TextComponent::literal("AB"), &TextOptions::default());

    assert_eq!(layout.width, 10.0);
    assert_eq!(layout.height, 9.0);
    assert_eq!(layout.lines.len(), 1);
    assert_eq!(layout.quads.len(), 2);
    let texture = snapshot.textures().get(layout.quads[0].texture).unwrap();
    assert_eq!((texture.width, texture.height), (16, 16));
}

#[test]
fn first_line_layout_limits_wrapping_before_emitting_glyphs() {
    let (_dir, renderer) = renderer();
    let snapshot = renderer.snapshot();
    let options = TextOptions {
        line_width: 5.0,
        ..Default::default()
    };
    let clipped = snapshot.layout_first_line(&TextComponent::literal("AABB"), &options);
    let one = snapshot.layout(&TextComponent::literal("A"), &options);
    assert_eq!(clipped.quads, one.quads);
    assert_eq!(clipped.lines.len(), 1);
    assert_eq!(clipped.height, 9.0);
}

#[test]
fn wraps_at_spaces() {
    let (_dir, renderer) = renderer();
    let options = TextOptions {
        line_width: 10.0,
        ..TextOptions::default()
    };
    let layout = layout_text(&renderer, TextComponent::literal("A B"), options);

    assert_eq!(layout.lines.len(), 2);
    assert_eq!(layout.lines[0].width, 5.0);
    assert_eq!(layout.lines[1].width, 5.0);
}

#[test]
fn aligns_lines() {
    let (_dir, renderer) = renderer();
    let mut options = TextOptions {
        line_width: 20.0,
        alignment: TextAlignment::Center,
        ..TextOptions::default()
    };
    // Vanilla aligns against the widest line, not the wrap width, so a single
    // line is flush left at every alignment.
    let layout = layout_text(&renderer, TextComponent::literal("A"), options.clone());
    assert_eq!(layout.lines[0].x, 0.0);

    options.alignment = TextAlignment::Right;
    let layout = layout_text(&renderer, TextComponent::literal("A"), options);
    assert_eq!(layout.lines[0].x, 0.0);
}

#[test]
fn aligns_shorter_lines_against_the_widest_line() {
    let (_dir, renderer) = renderer();
    let mut options = TextOptions {
        line_width: 200.0,
        alignment: TextAlignment::Right,
        ..TextOptions::default()
    };
    // "AB" is 10 px wide and "A" is 5 px wide; the block is 10 px wide.
    let layout = layout_text(&renderer, TextComponent::literal("AB\nA"), options.clone());
    assert_eq!(layout.width, 10.0);
    assert_eq!(layout.lines[0].x, 0.0);
    assert_eq!(layout.lines[1].x, 5.0);

    options.alignment = TextAlignment::Center;
    let layout = layout_text(&renderer, TextComponent::literal("AB\nA"), options);
    assert_eq!(layout.lines[0].x, 0.0);
    assert_eq!(layout.lines[1].x, 2.5);
}

#[test]
fn applies_styles_and_decorations() {
    let (_dir, renderer) = renderer();
    let component = TextComponent::from_json(
        r##"{"text":"A","color":"#FF0000","bold":true,"underlined":true,"strikethrough":true}"##,
    );
    let options = TextOptions {
        shadow: true,
        ..TextOptions::default()
    };
    let layout = layout_text(&renderer, component, options);

    assert_eq!(layout.quads.len(), 5);
    assert_eq!(layout.quads[0].tint, Rgba::rgb(0xFF, 0, 0));
    assert!(
        layout
            .quads
            .iter()
            .all(|quad| quad.layer == RenderLayer::Cutout)
    );
}

#[test]
fn italic_shears_top_vertices() {
    let (_dir, renderer) = renderer();
    let component = TextComponent::from_json(r#"{"text":"A","italic":true}"#);
    let layout = layout_text(&renderer, component, TextOptions::default());

    let quad = &layout.quads[0];
    assert!(quad.vertices[0][0] > quad.vertices[3][0]);
    assert!(quad.vertices[1][0] > quad.vertices[2][0]);
}

#[test]
fn applies_legacy_colors() {
    let (_dir, renderer) = renderer();
    let layout = layout_text(
        &renderer,
        TextComponent::literal("§cA§rB"),
        TextOptions::default(),
    );

    assert_eq!(layout.width, 10.0);
    assert_eq!(layout.quads[0].tint, Rgba::rgb(0xFF, 0x55, 0x55));
    assert_eq!(layout.quads[1].tint, Rgba::WHITE);
}

#[test]
fn translates_with_arguments() {
    let (_dir, renderer) = renderer();
    let component =
        TextComponent::from_json(r#"{"translate":"key","fallback":"A%s","with":[{"text":"A"}]}"#);
    let layout = layout_text(&renderer, component, TextOptions::default());

    assert_eq!(layout.width, 10.0);
}

#[test]
fn obfuscated_is_deterministic() {
    let (_dir, renderer) = renderer();
    let component = TextComponent::from_json(r#"{"text":"AB","obfuscated":true}"#);
    let layout = layout_text(&renderer, component, TextOptions::default());

    assert_eq!(layout.quads.len(), 2);
    assert_eq!(layout.diagnostics.obfuscated_replacements, 2);
}

#[test]
fn missing_glyph_falls_back() {
    let (_dir, renderer) = renderer();
    let layout = layout_text(
        &renderer,
        TextComponent::literal("Z"),
        TextOptions::default(),
    );

    assert_eq!(layout.quads.len(), 1);
    assert_eq!(layout.diagnostics.missing_glyphs, 1);
}

#[test]
fn partial_opacity_uses_the_translucent_layer() {
    let (_dir, renderer) = renderer();
    let options = TextOptions {
        opacity: 0.5,
        ..TextOptions::default()
    };
    let layout = layout_text(&renderer, TextComponent::literal("A"), options);

    assert_eq!(layout.quads[0].tint.a, 128);
    assert_eq!(layout.quads[0].layer, RenderLayer::Translucent);
}

#[test]
fn background_covers_text_bounds() {
    let (_dir, renderer) = renderer();
    let options = TextOptions {
        background: Some(Rgba::rgb(0, 0, 255)),
        ..TextOptions::default()
    };
    let layout = layout_text(&renderer, TextComponent::literal("AB"), options);

    assert_eq!(layout.quads.len(), 3);
    assert_eq!(layout.quads[0].layer, RenderLayer::Translucent);
    assert_eq!(layout.quads[0].tint, Rgba::rgb(0, 0, 255));
    assert_eq!(layout.quads[0].vertices[0], [-1.0, -1.0]);
    assert_eq!(layout.quads[0].vertices[2], [11.0, 9.0]);

    let centered = TextOptions {
        line_width: 20.0,
        alignment: TextAlignment::Center,
        background: Some(Rgba::rgb(0, 0, 255)),
        ..TextOptions::default()
    };
    let layout = layout_text(&renderer, TextComponent::literal("A"), centered);
    // A single line is the widest line, so centering leaves it at zero and the
    // background hugs the glyph bounds.
    assert_eq!(layout.quads[0].vertices[0], [-1.0, -1.0]);
    assert_eq!(layout.quads[0].vertices[2], [6.0, 9.0]);
}

#[test]
fn snapshot_is_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<TextSnapshot>();

    let (_dir, renderer) = renderer();
    let snapshot = renderer.snapshot();
    let component = TextComponent::literal("A");
    let layout = snapshot.layout(&component, &TextOptions::default());
    assert!(!layout.quads.is_empty());
    assert_eq!(
        snapshot
            .textures()
            .sample(0, [0.5, 0.5], TextureFilter::Nearest)
            .unwrap()[3],
        1.0
    );
    assert!(snapshot.textures().has_transparency(1));
}

#[test]
fn loads_named_fonts() {
    let (_dir, mut renderer) = renderer();
    renderer.load_font("alt").unwrap();
    let snapshot = renderer.snapshot();
    let options = TextOptions {
        font: "alt".to_string(),
        ..TextOptions::default()
    };
    let layout = snapshot.layout(&TextComponent::literal("C"), &options);

    assert_eq!(layout.width, 5.0);
    assert_eq!(layout.quads.len(), 1);
    let texture = snapshot.textures().get(layout.quads[0].texture).unwrap();
    assert_eq!((texture.width, texture.height), (8, 8));
}

#[test]
fn parses_nbt_text_components() {
    let value = blockscope_nbt::NbtValue::String(r#"{"text":"A","color":"red"}"#.to_string());
    let component = TextComponent::from_nbt(&value);
    assert!(matches!(
        component.content,
        blockscope_text::TextContent::Literal(_)
    ));
}

#[test]
fn inherits_and_overrides_styles() {
    let (_dir, renderer) = renderer();
    let component = TextComponent::from_json(
        r#"{"text":"A","color":"red","bold":true,"extra":[{"text":"B","bold":false}]}"#,
    );
    let layout = layout_text(&renderer, component, TextOptions::default());

    assert_eq!(layout.quads.len(), 3);
    assert!(
        layout
            .quads
            .iter()
            .all(|quad| quad.tint == Rgba::rgb(0xFF, 0x55, 0x55))
    );
}

#[test]
fn unsupported_components_render_empty_with_a_diagnostic() {
    let (_dir, renderer) = renderer();
    let component = TextComponent::from_json(r#"{"score":{"name":"x","objective":"y"}}"#);
    let layout = layout_text(&renderer, component, TextOptions::default());

    assert_eq!(layout.width, 0.0);
    assert!(layout.quads.is_empty());
    assert_eq!(layout.diagnostics.unsupported_components, 1);
}

#[test]
fn legacy_styles_add_bold_quads() {
    let (_dir, renderer) = renderer();
    let layout = layout_text(
        &renderer,
        TextComponent::literal("§lA§rB"),
        TextOptions::default(),
    );

    assert_eq!(layout.quads.len(), 3);
}

#[test]
fn reference_cycles_use_the_placeholder_glyph() {
    let dir = tempfile::tempdir().unwrap();
    let font_dir = dir.path().join("assets/minecraft/font");
    fs::create_dir_all(&font_dir).unwrap();
    fs::write(
        font_dir.join("default.json"),
        r#"{"providers":[{"type":"reference","id":"minecraft:default"}]}"#,
    )
    .unwrap();

    let renderer = TextRenderer::open(source(dir.path())).unwrap();
    assert_eq!(renderer.diagnostics().font_errors, 1);
    let snapshot = renderer.snapshot();
    let layout = snapshot.layout(&TextComponent::literal("A"), &TextOptions::default());

    assert_eq!(layout.quads.len(), 1);
    assert_eq!(layout.quads[0].layer, RenderLayer::Translucent);
    assert!(
        snapshot
            .textures()
            .has_transparency(layout.quads[0].texture)
    );
}

#[test]
fn reference_providers_are_loaded_once() {
    let dir = tempfile::tempdir().unwrap();
    let font_dir = dir.path().join("assets/minecraft/font");
    let texture_dir = dir.path().join("assets/minecraft/textures/font");
    fs::create_dir_all(&font_dir).unwrap();
    fs::create_dir_all(&texture_dir).unwrap();
    write_glyph_grid(&texture_dir.join("ascii.png"));
    fs::write(
        font_dir.join("default.json"),
        r#"{
            "providers": [
                { "type": "reference", "id": "minecraft:ref" },
                { "type": "reference", "id": "minecraft:ref" }
            ]
        }"#,
    )
    .unwrap();
    fs::write(
        font_dir.join("ref.json"),
        r#"{
            "providers": [
                {
                    "type": "bitmap",
                    "file": "minecraft:font/ascii.png",
                    "chars": ["AB", "\u0000\u0000"]
                }
            ]
        }"#,
    )
    .unwrap();

    let renderer = TextRenderer::open(source(dir.path())).unwrap();
    let snapshot = renderer.snapshot();
    let layout = snapshot.layout(&TextComponent::literal("AB"), &TextOptions::default());

    assert_eq!(layout.width, 10.0);
    assert_eq!(layout.diagnostics.missing_glyphs, 0);
    assert_eq!(snapshot.diagnostics().missing_textures, 0);
}

#[test]
fn space_advances_clamp_negative_values() {
    let dir = tempfile::tempdir().unwrap();
    let font_dir = dir.path().join("assets/minecraft/font");
    let texture_dir = dir.path().join("assets/minecraft/textures/font");
    fs::create_dir_all(&font_dir).unwrap();
    fs::create_dir_all(&texture_dir).unwrap();
    write_glyph_grid(&texture_dir.join("ascii.png"));
    fs::write(
        font_dir.join("default.json"),
        r#"{
            "providers": [
                { "type": "space", "advances": { " ": -4, "\u200c": 0 } },
                {
                    "type": "bitmap",
                    "file": "minecraft:font/ascii.png",
                    "chars": ["AB", "\u0000\u0000"]
                }
            ]
        }"#,
    )
    .unwrap();

    let renderer = TextRenderer::open(source(dir.path())).unwrap();
    let layout = layout_text(
        &renderer,
        TextComponent::literal("A B"),
        TextOptions::default(),
    );
    assert_eq!(layout.width, 10.0);
}

#[test]
fn bitmap_hd_advance_rounds_like_vanilla() {
    let dir = tempfile::tempdir().unwrap();
    let font_dir = dir.path().join("assets/minecraft/font");
    let texture_dir = dir.path().join("assets/minecraft/textures/font");
    fs::create_dir_all(&font_dir).unwrap();
    fs::create_dir_all(&texture_dir).unwrap();

    let mut rgba = vec![0u8; 32 * 32 * 4];
    for y in 0..16 {
        for x in 0..15 {
            let index = (y * 32 + x) * 4;
            rgba[index..index + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    write_png(&texture_dir.join("hd.png"), 32, 32, &rgba);
    fs::write(
        font_dir.join("default.json"),
        r#"{
            "providers": [
                {
                    "type": "bitmap",
                    "file": "minecraft:font/hd.png",
                    "height": 8,
                    "chars": ["A ", "\u0000\u0000"]
                }
            ]
        }"#,
    )
    .unwrap();

    let renderer = TextRenderer::open(source(dir.path())).unwrap();
    let layout = layout_text(
        &renderer,
        TextComponent::literal("A"),
        TextOptions::default(),
    );
    assert_eq!(layout.width, 9.0);
}

#[test]
fn bitmap_missing_texture_is_a_diagnostic() {
    let dir = tempfile::tempdir().unwrap();
    let font_dir = dir.path().join("assets/minecraft/font");
    fs::create_dir_all(&font_dir).unwrap();
    fs::write(
        font_dir.join("default.json"),
        r#"{
            "providers": [
                {
                    "type": "bitmap",
                    "file": "minecraft:font/missing.png",
                    "chars": ["A"]
                }
            ]
        }"#,
    )
    .unwrap();

    let renderer = TextRenderer::open(source(dir.path())).unwrap();
    let snapshot = renderer.snapshot();
    let layout = snapshot.layout(&TextComponent::literal("A"), &TextOptions::default());

    assert_eq!(snapshot.diagnostics().missing_textures, 1);
    assert_eq!(layout.quads.len(), 1);
    assert_eq!(layout.quads[0].layer, RenderLayer::Translucent);
}

#[test]
fn missing_unihex_file_is_a_diagnostic() {
    let dir = tempfile::tempdir().unwrap();
    let font_dir = dir.path().join("assets/minecraft/font");
    fs::create_dir_all(&font_dir).unwrap();
    fs::write(
        font_dir.join("default.json"),
        r#"{
            "providers": [
                { "type": "unihex", "hex_file": "minecraft:font/missing.zip" }
            ]
        }"#,
    )
    .unwrap();

    let renderer = TextRenderer::open(source(dir.path())).unwrap();
    let snapshot = renderer.snapshot();
    let layout = snapshot.layout(&TextComponent::literal("A"), &TextOptions::default());

    assert_eq!(snapshot.diagnostics().missing_textures, 1);
    assert_eq!(layout.quads.len(), 1);
}

#[test]
fn concurrent_layouts_are_deterministic() {
    let (_dir, renderer) = renderer();
    let snapshot = std::sync::Arc::new(renderer.snapshot());
    let component = TextComponent::literal("AB");
    let options = TextOptions::default();
    let expected = snapshot.layout(&component, &options);

    let mut handles = Vec::new();
    for _ in 0..4 {
        let snapshot = std::sync::Arc::clone(&snapshot);
        let component = component.clone();
        let options = options.clone();
        handles.push(std::thread::spawn(move || {
            snapshot.layout(&component, &options)
        }));
    }
    for handle in handles {
        assert_eq!(handle.join().unwrap(), expected);
    }
}

#[test]
fn renders_unihex_glyphs() {
    let dir = tempfile::tempdir().unwrap();
    let font_dir = dir.path().join("assets/minecraft/font");
    fs::create_dir_all(&font_dir).unwrap();
    fs::write(
        font_dir.join("default.json"),
        r#"{
            "providers": [
                { "type": "reference", "id": "minecraft:uni" }
            ]
        }"#,
    )
    .unwrap();
    fs::write(
        font_dir.join("uni.json"),
        r#"{
            "providers": [
                { "type": "unihex", "hex_file": "minecraft:font/unifont.zip" }
            ]
        }"#,
    )
    .unwrap();

    let file = File::create(font_dir.join("unifont.zip")).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    zip.start_file("glyphs.hex", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(format!("0041:{}\n", "FF".repeat(16)).as_bytes())
        .unwrap();
    zip.finish().unwrap();

    let renderer = TextRenderer::open(source(dir.path())).unwrap();
    let layout = layout_text(
        &renderer,
        TextComponent::literal("A"),
        TextOptions::default(),
    );

    assert_eq!(layout.width, 5.0);
    assert_eq!(layout.quads.len(), 16);
    assert!(layout.quads.iter().all(|quad| quad.texture == 0));
}

#[test]
fn unihex_size_overrides_clip_and_shift_glyphs() {
    let dir = tempfile::tempdir().unwrap();
    let font_dir = dir.path().join("assets/minecraft/font");
    fs::create_dir_all(&font_dir).unwrap();
    fs::write(
        font_dir.join("default.json"),
        r#"{
            "providers": [
                {
                    "type": "unihex",
                    "hex_file": "minecraft:font/unifont.zip",
                    "size_overrides": [
                        { "from": "A", "to": "A", "left": 2, "right": 5 }
                    ]
                }
            ]
        }"#,
    )
    .unwrap();

    let file = File::create(font_dir.join("unifont.zip")).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    zip.start_file("glyphs.hex", zip::write::SimpleFileOptions::default())
        .unwrap();
    let data = format!("3C00{}", "0000".repeat(15));
    zip.write_all(format!("0041:{data}\n").as_bytes()).unwrap();
    zip.finish().unwrap();

    let renderer = TextRenderer::open(source(dir.path())).unwrap();
    let layout = layout_text(
        &renderer,
        TextComponent::literal("A"),
        TextOptions::default(),
    );

    assert_eq!(layout.width, 3.0);
    assert_eq!(layout.quads.len(), 1);
    assert_eq!(layout.quads[0].vertices[0], [0.0, 0.0]);
    assert_eq!(layout.quads[0].vertices[1], [2.0, 0.0]);
}
