use blockscope_material::AssetSource;
use blockscope_text::{TextComponent, TextOptions, TextRenderer};
use std::path::Path;

#[test]
#[ignore = "requires MINECRAFT_CLIENT_JAR"]
fn loads_the_real_default_font() {
    let path = std::env::var("MINECRAFT_CLIENT_JAR").expect("MINECRAFT_CLIENT_JAR");
    let mut source = AssetSource::new();
    source.add_jar(Path::new(&path)).unwrap();

    let renderer = TextRenderer::open(source).unwrap();
    let snapshot = renderer.snapshot();
    assert_eq!(snapshot.diagnostics().missing_textures, 0);

    let ascii = snapshot.layout(&TextComponent::literal("ABC"), &TextOptions::default());
    assert!(ascii.width > 0.0);
    assert!(ascii.quads.len() >= 3);
    assert_eq!(ascii.diagnostics.missing_glyphs, 0);

    let accented = snapshot.layout(&TextComponent::literal("Àé"), &TextOptions::default());
    assert!(accented.width > 0.0);
    assert_eq!(accented.diagnostics.missing_glyphs, 0);

    // Some releases ship without the unihex provider, so CJK is only checked
    // when the jar supplies the glyphs.
    let cjk = snapshot.layout(&TextComponent::literal("字"), &TextOptions::default());
    if cjk.diagnostics.missing_glyphs == 0 {
        assert!(cjk.width > 0.0);
    }
}
