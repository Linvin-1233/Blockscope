mod support;

use serde_json::Value;
use std::path::Path;
use support::*;

fn fixture(palette: &[Vec<u8>], slot: i64) -> tempfile::NamedTempFile {
    let region = region_with_palette("main", [0; 3], [1; 3], None, palette, &[slot]);
    write_fixture(&litematic(
        7,
        None,
        3700,
        &metadata("palette usage", [1; 3], 1, 1, 1),
        &[region],
    ))
}

fn render(input: &Path, pack: &Path, mode: &str) -> (Value, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("render.png");
    let result = run(&[
        "render",
        input.to_str().unwrap(),
        "--resource-pack",
        pack.to_str().unwrap(),
        "--backend",
        "cpu",
        "--stream-mesh",
        mode,
        "--width",
        "64",
        "--height",
        "64",
        "--supersample",
        "1",
        "--threads",
        "1",
        "--output",
        output.to_str().unwrap(),
        "--json",
    ]);
    assert!(
        result.status.success(),
        "{mode}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    (
        serde_json::from_slice(&result.stdout).unwrap(),
        std::fs::read(output).unwrap(),
    )
}

#[test]
fn repeated_layers_render_implicit_and_explicit_defaults_as_one_state() {
    use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};

    let pack = tempfile::tempdir().unwrap();
    write_material_pack(pack.path());
    std::fs::write(
        pack.path()
            .join("assets/minecraft/blockstates/quartz_pillar.json"),
        r#"{"variants":{"axis=y":{"model":"block/test_cube"}}}"#,
    )
    .unwrap();
    let name = "minecraft:quartz_pillar";
    let explicit = compound_payload(
        &[
            string("Name", name),
            compound("Properties", &string("axis", "y")),
        ]
        .concat(),
    );
    let stack = |palette: &[Vec<u8>], word| {
        // Reach the decoder's 128 KiB threshold for repeated layer storage.
        let words = vec![word; 16384];
        let region = region_with_palette("stack", [0; 3], [128, 32, 128], None, palette, &words);
        litematic(7, None, 3465, &[], &[region])
    };
    let mixed = stack(
        &[palette_entry(name), explicit.clone()],
        0x4444_4444_4444_4444,
    );
    let reference = stack(&[explicit], 0);
    let limits = LitematicLimits {
        compact_layers: true,
        ..Default::default()
    };
    let scene = LitematicFile::parse_for_render(&mixed, &DecodeLimits::default(), &limits)
        .unwrap()
        .into_render_scene()
        .unwrap();
    assert_eq!(scene.regions[0].states.word_pattern().1, 32);
    assert_eq!(scene.statistics.blocks.len(), 1);
    let (state, count) = scene.statistics.blocks.first_key_value().unwrap();
    assert_eq!(state.canonical(), "minecraft:quartz_pillar[axis=y]");
    assert_eq!(*count, 128 * 32 * 128);

    let actual = render(write_fixture(&mixed).path(), pack.path(), "on");
    let expected = render(write_fixture(&reference).path(), pack.path(), "on");
    assert_eq!(
        actual.0["renderReport"]["resources"]["materials"],
        expected.0["renderReport"]["resources"]["materials"]
    );
    assert!(actual.1 == expected.1, "defaulted palette changed PNG");
}

#[test]
fn unused_high_palette_slots_preserve_png_framing_and_resource_diagnostics() {
    let pack = tempfile::tempdir().unwrap();
    write_material_pack(pack.path());
    let plain = fixture(&[palette_entry("minecraft:stone")], 0);
    let mut padded = vec![palette_entry("minecraft:air")];
    padded.push(palette_entry("test:missing_used"));
    // Unused static overhangs must not force different framing or preparation.
    padded.push(palette_entry("minecraft:white_banner"));
    for id in padded.len()..64 {
        padded.push(palette_entry(&format!("test:unused_{id}")));
    }
    padded.push(palette_entry("minecraft:stone"));
    let unused = fixture(&padded, 64);
    let used_missing = fixture(&padded, 1);

    for mode in ["off", "on"] {
        let expected = render(plain.path(), pack.path(), mode);
        let actual = render(unused.path(), pack.path(), mode);
        assert_eq!(actual.1, expected.1, "{mode}: unused slots changed PNG");
        assert_eq!(actual.0, expected.0, "{mode}: unused slots changed report");

        let (positive, png) = render(used_missing.path(), pack.path(), mode);
        assert_ne!(
            png, expected.1,
            "{mode}: referenced missing state disappeared"
        );
        assert!(
            positive["renderReport"]["resources"]["materials"]["missingTextures"]
                .as_u64()
                .unwrap()
                > 0,
            "{mode}: referenced missing state was not diagnosed: {positive}"
        );
    }
}
