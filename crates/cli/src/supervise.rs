use crate::capacity::Capacity;
use crate::serve::PROTOCOL_VERSION;
use crate::{AssetArgs, CliError, MeshOptionArgs};
use blockscope_video::Ffmpeg;
use clap::Args;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

mod process;
mod rss;

#[cfg(test)]
use self::process::{await_hello, route_key};
use self::process::{hash_requests, read_stdin, spawn_worker};

use self::rss::process_rss_bytes;

const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);
const MIB: u64 = 1024 * 1024;
/// Upper bound for worker processes; each worker also owns threads and a cache.
const MAX_SUPERVISOR_WORKERS: u32 = 256;
/// The sticky map is only a cache-locality hint; cap it so a long-lived
/// supervisor does not grow with every distinct input file.
const MAX_STICKY_ENTRIES: usize = 4096;

#[derive(Debug, Args)]
pub struct SuperviseArgs {
    #[command(flatten)]
    assets: AssetArgs,
    /// Number of worker processes; 0 uses the capacity suggestion.
    #[arg(long, default_value_t = 0)]
    workers: u32,
    /// Rasterizer threads per worker; 0 uses the capacity suggestion.
    #[arg(long, default_value_t = 0)]
    threads: u32,
    /// Jobs that may wait for a busy worker; 0 uses workers * 2.
    #[arg(long, default_value_t = 0)]
    queue: u32,
    /// Parsed scenes each worker keeps for repeated inputs.
    #[arg(long, default_value_t = 1)]
    cache: u32,
    /// Estimated cache budget per worker in bytes; 0 uses half available memory.
    #[arg(long, default_value_t = 0)]
    cache_bytes: u64,
    /// Per-job timeout in seconds; 0 disables it.
    #[arg(long, default_value_t = 60)]
    timeout: u64,
    /// Per-video-job timeout in seconds; 0 disables it.
    #[arg(long, default_value_t = 600)]
    video_timeout: u64,
    /// Per-worker memory ceiling in MiB; 0 derives it from capacity.
    #[arg(long, default_value_t = 0)]
    memory: u64,
    /// External ffmpeg executable passed to every worker.
    #[arg(long, value_name = "PATH")]
    ffmpeg: Option<PathBuf>,
    #[command(flatten)]
    mesh: MeshOptionArgs,
    #[command(flatten)]
    content: crate::EntityContentArgs,
    #[command(flatten)]
    limits: crate::LimitArgs,
}

struct Job {
    id: String,
    hash: String,
    line: String,
    attempts: u8,
    video: bool,
}

struct Worker {
    child: Child,
    stdin: ChildStdin,
    busy: Option<Job>,
    png_stage: Option<tempfile::TempDir>,
    deadline: Option<Instant>,
    generation: u64,
    rss_bytes: Option<u64>,
}

struct Spec {
    threads: u32,
    cache: u32,
    cache_bytes: u64,
    greedy_mesh: bool,
    quantize_mesh: bool,
    content: crate::EntityContentArgs,
    assets: Vec<OsString>,
    timeout: Option<Duration>,
    video_timeout: Option<Duration>,
    memory_limit: Option<u64>,
    force_limits: bool,
    ignore_block_entity_nbt: bool,
    ffmpeg: Option<PathBuf>,
}

enum Event {
    Request(Job),
    RequestReady(Job),
    WorkerLine {
        index: usize,
        generation: u64,
        line: String,
    },
    WorkerClosed {
        index: usize,
        generation: u64,
    },
    Invalid {
        id: String,
        message: String,
    },
    Shutdown,
    StdinClosed,
}

pub fn run(args: SuperviseArgs) -> Result<(), CliError> {
    crate::warn_forced(args.limits.force_limits);
    let capacity = Capacity::detect();
    let workers = if args.workers == 0 {
        capacity.suggested_workers
    } else {
        args.workers
    }
    .max(1);
    if workers > MAX_SUPERVISOR_WORKERS {
        return Err(CliError::input(format!(
            "INVALID_RENDER_OPTIONS: workers must be at most {MAX_SUPERVISOR_WORKERS}"
        )));
    }
    let threads = if args.threads == 0 {
        capacity.suggested_threads.min(crate::MAX_THREADS)
    } else {
        args.threads
    }
    .max(1);
    if threads > crate::MAX_THREADS {
        return Err(CliError::input(format!(
            "INVALID_RENDER_OPTIONS: threads must be at most {}",
            crate::MAX_THREADS
        )));
    }
    let queue_limit = if args.queue == 0 {
        workers.saturating_mul(2)
    } else {
        args.queue
    } as usize;

    let timeout = checked_timeout(args.timeout, "timeout")?;
    let video_timeout = checked_timeout(args.video_timeout, "video-timeout")?;
    let memory_limit = memory_limit(&capacity, workers, args.memory)?;
    let (ffmpeg, ffmpeg_error) = match Ffmpeg::discover(args.ffmpeg.as_deref()) {
        Ok(ffmpeg) => (Some(ffmpeg), None),
        Err(error) => (None, Some(error.to_string())),
    };
    let cache_bytes = cache_budget(args.cache_bytes, memory_limit);

    let spec = Spec {
        threads,
        cache: args.cache,
        cache_bytes,
        greedy_mesh: args.mesh.options().greedy,
        quantize_mesh: args.mesh.options().quantize_positions,
        content: args.content,
        assets: args.assets.cli_args(),
        timeout,
        video_timeout,
        memory_limit,
        force_limits: args.limits.force_limits,
        ignore_block_entity_nbt: args.limits.ignore_block_entity_nbt,
        ffmpeg: args.ffmpeg.clone(),
    };

    if workers.saturating_mul(threads) > capacity.cores {
        eprintln!(
            "blockscope supervise: {} workers x {} threads exceeds {} cores",
            workers, threads, capacity.cores
        );
    }

    let channel_capacity = queue_limit
        .saturating_add(workers as usize)
        .saturating_add(16);
    let (tx, rx) = mpsc::sync_channel(channel_capacity);
    let input = tx.clone();
    thread::spawn(move || read_stdin(input));

    let (hash_tx, hash_rx) = mpsc::sync_channel::<Job>(channel_capacity);
    let hasher_tx = tx.clone();
    thread::spawn(move || hash_requests(hash_rx, hasher_tx));

    let mut generation = 0u64;
    let mut pool = Vec::with_capacity(workers as usize);
    for index in 0..workers as usize {
        pool.push(spawn_worker(index, generation, &spec, tx.clone())?);
        generation += 1;
    }

    let stdout = std::io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    write_line(
        &mut out,
        &json!({
            "type": "hello",
            "protocolVersion": PROTOCOL_VERSION,
            "engineVersion": env!("CARGO_PKG_VERSION"),
            "platform": &capacity.platform,
            "cores": capacity.cores,
            "memoryLimitBytes": capacity.memory_limit_bytes,
            "memoryAvailableBytes": capacity.memory_available_bytes,
            "workers": workers,
            "threadsPerWorker": threads,
            "queueLimit": queue_limit,
            "cacheEntries": spec.cache,
            "cacheBytes": spec.cache_bytes,
            "backends": if cfg!(feature = "gpu") {
                vec!["cpu", "auto", "gpu"]
            } else {
                vec!["cpu", "auto"]
            },
            "defaultLod": 1,
            "suggestedMaxQuads": capacity.suggested_max_quads,
            "timeoutSeconds": timeout.map(|value| value.as_secs()),
            "videoTimeoutSeconds": video_timeout.map(|value| value.as_secs()),
            "memoryLimitPerWorkerBytes": memory_limit,
            "defaultTier": {
                "width": capacity.default_width,
                "height": capacity.default_height,
                "supersample": capacity.default_supersample,
            },
            "video": crate::video::hello_object(ffmpeg.as_ref(), ffmpeg_error.as_deref()),
        }),
    )?;

    let mut queue: VecDeque<Job> = VecDeque::new();
    let mut sticky: HashMap<String, usize> = HashMap::new();
    // The single hasher returns jobs in FIFO order. Retain their IDs so shutdown
    // can settle accepted requests without waiting for file I/O to finish.
    let mut pending_hashes: VecDeque<String> = VecDeque::new();
    let mut shutdown_at: Option<Instant> = None;
    let mut last_sample = Instant::now();

    loop {
        let event = match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(event) => Some(event),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };

        match event {
            Some(Event::Request(job)) => {
                if shutdown_at.is_some() {
                    write_error(&mut out, &job.id, "SHUTDOWN", "worker is shutting down")?;
                    continue;
                }
                let busy = pool.iter().filter(|worker| worker.busy.is_some()).count();
                let outstanding = queue
                    .len()
                    .saturating_add(pending_hashes.len())
                    .saturating_add(busy);
                if outstanding >= queue_limit.saturating_add(pool.len()) {
                    write_error(&mut out, &job.id, "BUSY", "queue is full")?;
                    continue;
                }

                if job.hash.is_empty() {
                    pending_hashes.push_back(job.id.clone());
                    if let Err(error) = hash_tx.send(job) {
                        pending_hashes.pop_back();
                        write_error(
                            &mut out,
                            &error.0.id,
                            "INTERNAL_ERROR",
                            "hash worker stopped",
                        )?;
                    }
                } else {
                    queue.push_back(job);
                    dispatch(&mut pool, &mut queue, &mut sticky, &spec, &mut out)?;
                }
            }
            Some(Event::RequestReady(job)) => {
                pending_hashes.pop_front();
                if shutdown_at.is_some() {
                    // Shutdown already answered every pending hash request.
                    continue;
                }
                queue.push_back(job);
                dispatch(&mut pool, &mut queue, &mut sticky, &spec, &mut out)?;
            }
            Some(Event::WorkerLine {
                index,
                generation: event_generation,
                line,
            }) => {
                if pool
                    .get(index)
                    .is_none_or(|worker| worker.generation != event_generation)
                {
                    continue;
                }

                let value: Value = match serde_json::from_str(&line) {
                    Ok(value) => value,
                    Err(_) => continue,
                };
                match value.get("type").and_then(Value::as_str) {
                    Some("result") => {
                        pool[index].png_stage = None;
                        writeln!(out, "{line}")
                            .and_then(|_| out.flush())
                            .map_err(|error| CliError::internal(format!("stdout: {error}")))?;
                        if let Some(worker) = pool.get_mut(index) {
                            worker.busy = None;
                            worker.deadline = None;
                            worker.rss_bytes = None;
                        }
                        dispatch(&mut pool, &mut queue, &mut sticky, &spec, &mut out)?;
                    }
                    Some("hello") | Some("bye") => {}
                    _ => {}
                }
            }
            Some(Event::WorkerClosed {
                index,
                generation: event_generation,
            }) => {
                if pool
                    .get(index)
                    .is_none_or(|worker| worker.generation != event_generation)
                {
                    continue;
                }
                if shutdown_at.is_some() {
                    fail_busy_jobs(
                        pool[index].busy.take().into_iter(),
                        &mut out,
                        "SHUTDOWN",
                        "worker is shutting down",
                    )?;
                    continue;
                }

                let job = pool.get_mut(index).and_then(|worker| worker.busy.take());
                // A worker that closed stdout may still be running. A blocking
                // wait here would stall the loop that enforces timeouts and the
                // memory ceiling, so reap it by killing it first.
                let _ = pool[index].child.kill();
                let _ = pool[index].child.wait();

                if let Some(job) = job {
                    fail_job(
                        job,
                        "INTERNAL_ERROR",
                        "worker exited during the job",
                        &mut queue,
                        &mut out,
                    )?;
                }

                match spawn_worker(index, generation, &spec, tx.clone()) {
                    Ok(worker) => {
                        generation += 1;
                        pool[index] = worker;
                        dispatch(&mut pool, &mut queue, &mut sticky, &spec, &mut out)?;
                    }
                    Err(error) => {
                        eprintln!("blockscope supervise: cannot restart worker {index}: {error}");
                        shutdown_at = Some(begin_shutdown(
                            &mut pool,
                            &mut queue,
                            &mut pending_hashes,
                            &mut out,
                        )?);
                    }
                }
            }
            Some(Event::Invalid { id, message }) => {
                write_error(&mut out, &id, "INVALID_REQUEST", &message)?;
            }
            Some(Event::Shutdown) | Some(Event::StdinClosed) if shutdown_at.is_none() => {
                shutdown_at = Some(begin_shutdown(
                    &mut pool,
                    &mut queue,
                    &mut pending_hashes,
                    &mut out,
                )?);
            }
            Some(Event::Shutdown) | Some(Event::StdinClosed) => {}
            None => {}
        }

        if shutdown_at.is_none() {
            if last_sample.elapsed() >= Duration::from_millis(500) {
                last_sample = Instant::now();
                for worker in &mut pool {
                    worker.rss_bytes = if worker.busy.is_some() {
                        process_rss_bytes(&worker.child)
                    } else {
                        None
                    };
                }
            }

            enforce_limits(
                &mut pool,
                &mut queue,
                &mut sticky,
                &spec,
                &tx,
                &mut generation,
                &mut out,
            )?;
        }

        if let Some(deadline) = shutdown_at {
            if shutdown_complete(&mut pool) {
                break;
            }
            if Instant::now() >= deadline {
                fail_busy_jobs(
                    pool.iter_mut().filter_map(|worker| worker.busy.take()),
                    &mut out,
                    "SHUTDOWN",
                    "worker is shutting down",
                )?;
                for worker in &mut pool {
                    let _ = worker.child.kill();
                    let _ = worker.child.wait();
                }
                break;
            }
        }
    }

    write_line(&mut out, &json!({ "type": "bye" }))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn enforce_limits(
    pool: &mut [Worker],
    queue: &mut VecDeque<Job>,
    sticky: &mut HashMap<String, usize>,
    spec: &Spec,
    tx: &SyncSender<Event>,
    generation: &mut u64,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let now = Instant::now();
    let mut restarted = false;

    for (index, worker) in pool.iter_mut().enumerate() {
        let timed_out = worker.deadline.is_some_and(|deadline| now >= deadline);
        let over_memory = spec
            .memory_limit
            .zip(worker.rss_bytes)
            .is_some_and(|(limit, rss)| rss > limit);

        if !timed_out && !over_memory {
            continue;
        }

        let (code, message) = if timed_out {
            ("TIMEOUT", "job exceeded the timeout")
        } else {
            ("MEMORY_LIMIT", "worker exceeded its memory ceiling")
        };

        let job = worker.busy.take();
        worker.deadline = None;
        worker.rss_bytes = None;
        let _ = worker.child.kill();
        let _ = worker.child.wait();

        match spawn_worker(index, *generation, spec, tx.clone()) {
            Ok(replacement) => {
                *generation += 1;
                *worker = replacement;
                restarted = true;
            }
            Err(error) => {
                eprintln!("blockscope supervise: cannot restart worker {index}: {error}");
                return Err(CliError::internal("worker restart failed"));
            }
        }

        if let Some(job) = job {
            fail_job(job, code, message, queue, out)?;
        }
    }

    if restarted {
        dispatch(pool, queue, sticky, spec, out)?;
    }

    Ok(())
}

fn dispatch(
    pool: &mut [Worker],
    queue: &mut VecDeque<Job>,
    sticky: &mut HashMap<String, usize>,
    spec: &Spec,
    out: &mut impl Write,
) -> Result<(), CliError> {
    loop {
        let Some(index) = pool.iter().position(|worker| worker.busy.is_none()) else {
            return Ok(());
        };
        if queue.is_empty() {
            return Ok(());
        }

        let position = queue
            .iter()
            .position(|job| !job.hash.is_empty() && sticky.get(&job.hash) == Some(&index))
            .unwrap_or(0);
        let Some(job) = queue.remove(position) else {
            return Ok(());
        };

        if !job.hash.is_empty() {
            remember_sticky(sticky, &job.hash, index);
        }

        let mut line = if job.hash.is_empty() {
            job.line.clone()
        } else {
            inject_input_hash(&job.line, &job.hash)
        };
        let png_stage = if job.video {
            None
        } else {
            match stage_pngs(&mut line) {
                Ok(stage) => stage,
                Err(error) => {
                    write_error(out, &job.id, "IO_ERROR", &error.to_string())?;
                    continue;
                }
            }
        };
        let deadline = job_timeout(job.video, spec.video_timeout, spec.timeout)
            .map(|timeout| {
                Instant::now().checked_add(timeout).ok_or_else(|| {
                    CliError::input("INVALID_RENDER_OPTIONS: job timeout is too large")
                })
            })
            .transpose()?;
        let worker = &mut pool[index];
        if writeln!(worker.stdin, "{line}")
            .and_then(|_| worker.stdin.flush())
            .is_err()
        {
            let _ = worker.child.kill();
            let _ = worker.child.wait();
            write_error(out, &job.id, "INTERNAL_ERROR", "worker stdin is closed")?;
            continue;
        }
        worker.deadline = deadline;
        worker.png_stage = png_stage;
        worker.busy = Some(job);
    }
}

// The parent owns each attempt's directory so killing the worker still runs cleanup.
// Keep it on the output filesystem for publication by rename.
fn stage_pngs(line: &mut String) -> std::io::Result<Option<tempfile::TempDir>> {
    let mut request: Value = serde_json::from_str(line)?;
    let Some(output) = request["outputDir"].as_str().map(PathBuf::from) else {
        return Ok(None);
    };
    if !output.is_absolute() {
        return Ok(None);
    }
    std::fs::create_dir_all(&output)?;
    let stage = tempfile::Builder::new()
        .prefix(".blockscope-png-")
        .tempdir_in(output)?;
    request["_pngStage"] = json!(stage.path().file_name().unwrap().to_string_lossy());
    *line = request.to_string();
    Ok(Some(stage))
}

/// Whether a render request produces video. The worker lowercases `format`
/// before matching it, so the supervisor has to classify it the same way or a
/// legal `"MP4"` job would be given the image deadline instead of the video one.
fn is_video_request(value: &Value) -> bool {
    value
        .get("format")
        .and_then(Value::as_str)
        .map(str::to_ascii_lowercase)
        .is_some_and(|format| matches!(format.as_str(), "mp4" | "gif"))
}

fn job_timeout(
    video: bool,
    video_timeout: Option<Duration>,
    image_timeout: Option<Duration>,
) -> Option<Duration> {
    if video { video_timeout } else { image_timeout }
}

/// Remember a routing hint while keeping the map bounded.
fn remember_sticky(sticky: &mut HashMap<String, usize>, hash: &str, index: usize) {
    if sticky.len() >= MAX_STICKY_ENTRIES && !sticky.contains_key(hash) {
        sticky.clear();
    }
    sticky.insert(hash.to_string(), index);
}

/// Add the supervisor's already-computed hash when the caller omitted it, so
/// the worker can answer cache hits without re-reading the input file.
fn inject_input_hash(line: &str, hash: &str) -> String {
    let Ok(mut value) = serde_json::from_str::<Value>(line) else {
        return line.to_string();
    };
    let Some(input) = value.get_mut("input").and_then(Value::as_object_mut) else {
        return line.to_string();
    };
    if input.contains_key("hash") {
        return line.to_string();
    }
    input.insert("hash".to_string(), Value::String(hash.to_string()));
    serde_json::to_string(&value).unwrap_or_else(|_| line.to_string())
}

fn fail_job(
    mut job: Job,
    code: &str,
    message: &str,
    queue: &mut VecDeque<Job>,
    out: &mut impl Write,
) -> Result<(), CliError> {
    if job.attempts == 0 {
        job.attempts = 1;
        queue.push_front(job);
        Ok(())
    } else {
        write_error(out, &job.id, code, message)
    }
}

fn shutdown_complete(pool: &mut [Worker]) -> bool {
    // Child exit does not imply the stdout reader has delivered its result.
    pool.iter_mut()
        .all(|worker| worker.busy.is_none() && matches!(worker.child.try_wait(), Ok(Some(_))))
}

fn begin_shutdown(
    pool: &mut [Worker],
    queue: &mut VecDeque<Job>,
    pending_hashes: &mut VecDeque<String>,
    out: &mut impl Write,
) -> Result<Instant, CliError> {
    for id in pending_hashes.drain(..) {
        write_error(out, &id, "SHUTDOWN", "worker is shutting down")?;
    }
    fail_busy_jobs(queue.drain(..), out, "SHUTDOWN", "worker is shutting down")?;
    for worker in pool {
        let _ = writeln!(worker.stdin, "{{\"type\":\"shutdown\"}}");
        let _ = worker.stdin.flush();
    }
    Ok(Instant::now() + SHUTDOWN_GRACE)
}

fn checked_timeout(seconds: u64, option: &str) -> Result<Option<Duration>, CliError> {
    if seconds == 0 {
        return Ok(None);
    }
    let duration = Duration::from_secs(seconds);
    Instant::now().checked_add(duration).ok_or_else(|| {
        CliError::input(format!("INVALID_RENDER_OPTIONS: --{option} is too large"))
    })?;
    Ok(Some(duration))
}

fn memory_limit(
    capacity: &Capacity,
    workers: u32,
    override_mib: u64,
) -> Result<Option<u64>, CliError> {
    if override_mib > 0 {
        return override_mib.checked_mul(MIB).map(Some).ok_or_else(|| {
            CliError::input("INVALID_RENDER_OPTIONS: --memory is too large to represent in bytes")
        });
    }
    if capacity.memory_available_bytes == 0 {
        return Ok(None);
    }

    let per_worker = capacity.memory_available_bytes / u64::from(workers.max(1));
    Ok(Some(
        ((u128::from(per_worker) * 85 / 100) as u64).max(256 * MIB),
    ))
}

/// Derive a per-worker cache budget from the memory ceiling.
///
/// A worker that derives its own budget uses half of the *host* available
/// memory, which is far above its share when several workers share the host.
fn cache_budget(requested: u64, memory_limit: Option<u64>) -> u64 {
    if requested > 0 {
        return requested;
    }
    memory_limit.map(|limit| limit / 2).unwrap_or(0)
}

/// Answer every job a worker still holds. A client that never receives a
/// response for an accepted request cannot tell it apart from a lost
/// connection, so shutdown answers the in-flight jobs instead of dropping them.
fn fail_busy_jobs(
    jobs: impl Iterator<Item = Job>,
    out: &mut impl Write,
    code: &str,
    message: &str,
) -> Result<(), CliError> {
    for job in jobs {
        write_error(out, &job.id, code, message)?;
    }
    Ok(())
}

fn write_error(out: &mut impl Write, id: &str, code: &str, message: &str) -> Result<(), CliError> {
    let retryable = !matches!(code, "INVALID_REQUEST" | "INVALID_RENDER_OPTIONS");
    write_line(
        out,
        &json!({
            "type": "result",
            "id": id,
            "ok": false,
            "error": { "code": code, "message": message, "retryable": retryable },
        }),
    )
}

fn write_line(out: &mut impl Write, value: &Value) -> Result<(), CliError> {
    serde_json::to_writer(&mut *out, value).map_err(CliError::internal)?;
    out.write_all(b"\n")
        .and_then(|_| out.flush())
        .map_err(|error| CliError::input(format!("IO_ERROR: stdout: {error}")))
}

#[cfg(test)]
mod tests;
