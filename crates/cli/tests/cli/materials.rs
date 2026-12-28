use super::*;

#[test]
fn render_with_assets_writes_textured_png() {
    let pack = tempfile::tempdir().unwrap();
    write_material_pack(pack.path());

    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("textured.png");

    let output = run(&[
        "render",
        path,
        "--assets",
        pack.path().to_str().unwrap(),
        "--output",
        output_path.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
        "--supersample",
        "1",
    ]);

    assert!(output.status.success());
    assert!(
        fs::read(&output_path)
            .unwrap()
            .starts_with(&[0x89, b'P', b'N', b'G'])
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("materials: pack"));
}

#[test]
fn materials_json_reports_pack_coverage() {
    let pack = tempfile::tempdir().unwrap();
    write_material_pack(pack.path());

    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();

    let output = run(&[
        "materials",
        path,
        "--assets",
        pack.path().to_str().unwrap(),
        "--json",
    ]);

    assert!(output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["packModels"], 1);
    assert_eq!(report["textured"], 1);
    assert_eq!(report["unknown"], 0);
}

#[test]
fn materials_requires_assets() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let output = run(&["materials", path]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("ASSET_SOURCE_REQUIRED")
    );
}

#[test]
fn missing_client_jar_exits_with_asset_error() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("out.png");

    let output = run(&[
        "render",
        path,
        "--client-jar",
        "does-not-exist.jar",
        "--output",
        output_path.to_str().unwrap(),
    ]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("ASSET_READ_FAILED")
    );
}
