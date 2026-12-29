use super::{fixture, read_json, send, start};
use serde_json::json;
use std::fs;

#[test]
fn a_failed_later_view_leaves_existing_pngs_and_drops_staging_files() {
    let dir = tempfile::tempdir().unwrap();
    let input = fixture(dir.path());
    let output_dir = dir.path().join("out");
    fs::create_dir(&output_dir).unwrap();
    let first = output_dir.join("pair-45.png");
    let second = output_dir.join("pair-225.png");
    fs::write(&first, "existing image").unwrap();
    fs::create_dir(&second).unwrap();
    let (mut child, mut stdin, mut lines) = start();
    assert_eq!(read_json(&mut lines)["protocolVersion"], 6);
    let request = json!({
        "type": "render", "id": "pair", "input": { "path": input },
        "views": [45, 225], "width": 64, "height": 64, "supersample": 1,
        "backend": "cpu", "outputDir": output_dir
    });
    send(&mut stdin, &request);
    let failure = read_json(&mut lines);
    assert_eq!(failure["error"]["code"], "IO_ERROR", "{failure}");
    assert_eq!(fs::read(&first).unwrap(), b"existing image");
    assert_eq!(fs::read_dir(&output_dir).unwrap().count(), 2);

    fs::remove_dir(&second).unwrap();
    send(&mut stdin, &request);
    let retry = read_json(&mut lines);
    assert_eq!(retry["ok"], true, "{retry}");
    for path in [first, second] {
        assert!(fs::read(path).unwrap().starts_with(b"\x89PNG"));
    }
    send(&mut stdin, &json!({ "type": "shutdown" }));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}
