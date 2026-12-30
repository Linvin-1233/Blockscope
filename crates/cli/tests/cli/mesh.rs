use super::*;

#[test]
fn mesh_stats_prints_counts() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let output = run(&["mesh", path]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("quads: 6"));
    assert!(stdout.contains("pages: 1"));
    assert!(stdout.contains("unknown blocks: 0"));
}

#[test]
fn mesh_json_parses() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let output = run(&["mesh", path, "--json"]);

    assert!(output.status.success());
    let stats: MeshStatistics = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(stats.quads, 6);
    assert_eq!(stats.pages, 1);
    assert_eq!(stats.blocks_visited, 2);
    assert_eq!(stats.blocks_rendered, 1);
}

#[test]
fn greedy_hint_keeps_still_geometry_and_pixels() {
    let file = write_fixture(&stone_pair_fixture());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pair.png");
    let render = |extra: &[&str]| {
        let mut args = vec![
            "render",
            file.path().to_str().unwrap(),
            "--width",
            "97",
            "--height",
            "97",
            "--output",
            path.to_str().unwrap(),
            "--json",
        ];
        args.extend_from_slice(extra);
        let output = run(&args);
        assert!(output.status.success(), "{output:?}");
        let stats: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        (stats["triangles"].clone(), std::fs::read(&path).unwrap())
    };
    let plain = render(&[]);
    let hinted = render(&["--greedy-mesh"]);
    assert_eq!(hinted.0, plain.0);
    assert_eq!(hinted.1, plain.1);
}

#[test]
fn greedy_mesh_flag_merges_flat_faces() {
    let file = write_fixture(&stone_pair_fixture());
    let path = file.path().to_str().unwrap();

    let plain = run(&["mesh", path, "--json"]);
    assert!(plain.status.success());
    let plain: MeshStatistics = serde_json::from_slice(&plain.stdout).unwrap();
    assert_eq!(plain.quads, 10);

    let greedy = run(&["mesh", path, "--json", "--greedy-mesh"]);
    assert!(greedy.status.success());
    let greedy: MeshStatistics = serde_json::from_slice(&greedy.stdout).unwrap();
    assert_eq!(greedy.quads, 6);
    assert_eq!(greedy.vertices, 24);
}

#[test]
fn quantize_mesh_flag_is_accepted() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();

    let output = run(&["mesh", path, "--json", "--quantize-mesh"]);

    assert!(output.status.success());
    let stats: MeshStatistics = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(stats.quads, 6);
}

#[test]
fn mesh_exports_obj_and_ply() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let obj = dir.path().join("mesh.obj");
    let ply = dir.path().join("mesh.ply");

    let output = run(&[
        "mesh",
        path,
        "--obj",
        obj.to_str().unwrap(),
        "--ply",
        ply.to_str().unwrap(),
    ]);

    assert!(output.status.success());

    let obj_text = fs::read_to_string(&obj).unwrap();
    assert!(obj_text.starts_with("# litematic mesh"));
    assert!(obj_text.contains("\nf "));

    let ply_text = fs::read_to_string(&ply).unwrap();
    assert!(ply_text.starts_with("ply\n"));
    assert!(ply_text.contains("element vertex 24"));
    assert!(ply_text.contains("element face 6"));
}
