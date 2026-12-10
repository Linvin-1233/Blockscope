use std::process::{Command, Stdio};

fn assert_rejected(option: &str, value: &str) {
    let output = Command::new(env!("CARGO_BIN_EXE_blockscope"))
        .args([
            "supervise",
            "--workers",
            "1",
            "--threads",
            "1",
            option,
            value,
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{option}: {stderr}");
    assert!(
        stderr.contains("INVALID_RENDER_OPTIONS"),
        "{option}: {stderr}"
    );
    assert!(!stderr.contains("panicked"), "{option}: {stderr}");
    assert!(output.stdout.is_empty(), "{option} must fail before hello");
}

#[test]
fn supervisor_rejects_overflowing_memory_before_starting_workers() {
    assert_rejected("--memory", "17592186044416");
}

#[test]
fn supervisor_rejects_overflowing_image_timeout_before_starting_workers() {
    assert_rejected("--timeout", "18446744073709551615");
}

#[test]
fn supervisor_rejects_overflowing_video_timeout_before_starting_workers() {
    assert_rejected("--video-timeout", "18446744073709551615");
}
