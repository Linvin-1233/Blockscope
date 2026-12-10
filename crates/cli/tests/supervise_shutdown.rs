mod support;

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const SESSION_TIMEOUT: Duration = Duration::from_secs(30);

struct Supervisor {
    child: Child,
    stdin: Option<ChildStdin>,
    messages: Receiver<Result<Value, String>>,
    deadline: Instant,
}

impl Supervisor {
    fn start(workers: u32) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_blockscope"))
            .args([
                "supervise",
                "--workers",
                &workers.to_string(),
                "--threads",
                "1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn supervisor");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (tx, messages) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let message = line.map_err(|error| error.to_string()).and_then(|line| {
                    serde_json::from_str(&line).map_err(|error| error.to_string())
                });
                if tx.send(message).is_err() {
                    break;
                }
            }
        });
        let supervisor = Self {
            child,
            stdin,
            messages,
            deadline: Instant::now() + SESSION_TIMEOUT,
        };
        assert_eq!(supervisor.read()["type"], "hello");
        supervisor
    }

    fn read(&self) -> Value {
        self.messages
            .recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
            .expect("supervisor did not finish its protocol before the deadline")
            .expect("supervisor emitted invalid output")
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().expect("supervisor stdin is open");
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    fn finish(mut self, eof: bool) -> Vec<Value> {
        if !eof {
            self.send(&json!({ "type": "shutdown" }));
        }
        self.stdin.take();
        let mut messages = Vec::new();
        loop {
            match self
                .messages
                .recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
            {
                Ok(message) => messages.push(message.expect("valid supervisor protocol")),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => panic!("supervisor shutdown timed out"),
            }
        }
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success(), "supervisor exited with {status}");
                break;
            }
            assert!(Instant::now() < self.deadline, "supervisor did not exit");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(messages.last().unwrap()["type"], "bye", "{messages:?}");
        messages
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn write_fixture(dir: &Path, payload_bytes: usize) -> (std::path::PathBuf, String) {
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
    let mut metadata = support::metadata("shutdown", [1, 1, 1], 1, 1, 1);
    if payload_bytes != 0 {
        // Keep this a valid raw NBT file while making hashing outlive an idle worker's exit.
        let mut payload = (payload_bytes as i32).to_be_bytes().to_vec();
        payload.resize(4 + payload_bytes, 0);
        metadata.extend(support::named(7, "ReviewPayload", &payload));
    }
    let bytes = support::litematic(7, None, 3700, &metadata, &[region]);
    let hash = blockscope_scene::sha256(&bytes).to_hex();
    let path = dir.join("model.litematic");
    std::fs::write(&path, bytes).unwrap();
    (path, hash)
}

fn request(id: &str, input: &Path, output: &Path, width: u32) -> Value {
    json!({
        "type": "render",
        "id": id,
        "input": { "path": input },
        "views": [45],
        "width": width,
        "height": width,
        "supersample": 1,
        "backend": "cpu",
        "outputDir": output,
    })
}

fn only_result<'a>(messages: &'a [Value], id: &str) -> &'a Value {
    let results: Vec<_> = messages
        .iter()
        .filter(|message| message["type"] == "result")
        .collect();
    assert_eq!(
        results.len(),
        1,
        "exactly one terminal result: {messages:?}"
    );
    assert_eq!(results[0]["id"], id);
    results[0]
}

#[test]
fn idle_worker_shutdown_does_not_fail_another_workers_active_job() {
    let dir = tempfile::tempdir().unwrap();
    let (input, hash) = write_fixture(dir.path(), 0);
    let mut supervisor = Supervisor::start(2);
    let mut job = request("active", &input, &dir.path().join("out"), 2048);
    job["input"]["hash"] = json!(hash);
    supervisor.send(&job);

    let messages = supervisor.finish(false);
    assert_eq!(only_result(&messages, "active")["ok"], true);
}

#[test]
fn late_hash_completion_does_not_answer_a_shutdown_request_twice() {
    let dir = tempfile::tempdir().unwrap();
    let (input, hash) = write_fixture(dir.path(), 16 * 1024 * 1024);
    let output = dir.path().join("out");
    let mut supervisor = Supervisor::start(2);
    let mut active = request("active", &input, &output, 2048);
    active["input"]["hash"] = json!(hash);
    supervisor.send(&active);
    supervisor.send(&request("hashing", &input, &output, 64));

    // The active frame keeps the event loop alive while the hasher finishes after shutdown.
    let messages = supervisor.finish(false);
    let results: Vec<_> = messages
        .iter()
        .filter(|message| message["type"] == "result")
        .collect();
    assert_eq!(results.len(), 2, "one result per request: {messages:?}");
    for id in ["active", "hashing"] {
        let matching: Vec<_> = results.iter().filter(|result| result["id"] == id).collect();
        assert_eq!(matching.len(), 1, "one result for {id}: {messages:?}");
        if id == "active" {
            assert_eq!(matching[0]["ok"], true);
        } else {
            assert!(
                matching[0]["ok"] == true || matching[0]["error"]["code"] == "SHUTDOWN",
                "{}",
                matching[0]
            );
        }
    }
}

fn assert_pending_hash_answered(eof: bool) {
    let dir = tempfile::tempdir().unwrap();
    let (input, _) = write_fixture(dir.path(), 16 * 1024 * 1024);
    let mut supervisor = Supervisor::start(1);
    supervisor.send(&request("hashing", &input, &dir.path().join("out"), 64));

    let messages = supervisor.finish(eof);
    let result = only_result(&messages, "hashing");
    // Either completed work or an explicit shutdown error settles the accepted request.
    assert!(
        result["ok"] == true || result["error"]["code"] == "SHUTDOWN",
        "{result}"
    );
}

#[test]
fn shutdown_answers_a_request_still_being_hashed_before_bye() {
    assert_pending_hash_answered(false);
}

#[test]
fn stdin_eof_answers_a_request_still_being_hashed_before_bye() {
    assert_pending_hash_answered(true);
}
