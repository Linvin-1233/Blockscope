use super::{json, read_json, send, start, support::*};
use blockscope_scene::PackedIndices;
use serde_json::Value;
use std::path::Path;

// Unfiltered, the interior alone exceeds the five-million-quad quota.
// Successful renders therefore exercise owner selection on every worker count.
fn checkerboard(distant: bool) -> tempfile::NamedTempFile {
    sealed(distant, false)
}

fn sealed(distant: bool, solid_probes: bool) -> tempfile::NamedTempFile {
    let cells: Vec<u32> = (0..125usize.pow(3))
        .map(|i| {
            let p = [i % 125, i / 125 % 125, i / (125 * 125)];
            let sampled = solid_probes && (63..=80).contains(&p[2]) && p[1] <= 16;
            u32::from(sampled || p.contains(&0) || p.contains(&124) || i % 2 == 1)
        })
        .collect();
    let packed = PackedIndices::from_values(2, &cells).unwrap();
    let mut regions = vec![region_with_palette(
        "shell",
        [0; 3],
        [125; 3],
        None,
        &[
            palette_entry("minecraft:air"),
            palette_entry("minecraft:stone"),
        ],
        packed.longs(),
    )];
    if distant {
        regions.push(region_with_palette(
            "far",
            [255; 3],
            [1; 3],
            None,
            &[palette_entry("minecraft:stone")],
            &[0],
        ));
    }
    let side = if distant { 256 } else { 125 };
    write_fixture(&litematic(
        7,
        None,
        3700,
        &metadata(
            "shell",
            [side; 3],
            regions.len() as i32,
            cells.len() as i64 + i64::from(distant),
            cells.iter().map(|&v| i64::from(v)).sum::<i64>() + i64::from(distant),
        ),
        &regions,
    ))
}

fn render(input: &Path, [width, height]: [&str; 2], ss: &str, workers: &str) -> (Value, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("view.png");
    let output = isolated_cli()
        .current_dir(dir.path())
        .args([
            input.to_str().unwrap(),
            "--backend",
            "cpu",
            "--stream-mesh=on",
            "--width",
            width,
            "--height",
            height,
            "--supersample",
            ss,
            "--threads",
            workers,
            "--json",
            "--output",
            "view.png",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{workers} workers: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["output"], "view.png");
    (report, std::fs::read(path).unwrap())
}

#[test]
fn cached_views_keep_the_same_geometry_when_workers_change() {
    let input = checkerboard(false);
    let dir = tempfile::tempdir().unwrap();
    let (mut child, mut stdin, mut lines) = start();
    let _hello = read_json(&mut lines);
    let mut results = Vec::new();
    for (i, workers) in [1, 4, 4].into_iter().enumerate() {
        send(
            &mut stdin,
            &json!({
                "type":"render", "id":format!("view-{i}"), "input":{"path":input.path()},
                "views":[45], "width":2048, "height":2048, "supersample":1, "threads":workers,
                "streamMesh":"on", "outputDir":dir.path()
            }),
        );
        let response = read_json(&mut lines);
        assert_eq!(response["ok"], true, "{response}");
        let png = std::fs::read(response["outputs"][0]["path"].as_str().unwrap()).unwrap();
        results.push((response["statistics"].clone(), png));
    }
    send(&mut stdin, &json!({"type":"shutdown"}));
    let _bye = read_json(&mut lines);
    assert!(child.wait().unwrap().success());
    for (stats, png) in &results[1..] {
        assert_eq!(*stats, results[0].0);
        assert!(*png == results[0].1);
    }
}

#[test]
fn extra_workers_do_not_disable_filtering_at_the_bitmap_budget() {
    let input = checkerboard(true);
    let (stats, png) = render(input.path(), ["3712"; 2], "1", "56");
    let (more, other) = render(input.path(), ["3712"; 2], "1", "57");
    assert_eq!(stats, more);
    assert!(png == other);
}

#[test]
fn a_sealed_checkerboard_fits_the_same_mesh_quota_with_one_worker() {
    let input = checkerboard(false);
    for (size, ss) in [
        (["800"; 2], "3"),
        (["2048"; 2], "2"),
        (["3840", "2160"], "2"),
    ] {
        let (stats, png) = render(input.path(), size, ss, "6");
        let (serial, other) = render(input.path(), size, ss, "1");
        assert_eq!(serial, stats);
        assert!(png == other);
    }
}

#[test]
fn quota_replay_discards_partial_tiles_when_sampled_pages_are_solid() {
    // The eight midpoint pages lie on the same y/z stripe. Their solid
    // halo conceals the expensive interior from the cost estimate.
    let input = sealed(false, true);
    let (stats, png) = render(input.path(), ["3840", "2160"], "2", "6");
    let (serial, other) = render(input.path(), ["3840", "2160"], "2", "1");
    assert_eq!(serial, stats);
    assert!(png == other);
}
