use super::*;

#[test]
fn invalid_file_exits_with_input_error() {
    let file = write_fixture(&[0, 1, 2]);
    let path = file.path().to_str().unwrap();
    let output = run(&["validate", path]);

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("INVALID_NBT"));
}

#[test]
fn missing_file_exits_with_input_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.litematic");
    let output = run(&["validate", path.to_str().unwrap()]);

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("IO_ERROR"));
}

#[test]
fn force_limits_prints_a_warning() {
    let fixture = write_fixture(&basic_fixture());
    let path = fixture.path().to_str().unwrap();

    let forced = run(&["mesh", path, "--json", "--force-limits"]);
    assert!(forced.status.success());
    let stderr = String::from_utf8(forced.stderr).unwrap();
    assert!(
        stderr.contains("warning: resource limits are disabled"),
        "{stderr}"
    );
    let stats: MeshStatistics = serde_json::from_slice(&forced.stdout).unwrap();
    assert!(stats.quads > 0);

    let default = run(&["mesh", path, "--json"]);
    assert!(default.status.success());
    assert!(
        default.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&default.stderr)
    );
}
