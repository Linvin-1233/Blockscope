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
