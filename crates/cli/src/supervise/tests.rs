use super::*;

fn capacity_with_memory(available: u64) -> Capacity {
    Capacity {
        platform: "test".to_string(),
        cores: 4,
        cpu_quota_milli: None,
        memory_limit_bytes: available,
        memory_available_bytes: available,
        suggested_workers: 2,
        suggested_threads: 2,
        suggested_max_quads: 20_000_000,
        default_width: 1024,
        default_height: 1024,
        default_supersample: 2,
    }
}

#[test]
fn memory_limit_keeps_headroom() {
    let capacity = capacity_with_memory(8 * 1024 * MIB);
    let limit = memory_limit(&capacity, 2, 0).unwrap();
    // 4 GiB per worker minus 15 percent headroom.
    assert!(limit > 3 * 1024 * MIB && limit < 4 * 1024 * MIB, "{limit}");
}

#[test]
fn memory_limit_override_wins() {
    let capacity = capacity_with_memory(8 * 1024 * MIB);
    assert_eq!(memory_limit(&capacity, 2, 512), Some(512 * MIB));
}

#[test]
fn unknown_memory_disables_the_limit() {
    let capacity = capacity_with_memory(0);
    assert_eq!(memory_limit(&capacity, 2, 0), None);
}

#[test]
fn cache_budget_follows_the_per_worker_memory_limit() {
    let limit = 4 * 1024 * MIB;
    assert_eq!(cache_budget(0, Some(limit)), limit / 2);
    assert_eq!(cache_budget(0, None), 0);
    assert_eq!(cache_budget(123 * MIB, Some(limit)), 123 * MIB);
    assert_eq!(cache_budget(0, Some(64 * MIB)), 32 * MIB);
}

#[test]
fn route_key_hashes_regular_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.litematic");
    std::fs::write(&path, b"data").unwrap();
    let line = json!({
        "type": "render",
        "input": { "path": path },
    })
    .to_string();

    let key = route_key(&line);
    assert_eq!(key.len(), 64, "{key}");
}

#[test]
fn sticky_routing_hints_stay_bounded() {
    let mut sticky = HashMap::new();
    for index in 0..=MAX_STICKY_ENTRIES {
        remember_sticky(&mut sticky, &format!("hash-{index}"), index);
    }

    assert!(sticky.len() <= MAX_STICKY_ENTRIES);
    remember_sticky(&mut sticky, "hash-0", 0);
    assert_eq!(sticky.get("hash-0"), Some(&0));
}

#[test]
fn injects_hash_when_the_request_omits_it() {
    let line = json!({
        "type": "render",
        "input": { "path": "/tmp/model.litematic" },
    })
    .to_string();

    let injected = inject_input_hash(&line, "abc123");
    let value: Value = serde_json::from_str(&injected).unwrap();
    assert_eq!(
        value.pointer("/input/hash").and_then(Value::as_str),
        Some("abc123")
    );
}

#[test]
fn keeps_a_caller_supplied_hash() {
    let line = json!({
        "type": "render",
        "input": { "path": "/tmp/model.litematic", "hash": "caller" },
    })
    .to_string();

    let injected = inject_input_hash(&line, "supervisor");
    let value: Value = serde_json::from_str(&injected).unwrap();
    assert_eq!(
        value.pointer("/input/hash").and_then(Value::as_str),
        Some("caller")
    );
}

#[test]
fn video_jobs_use_the_video_timeout() {
    let image = Some(Duration::from_secs(60));
    let video = Some(Duration::from_secs(600));
    assert_eq!(job_timeout(false, video, image), image);
    assert_eq!(job_timeout(true, video, image), video);
    assert_eq!(job_timeout(true, None, image), None);
    assert_eq!(job_timeout(false, video, None), None);
}

#[test]
fn video_requests_are_detected_as_case_insensitively_as_the_worker_accepts_them() {
    for format in ["mp4", "gif", "MP4", "Gif", "mP4"] {
        let value = json!({ "type": "render", "format": format });
        assert!(is_video_request(&value), "{format} must be a video job");
    }
    for format in ["png", "PNG", "webp"] {
        let value = json!({ "type": "render", "format": format });
        assert!(
            !is_video_request(&value),
            "{format} must not be a video job"
        );
    }
    assert!(!is_video_request(&json!({ "type": "render" })));
}

#[test]
fn a_worker_that_never_sends_hello_times_out() {
    let (tx, rx) = mpsc::channel();
    let started = Instant::now();

    let error = await_hello(rx, Duration::from_millis(50)).expect_err("must not block forever");

    assert!(error.message.contains("hello"), "{}", error.message);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the wait must end at the deadline"
    );
    drop(tx);
}

#[test]
fn a_hello_that_arrives_in_time_is_returned() {
    let (tx, rx) = mpsc::channel();
    tx.send(Ok("{\"type\":\"hello\"}\n".to_string())).unwrap();

    assert_eq!(
        await_hello(rx, Duration::from_secs(5)).unwrap(),
        "{\"type\":\"hello\"}\n"
    );
}

#[test]
fn a_failed_hello_read_is_reported() {
    let (tx, rx) = mpsc::channel();
    tx.send(Err(std::io::Error::other("pipe closed"))).unwrap();

    let error = await_hello(rx, Duration::from_secs(5)).expect_err("read failure must surface");
    assert!(error.message.contains("hello"), "{}", error.message);
}

#[test]
fn every_in_flight_job_is_answered_when_the_pool_shuts_down() {
    let jobs = vec![
        Job {
            id: "first".to_string(),
            hash: String::new(),
            line: "{}".to_string(),
            attempts: 0,
            video: false,
        },
        Job {
            id: "second".to_string(),
            hash: String::new(),
            line: "{}".to_string(),
            attempts: 1,
            video: true,
        },
    ];

    let mut out = Vec::new();
    fail_busy_jobs(
        jobs.into_iter(),
        &mut out,
        "SHUTDOWN",
        "worker is shutting down",
    )
    .unwrap();

    let written = String::from_utf8(out).unwrap();
    let lines: Vec<Value> = written
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2, "one response per in-flight job: {written}");
    assert_eq!(lines[0]["id"], "first");
    assert_eq!(lines[1]["id"], "second");
    for line in &lines {
        assert_eq!(line["ok"], false);
        assert_eq!(line["error"]["code"], "SHUTDOWN");
    }
}

#[test]
fn route_key_returns_empty_hash_for_unreadable_paths() {
    let line = json!({
        "type": "render",
        "input": { "path": "definitely-not-a-file" },
    })
    .to_string();

    assert_eq!(route_key(&line), "");
}
