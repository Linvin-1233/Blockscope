use super::support::*;
use serde_json::Value;

#[test]
fn distant_regions_skip_pages_between_samples_without_allocating_their_box() {
    let mut regions = Vec::new();
    for x in [-29_999_000, 29_999_000] {
        for y in [0, 600] {
            for z in [0, 600] {
                regions.push(region_with_palette(
                    &format!("r{}", regions.len()),
                    [x, y, z],
                    [64; 3],
                    None,
                    &[palette_entry("minecraft:stone")],
                    &[0; 8192],
                ));
            }
        }
    }
    let input = write_fixture(&litematic(
        7,
        None,
        3700,
        &metadata("distant", [59_998_064, 664, 664], 8, 2_097_152, 2_097_152),
        &regions,
    ));
    let dir = tempfile::tempdir().unwrap();
    let render = |stream| {
        let path = dir.path().join("view.png");
        let result = run(&[
            "render",
            input.path().to_str().unwrap(),
            "--backend",
            "cpu",
            "--stream-mesh",
            stream,
            "--width",
            "3840",
            "--height",
            "2160",
            "--supersample",
            "2",
            "--threads",
            "2",
            "--force-limits",
            "--json",
            "--output",
            path.to_str().unwrap(),
        ]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let stats: Value = serde_json::from_slice(&result.stdout).unwrap();
        (
            stats["triangles"].as_u64().unwrap(),
            std::fs::read(path).unwrap(),
        )
    };
    let (all, reference) = render("off");
    let (filtered, png) = render("on");
    assert!(png == reference);
    assert!(
        filtered < all,
        "no pages skipped across the empty gap: {filtered}/{all}"
    );
}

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
