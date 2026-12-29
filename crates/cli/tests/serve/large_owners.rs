use super::support::*;
use serde_json::Value;

#[test]
fn a_large_grid_can_hide_an_enclosed_cavity_without_changing_the_image() {
    let volume = 257_usize.pow(3);
    let outer = region_with_palette(
        "stone",
        [-128; 3],
        [257; 3],
        None,
        &[palette_entry("minecraft:stone")],
        &vec![0; volume.div_ceil(32)],
    );
    let cavity = region_with_palette(
        "void",
        [-15; 3],
        [30; 3],
        None,
        &[palette_entry("minecraft:air")],
        &vec![0; 30_usize.pow(3).div_ceil(32)],
    );
    let input = write_fixture(&litematic(
        7,
        None,
        3700,
        &metadata("large", [257; 3], 2, volume as i64 + 27_000, volume as i64),
        &[outer, cavity],
    ));
    let dir = tempfile::tempdir().unwrap();
    let view = |stream| {
        let path = dir.path().join("large.png");
        let result = run(&[
            "render",
            input.path().to_str().unwrap(),
            "--backend",
            "cpu",
            "--stream-mesh",
            stream,
            "--width",
            "3712",
            "--height",
            "3712",
            "--supersample",
            "1",
            "--threads",
            "4",
            "--json",
            "--output",
            path.to_str().unwrap(),
        ]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let json: Value = serde_json::from_slice(&result.stdout).unwrap();
        (
            json["triangles"].as_u64().unwrap(),
            std::fs::read(path).unwrap(),
        )
    };
    let (all, reference) = view("off");
    let (retained, image) = view("on");
    assert!(image == reference);
    assert!(retained < all, "cavity was not filtered: {retained}/{all}");
}
