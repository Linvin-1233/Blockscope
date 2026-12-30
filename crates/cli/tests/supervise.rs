mod support;

use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Lines, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn start() -> (Child, ChildStdin, Lines<BufReader<ChildStdout>>) {
    start_with(&["--workers", "2", "--threads", "1", "--cache", "1"])
}

fn start_with(args: &[&str]) -> (Child, ChildStdin, Lines<BufReader<ChildStdout>>) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_blockscope"))
        .arg("supervise")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn blockscope supervise");

    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    (child, stdin, BufReader::new(stdout).lines())
}

fn read_json(lines: &mut Lines<BufReader<ChildStdout>>) -> Value {
    let line = lines
        .next()
        .expect("supervisor closed stdout")
        .expect("read protocol line");
    serde_json::from_str(&line).expect("protocol line is JSON")
}

fn send(stdin: &mut ChildStdin, value: &Value) {
    writeln!(stdin, "{value}").unwrap();
    stdin.flush().unwrap();
}

fn fixture(dir: &std::path::Path) -> std::path::PathBuf {
    let region = support::region_with_palette(
        "main",
        [0, 0, 0],
        [1, 1, 1],
        None,
        &[
            support::palette_entry("minecraft:air"),
            support::palette_entry("minecraft:stone"),
        ],
        &[1],
    );
    let bytes = support::litematic(
        7,
        None,
        3700,
        &support::metadata("supervise", [1, 1, 1], 1, 1, 1),
        &[region],
    );

    let path = dir.join("model.litematic");
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn supervisor_content_defaults_and_request_overrides_reach_workers() {
    let dir = tempfile::tempdir().unwrap();
    let input = fixture(dir.path());
    let (mut child, mut stdin, mut lines) = start_with(&[
        "--workers",
        "1",
        "--threads",
        "1",
        "--cache",
        "2",
        "--no-entities",
        "--no-block-entity-details",
    ]);
    assert_eq!(read_json(&mut lines)["protocolVersion"], 6);
    for explicit in [false, true] {
        let mut request = json!({
            "type": "render", "id": "content",
            "input": {"path": input}, "width": 64, "height": 64,
            "supersample": 1, "backend": "cpu", "outputDir": dir.path().join("out"),
        });
        if explicit {
            request["includeEntities"] = true.into();
            request["includeBlockEntityDetails"] = true.into();
        }
        send(&mut stdin, &request);
        let result = read_json(&mut lines);
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(
            result["cacheHit"], false,
            "distinct content options cannot hit: {result}"
        );
        assert_eq!(
            result["renderReport"]["content"]["includeEntities"],
            explicit
        );
        assert_eq!(
            result["renderReport"]["content"]["includeBlockEntityDetails"],
            explicit
        );
    }
    send(&mut stdin, &json!({"type": "shutdown"}));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}
#[test]
fn supervisor_runs_jobs_on_multiple_workers() {
    let dir = tempfile::tempdir().unwrap();
    let input = fixture(dir.path());
    let out_dir = dir.path().join("out");

    let (mut child, mut stdin, mut lines) = start();
    let hello = read_json(&mut lines);
    assert_eq!(hello["type"], "hello");
    assert_eq!(hello["workers"], 2);
    assert!(hello["queueLimit"].as_u64().unwrap() >= 1);

    for id in ["job-a", "job-b"] {
        send(
            &mut stdin,
            &json!({
                "type": "render",
                "id": id,
                "input": { "path": input.display().to_string() },
                "views": [45],
                "width": 64,
                "height": 64,
                "supersample": 1,
                "outputDir": out_dir.display().to_string(),
            }),
        );
    }

    let mut seen = HashSet::new();
    for _ in 0..2 {
        let result = read_json(&mut lines);
        assert_eq!(result["ok"], true, "{result}");
        seen.insert(result["id"].as_str().unwrap().to_string());
    }
    assert_eq!(seen.len(), 2);

    send(&mut stdin, &json!({ "type": "shutdown" }));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}

#[test]
fn supervisor_sticks_repeated_inputs_to_the_cached_worker() {
    let dir = tempfile::tempdir().unwrap();
    let input = fixture(dir.path());
    let out_dir = dir.path().join("out");

    let (mut child, mut stdin, mut lines) = start();
    let _hello = read_json(&mut lines);

    let request = |id: &str| {
        json!({
            "type": "render",
            "id": id,
            "input": { "path": input.display().to_string() },
            "views": [45],
            "width": 64,
            "height": 64,
            "supersample": 1,
            "outputDir": out_dir.display().to_string(),
        })
    };

    send(&mut stdin, &request("sticky-1"));
    let first = read_json(&mut lines);
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["cacheHit"], false);

    send(&mut stdin, &request("sticky-2"));
    let second = read_json(&mut lines);
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(second["cacheHit"], true, "{second}");

    send(&mut stdin, &json!({ "type": "shutdown" }));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}

#[test]
fn supervisor_times_out_and_recovers() {
    let dir = tempfile::tempdir().unwrap();
    let input = fixture(dir.path());
    let out_dir = dir.path().join("out");

    let (mut child, mut stdin, mut lines) = start_with(&[
        "--workers",
        "1",
        "--threads",
        "1",
        "--cache",
        "0",
        "--timeout",
        "1",
    ]);
    let hello = read_json(&mut lines);
    assert_eq!(hello["timeoutSeconds"], 1);

    // Both attempts should stage early views before the deadline.
    std::fs::create_dir(&out_dir).unwrap();
    let unrelated = out_dir.join(".blockscope-png-other");
    std::fs::write(&unrelated, b"keep").unwrap();
    send(
        &mut stdin,
        &json!({
            "type": "render",
            "id": "slow",
            "input": { "path": input.display().to_string() },
            "views": (0..64).collect::<Vec<_>>(),
            "width": 512,
            "height": 512,
            "supersample": 1,
            "backend": "cpu",
            "threads": 1,
            "outputDir": out_dir.display().to_string(),
        }),
    );
    let timed_out = read_json(&mut lines);
    assert_eq!(timed_out["ok"], false, "{timed_out}");
    assert_eq!(timed_out["error"]["code"], "TIMEOUT");
    assert_eq!(std::fs::read(&unrelated).unwrap(), b"keep");
    assert_eq!(std::fs::read_dir(&out_dir).unwrap().count(), 1);

    // The worker must have been restarted and still serve jobs.
    send(
        &mut stdin,
        &json!({
            "type": "render",
            "id": "after-timeout",
            "input": { "path": input.display().to_string() },
            "views": [45],
            "width": 64,
            "height": 64,
            "supersample": 1,
            "outputDir": out_dir.display().to_string(),
        }),
    );
    let recovered = read_json(&mut lines);
    assert_eq!(recovered["ok"], true, "{recovered}");

    send(&mut stdin, &json!({ "type": "shutdown" }));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}

#[test]
fn supervisor_enforces_the_memory_ceiling() {
    let dir = tempfile::tempdir().unwrap();
    let input = fixture(dir.path());
    let out_dir = dir.path().join("out");

    let (mut child, mut stdin, mut lines) = start_with(&[
        "--workers",
        "1",
        "--threads",
        "1",
        "--cache",
        "0",
        "--memory",
        "1",
    ]);
    let hello = read_json(&mut lines);
    assert_eq!(hello["memoryLimitPerWorkerBytes"], 1024 * 1024);

    send(
        &mut stdin,
        &json!({
            "type": "render",
            "id": "hungry",
            "input": { "path": input.display().to_string() },
            "views": [45],
            "width": 2048,
            "height": 2048,
            "supersample": 2,
            "threads": 1,
            "outputDir": out_dir.display().to_string(),
        }),
    );
    let limited = read_json(&mut lines);
    assert_eq!(limited["ok"], false, "{limited}");
    assert_eq!(limited["error"]["code"], "MEMORY_LIMIT");

    send(&mut stdin, &json!({ "type": "shutdown" }));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}

#[test]
fn supervisor_reports_the_derived_cache_budget() {
    let (mut child, mut stdin, mut lines) =
        start_with(&["--workers", "1", "--threads", "1", "--memory", "512"]);
    let hello = read_json(&mut lines);

    assert_eq!(hello["memoryLimitPerWorkerBytes"], 512u64 * 1024 * 1024);
    assert_eq!(hello["cacheBytes"], 256u64 * 1024 * 1024);

    send(&mut stdin, &json!({ "type": "shutdown" }));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}

#[test]
fn supervisor_handles_unreadable_inputs_through_the_hash_worker() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.litematic");
    let out_dir = dir.path().join("out");

    let (mut child, mut stdin, mut lines) = start();
    let _hello = read_json(&mut lines);
    send(
        &mut stdin,
        &json!({
            "type": "render",
            "id": "missing",
            "input": { "path": missing.display().to_string() },
            "outputDir": out_dir.display().to_string(),
        }),
    );

    let result = read_json(&mut lines);
    assert_eq!(result["ok"], false, "{result}");
    assert_eq!(result["error"]["code"], "IO_ERROR");

    send(&mut stdin, &json!({ "type": "shutdown" }));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}

#[test]
fn supervisor_reports_video_capabilities_and_timeout() {
    let (mut child, mut stdin, mut lines) = start_with(&[
        "--workers",
        "1",
        "--threads",
        "1",
        "--video-timeout",
        "0",
        "--ffmpeg",
        "definitely-not-ffmpeg",
    ]);
    let hello = read_json(&mut lines);
    assert_eq!(hello["protocolVersion"], 6);
    assert_eq!(hello["videoTimeoutSeconds"], Value::Null);
    assert_eq!(hello["video"]["available"], false);
    assert_eq!(hello["video"]["formats"], json!([]));
    assert!(
        hello["video"]["reason"]
            .as_str()
            .unwrap()
            .contains("FFMPEG")
    );

    send(&mut stdin, &json!({ "type": "shutdown" }));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}

#[test]
fn supervisor_runs_a_video_job_with_the_worker_ffmpeg() {
    let Some(ffmpeg) = std::env::var("BLOCKSCOPE_FFMPEG").ok() else {
        eprintln!("skipping ffmpeg supervisor test: set BLOCKSCOPE_FFMPEG");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let input = fixture(dir.path());
    let out_dir = dir.path().join("out");

    let (mut child, mut stdin, mut lines) = start_with(&[
        "--workers",
        "1",
        "--threads",
        "1",
        "--cache",
        "1",
        "--ffmpeg",
        &ffmpeg,
    ]);
    let hello = read_json(&mut lines);
    assert_eq!(hello["video"]["available"], true, "{hello}");
    assert_eq!(hello["videoTimeoutSeconds"], 600);

    send(
        &mut stdin,
        &json!({
            "type": "render",
            "id": "supervised-video",
            "input": { "path": input.display().to_string() },
            "format": "mp4",
            "background": "#000000",
            "width": 128,
            "height": 128,
            "supersample": 1,
            "encoder": "software",
            "animation": {
                "keyframes": [
                    { "time": 0.0, "yaw": 45.0, "elevation": 30.0 },
                    { "time": 0.2, "yaw": 50.0, "elevation": 30.0 }
                ],
                "duration": 0.2,
                "fps": 10
            },
            "outputDir": out_dir.display().to_string(),
        }),
    );
    let result = read_json(&mut lines);
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["outputs"][0]["kind"], "video");
    let path = result["outputs"][0]["path"].as_str().unwrap();
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[4..8], b"ftyp");

    send(&mut stdin, &json!({ "type": "shutdown" }));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}

#[test]
fn supervisor_rejects_too_many_workers() {
    let output = Command::new(env!("CARGO_BIN_EXE_blockscope"))
        .args(["supervise", "--workers", "257"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("workers must be at most 256"), "{stderr}");
}

#[test]
fn supervisor_keeps_the_full_request_budget_for_png_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let input = fixture(dir.path());
    let hash = blockscope_scene::sha256(&std::fs::read(&input).unwrap()).to_hex();
    let (mut child, mut stdin, mut lines) = start();
    let _hello = read_json(&mut lines);
    let mut request = json!({
        "type": "render", "id": "large", "input": {"path": input, "hash": hash},
        "width": 64, "height": 64, "backend": "cpu", "outputDir": dir.path(),
        "padding": "",
    });
    // Include the newline and leave no room for supervisor metadata.
    request["padding"] = "x"
        .repeat(1024 * 1024 - 1 - request.to_string().len())
        .into();
    send(&mut stdin, &request);
    let result = read_json(&mut lines);
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["id"], "large");
    assert!(dir.path().join("large.png").is_file());
    send(&mut stdin, &json!({"type": "shutdown"}));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}

#[test]
fn supervisor_rejects_overlong_request_lines_without_exiting() {
    let (mut child, mut stdin, mut lines) = start();
    let _hello = read_json(&mut lines);

    let overlong = "x".repeat(1024 * 1024 + 1);
    writeln!(stdin, "{overlong}").unwrap();
    stdin.flush().unwrap();

    let result = read_json(&mut lines);
    assert_eq!(result["ok"], false, "{result}");
    assert_eq!(result["error"]["code"], "INVALID_REQUEST");

    send(&mut stdin, &json!({ "type": "shutdown" }));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}

#[test]
fn supervisor_reports_bad_messages_without_exiting() {
    let (mut child, mut stdin, mut lines) = start();
    let _hello = read_json(&mut lines);

    writeln!(stdin, "not json").unwrap();
    stdin.flush().unwrap();
    let invalid = read_json(&mut lines);
    assert_eq!(invalid["ok"], false);
    assert_eq!(invalid["error"]["code"], "INVALID_REQUEST");
    assert_eq!(invalid["error"]["retryable"], false);

    send(&mut stdin, &json!({ "type": "shutdown" }));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}
