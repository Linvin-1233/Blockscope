use super::{json, read_json, send, start, support::*};
use blockscope_scene::PackedIndices;
use serde_json::Value;
use std::path::Path;

fn cavity(distant: bool) -> tempfile::NamedTempFile {
    let solid = palette_entry("minecraft:stone");
    let mut regions = vec![
        region_with_palette(
            "a-stone",
            [0; 3],
            [100; 3],
            None,
            std::slice::from_ref(&solid),
            &[0; 31_250],
        ),
        region_with_palette(
            "b-cavity",
            [49; 3],
            [2; 3],
            None,
            &[palette_entry("minecraft:air")],
            &[0],
        ),
    ];
    if distant {
        regions.push(region_with_palette(
            "far",
            [255; 3],
            [1; 3],
            None,
            &[solid],
            &[0],
        ));
    }
    let side = if distant { 256 } else { 100 };
    write_fixture(&litematic(
        7,
        None,
        3700,
        &metadata(
            "cavity",
            [side; 3],
            regions.len() as i32,
            1_000_008 + i64::from(distant),
            1_000_000 + i64::from(distant),
        ),
        &regions,
    ))
}

fn render(input: &Path, width: &str, ss: &str, workers: &str) -> (Value, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("view.png");
    let output = run(&[
        "render",
        input.to_str().unwrap(),
        "--backend",
        "cpu",
        "--stream-mesh=on",
        "--width",
        width,
        "--height",
        width,
        "--supersample",
        ss,
        "--threads",
        workers,
        "--json",
        "--output",
        path.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{workers} workers: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        serde_json::from_slice(&output.stdout).unwrap(),
        std::fs::read(path).unwrap(),
    )
}

#[test]
fn cached_views_keep_the_same_geometry_when_workers_change() {
    let input = cavity(false);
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
    let input = cavity(true);
    let (stats, png) = render(input.path(), "3712", "1", "56");
    let (more, other) = render(input.path(), "3712", "1", "57");
    assert_eq!(stats, more);
    assert!(png == other);
}

#[test]
fn a_sealed_checkerboard_fits_the_same_mesh_quota_with_one_worker() {
    let cells: Vec<u32> = (0..125usize.pow(3))
        .map(|i| {
            let p = [i % 125, i / 125 % 125, i / (125 * 125)];
            u32::from(p.contains(&0) || p.contains(&124) || i % 2 == 1)
        })
        .collect();
    let packed = PackedIndices::from_values(2, &cells).unwrap();
    let region = region_with_palette(
        "shell",
        [0; 3],
        [125; 3],
        None,
        &[
            palette_entry("minecraft:air"),
            palette_entry("minecraft:stone"),
        ],
        packed.longs(),
    );
    let input = write_fixture(&litematic(
        7,
        None,
        3700,
        &metadata(
            "shell",
            [125; 3],
            1,
            cells.len() as i64,
            cells.iter().map(|&v| i64::from(v)).sum(),
        ),
        &[region],
    ));
    for (width, ss) in [("800", "3"), ("2048", "2")] {
        let (stats, png) = render(input.path(), width, ss, "6");
        let (serial, other) = render(input.path(), width, ss, "1");
        assert_eq!(serial, stats);
        assert!(png == other);
    }
}
