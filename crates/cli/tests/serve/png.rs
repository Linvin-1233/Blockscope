use super::{fixture, read_json, send, start};
use serde_json::json;
use std::fs;

#[test]
fn serve_large_png_matches_render() {
    let dir = tempfile::tempdir().unwrap();
    let input = fixture(dir.path());
    let expected = dir.path().join("render.png");
    let output = super::support::run(&[
        "render",
        input.to_str().unwrap(),
        "--width",
        "1024",
        "--height",
        "1024",
        "--supersample",
        "1",
        "--backend",
        "cpu",
        "--threads",
        "2",
        "--output",
        expected.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let (mut child, mut stdin, mut lines) = start();
    assert_eq!(read_json(&mut lines)["type"], "hello");
    send(
        &mut stdin,
        &json!({
            "type": "render", "id": "served", "input": {"path": input},
            "width": 1024, "height": 1024, "supersample": 1,
            "backend": "cpu", "threads": 2, "outputDir": dir.path()
        }),
    );
    let result = read_json(&mut lines);
    send(&mut stdin, &json!({"type": "shutdown"}));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
    assert_eq!(result["ok"], true, "{result}");
    let actual = fs::read(dir.path().join("served.png")).unwrap();
    let expected = fs::read(expected).unwrap();
    assert!(
        actual == expected,
        "serve and render PNGs differ ({} vs {} bytes)",
        actual.len(),
        expected.len()
    );
}

#[cfg(unix)]
#[test]
fn png_staging_fits_a_small_file_limit() {
    use std::io::BufReader;
    use std::process::{Command, Stdio};

    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new("sh")
        .args(["-c", "ulimit -n 48 && exec \"$0\" serve --threads 1"])
        .arg(env!("CARGO_BIN_EXE_blockscope"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = std::io::BufRead::lines(BufReader::new(child.stdout.take().unwrap()));
    assert_eq!(read_json(&mut lines)["type"], "hello");
    send(
        &mut stdin,
        &json!({
            "type": "render", "id": "many", "input": {"path": fixture(dir.path())},
            "views": (0..64).collect::<Vec<_>>(), "width": 64, "height": 64,
            "supersample": 1, "backend": "cpu", "streamMesh": "off",
            "outputDir": dir.path().join("out")
        }),
    );
    let result = read_json(&mut lines);
    drop(stdin);
    assert!(child.wait().unwrap().success());
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(fs::read_dir(dir.path().join("out")).unwrap().count(), 64);
}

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
