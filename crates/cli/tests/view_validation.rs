use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn render_rejects_duplicate_parsed_views_before_reading_input() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("missing.litematic");
    let output_path = dir.path().join("render.png");
    for angles in ["45,45", "45,45.0000001", "0,-0"] {
        let output = Command::new(env!("CARGO_BIN_EXE_blockscope"))
            .arg("render")
            .arg(&input)
            .args(["--views", angles, "--output"])
            .arg(&output_path)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{angles}: {stderr}");
        assert!(
            stderr.contains("duplicate view angle"),
            "{angles}: {stderr}"
        );
        assert!(
            stderr.contains("INVALID_RENDER_OPTIONS"),
            "{angles}: {stderr}"
        );
        assert!(!output_path.exists());
    }
}

#[test]
fn serve_rejects_duplicate_parsed_views_without_creating_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("missing.litematic");
    let out_dir = dir.path().join("out");
    let mut child = Command::new(env!("CARGO_BIN_EXE_blockscope"))
        .args(["serve", "--threads", "1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for (index, angles) in [[45.0, 45.0], [45.0, 45.0000001], [0.0, -0.0]]
        .into_iter()
        .enumerate()
    {
        writeln!(
            stdin,
            "{}",
            json!({
                "type": "render", "id": format!("duplicate-{index}"),
                "input": { "path": input }, "outputDir": out_dir,
                "views": angles, "width": 64, "height": 64, "supersample": 1,
            })
        )
        .unwrap();
    }
    writeln!(stdin, "{}", json!({ "type": "shutdown" })).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{:?}", output);
    let lines: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let results: Vec<_> = lines
        .iter()
        .filter(|line| line["type"] == "result")
        .collect();
    assert_eq!(results.len(), 3);
    for result in results {
        assert_eq!(result["ok"], false, "{result}");
        assert_eq!(
            result["error"]["code"], "INVALID_RENDER_OPTIONS",
            "{result}"
        );
        assert!(
            result["error"]["message"]
                .as_str()
                .unwrap()
                .contains("duplicate view angle")
        );
    }
    assert_eq!(lines.last().unwrap()["type"], "bye");
    assert!(
        !out_dir.exists(),
        "invalid views must not create output directories"
    );
}
