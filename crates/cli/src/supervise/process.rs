use super::{Event, Job, Spec, Worker, is_video_request};
use crate::CliError;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::Duration;

/// A worker that never writes `hello` must not stall the supervisor: the
/// reader thread hands the line over through a channel and the event loop waits
/// with a deadline.
const WORKER_HELLO_TIMEOUT: Duration = Duration::from_secs(30);

/// Wait for the worker's `hello` line with a deadline. A blocking read here
/// would freeze the event loop that enforces job timeouts and the memory
/// ceiling, so the line arrives through a channel instead.
pub(super) fn await_hello(
    rx: Receiver<std::io::Result<String>>,
    timeout: Duration,
) -> Result<String, CliError> {
    match rx.recv_timeout(timeout) {
        Ok(Ok(hello)) => Ok(hello),
        Ok(Err(error)) => Err(CliError::internal(format!("read worker hello: {error}"))),
        Err(_) => Err(CliError::internal(format!(
            "worker did not send hello within {} seconds",
            timeout.as_secs()
        ))),
    }
}

pub(super) fn spawn_worker(
    index: usize,
    generation: u64,
    spec: &Spec,
    tx: SyncSender<Event>,
) -> Result<Worker, CliError> {
    let exe = std::env::current_exe()
        .map_err(|error| CliError::internal(format!("current exe: {error}")))?;

    let mut command = Command::new(exe);
    command
        .arg("supervised-worker")
        .arg("--threads")
        .arg(spec.threads.to_string())
        .arg("--cache")
        .arg(spec.cache.to_string())
        .arg("--cache-bytes")
        .arg(spec.cache_bytes.to_string())
        .args(&spec.assets)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    if let Some(ffmpeg) = &spec.ffmpeg {
        command.arg("--ffmpeg").arg(ffmpeg);
    }
    if spec.force_limits {
        command.arg("--force-limits");
    }
    if spec.ignore_block_entity_nbt {
        command.arg("--ignore-block-entity-nbt");
    }
    if spec.greedy_mesh {
        command.arg("--greedy-mesh");
    }
    if spec.content.no_entities {
        command.arg("--no-entities");
    }
    if spec.content.no_block_entity_details {
        command.arg("--no-block-entity-details");
    }
    if spec.quantize_mesh {
        command.arg("--quantize-mesh");
    }

    let mut child = command
        .spawn()
        .map_err(|error| CliError::internal(format!("spawn worker {index}: {error}")))?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| CliError::internal("worker has no stdin"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| CliError::internal("worker has no stdout"))?;

    // One reader thread owns stdout for the worker's whole life: it hands the
    // `hello` line over a channel so the caller can wait with a deadline, then
    // streams the remaining lines as events.
    let mut reader = BufReader::new(stdout);
    let (hello_tx, hello_rx) = mpsc::channel();
    let lines_tx = tx.clone();
    thread::spawn(move || {
        let mut hello = String::new();
        let result = reader.read_line(&mut hello).map(|_| hello);
        if hello_tx.send(result).is_err() {
            return;
        }
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if lines_tx
                .send(Event::WorkerLine {
                    index,
                    generation,
                    line,
                })
                .is_err()
            {
                return;
            }
        }
        let _ = lines_tx.send(Event::WorkerClosed { index, generation });
    });

    let hello = match await_hello(hello_rx, WORKER_HELLO_TIMEOUT) {
        Ok(hello) => hello,
        Err(error) => {
            // Killing the child closes stdout, which releases the reader
            // thread that is still blocked on the first line.
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    };
    if let Err(error) = validate_hello(&hello) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }

    Ok(Worker {
        child,
        stdin,
        busy: None,
        png_stage: None,
        deadline: None,
        generation,
        rss_bytes: None,
    })
}

fn validate_hello(line: &str) -> Result<(), CliError> {
    let hello: Value = serde_json::from_str(line)
        .map_err(|error| CliError::internal(format!("invalid worker hello: {error}")))?;
    if hello["type"] != "hello" {
        return Err(CliError::internal("worker did not send hello"));
    }
    if hello["protocolVersion"].as_u64() != Some(u64::from(crate::serve::PROTOCOL_VERSION)) {
        return Err(CliError::input(format!(
            "PROTOCOL_MISMATCH: worker protocol must be {}, got {}",
            crate::serve::PROTOCOL_VERSION,
            hello["protocolVersion"]
        )));
    }
    Ok(())
}

/// Hash requests off the supervisor's event loop.
///
/// The supervisor still validates the queue before accepting a job, so an
/// overloaded pool rejects requests without reading their input files.
pub(super) fn hash_requests(rx: Receiver<Job>, tx: SyncSender<Event>) {
    while let Ok(mut job) = rx.recv() {
        if job.hash.is_empty() {
            job.hash = route_key(&job.line);
        }
        if tx.send(Event::RequestReady(job)).is_err() {
            break;
        }
    }
}

pub(super) fn read_stdin(tx: SyncSender<Event>) {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    loop {
        let line = match crate::file_io::read_line_limited(
            &mut input,
            crate::file_io::MAX_REQUEST_LINE_BYTES,
        ) {
            Ok(crate::file_io::LineRead::Line(line)) => line,
            Ok(crate::file_io::LineRead::Eof) => break,
            Ok(crate::file_io::LineRead::TooLong) => {
                let _ = tx.send(Event::Invalid {
                    id: String::new(),
                    message: format!(
                        "request line exceeds {} bytes",
                        crate::file_io::MAX_REQUEST_LINE_BYTES
                    ),
                });
                continue;
            }
            Ok(crate::file_io::LineRead::InvalidUtf8) => {
                let _ = tx.send(Event::Invalid {
                    id: String::new(),
                    message: "request line is not valid UTF-8".to_string(),
                });
                continue;
            }
            Err(_) => break,
        };

        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        let value: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(error) => {
                let _ = tx.send(Event::Invalid {
                    id: String::new(),
                    message: error.to_string(),
                });
                continue;
            }
        };

        match value.get("type").and_then(Value::as_str) {
            Some("shutdown") => {
                let _ = tx.send(Event::Shutdown);
                return;
            }
            Some("render") => {
                let id = value
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let hash = value
                    .pointer("/input/hash")
                    .and_then(Value::as_str)
                    .filter(|hash| !hash.is_empty())
                    .map(|hash| hash.to_ascii_lowercase())
                    .unwrap_or_default();
                let video = is_video_request(&value);
                if tx
                    .send(Event::Request(Job {
                        id,
                        hash,
                        line: line.to_string(),
                        attempts: 0,
                        video,
                    }))
                    .is_err()
                {
                    return;
                }
            }
            other => {
                let id = value
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let message = format!("unknown message type '{}'", other.unwrap_or_default());
                let _ = tx.send(Event::Invalid { id, message });
            }
        }
    }

    let _ = tx.send(Event::StdinClosed);
}

/// Build the sticky-routing key without blocking the stdin reader.
pub(super) fn route_key(line: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return String::new();
    };

    value
        .pointer("/input/path")
        .and_then(Value::as_str)
        .and_then(|path| {
            crate::file_io::read_file_limited(
                std::path::Path::new(path),
                crate::file_io::DEFAULT_INPUT_LIMIT,
            )
            .ok()
        })
        .map(|bytes| blockscope_scene::sha256(&bytes).to_hex())
        .unwrap_or_default()
}

#[cfg(test)]
mod protocol_tests {
    use super::validate_hello;

    #[test]
    fn workers_must_advertise_protocol_six_before_receiving_jobs() {
        assert!(validate_hello(r#"{"type":"hello","protocolVersion":6}"#).is_ok());
        let old = validate_hello(r#"{"type":"hello","protocolVersion":5}"#).unwrap_err();
        assert_eq!(
            old.message,
            "PROTOCOL_MISMATCH: worker protocol must be 6, got 5"
        );
        for line in [
            r#"{"type":"hello","protocolVersion":4}"#,
            r#"{"type":"hello","protocolVersion":7}"#,
            r#"{"type":"hello","protocolVersion":"6"}"#,
            r#"{"type":"hello"}"#,
            r#"{"type":"result","message":"hello","protocolVersion":6}"#,
            "not JSON",
        ] {
            assert!(
                validate_hello(line).is_err(),
                "accepted invalid handshake: {line}"
            );
        }
    }
}
