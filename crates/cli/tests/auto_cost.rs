mod support;

use serde_json::Value;
use std::{fs, process::Output};
use support::*;

fn decision(output: &Output) -> Value {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let mut events = stderr
        .lines()
        .filter_map(|s| s.strip_prefix("auto-decision "));
    let event = serde_json::from_str(events.next().expect("candidate decision")).unwrap();
    assert!(events.next().is_none());
    event
}

#[test]
fn candidate_is_opt_in_and_budget_selects_byte_exact_bands() {
    let input = write_fixture(&basic_fixture());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("result.png");
    let mut args = vec![
        "render",
        input.path().to_str().unwrap(),
        "--output",
        path.to_str().unwrap(),
        "--width",
        "256",
        "--height",
        "269",
        "--supersample",
        "1",
        "--threads",
        "4",
        "--json",
    ];
    let original = run(&args);
    assert!(original.status.success());
    assert!(!String::from_utf8_lossy(&original.stderr).contains("auto-decision"));
    let bytes = fs::read(&path).unwrap();

    args.extend(["--auto-policy", "cost"]);
    let advisory = run(&args);
    let report = decision(&advisory);
    assert_eq!(report["executed"], "cpu");
    assert_eq!(report["dda"]["reason"], "outside-scene-profile");
    assert_eq!(report["schemaVersion"], 2);
    assert_eq!(report["dda"].get("reference"), Some(&Value::Null));
    assert_eq!(report["recommendation"], "cpu");
    assert_eq!(advisory.stdout, original.stdout);
    assert_eq!(fs::read(&path).unwrap(), bytes);

    args.extend(["--pixel-budget-mib", "1"]);
    let bounded = run(&args);
    let report = decision(&bounded);
    assert_eq!(report["executed"], "cpu-banded");
    assert_eq!(report["recommendation"], "cpu-banded");
    assert_eq!(report["dda"]["reason"], "pixel-budget");
    assert_eq!(report["dda"].get("reference"), Some(&Value::Null));
    assert_eq!(report["bandRows"], 128);
    assert_eq!(report["pixelBudgetBytes"], 1_048_576);
    assert_eq!(bounded.stdout, original.stdout);
    assert_eq!(fs::read(&path).unwrap(), bytes);

    *args.last_mut().unwrap() = "2";
    let roomy = run(&args);
    assert_eq!(decision(&roomy)["executed"], "cpu");
    assert_eq!(roomy.stdout, original.stdout);
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn impossible_budget_preserves_existing_output() {
    let input = write_fixture(&basic_fixture());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("existing.png");
    fs::write(&path, b"keep").unwrap();
    let result = run(&[
        "render",
        input.path().to_str().unwrap(),
        "--output",
        path.to_str().unwrap(),
        "--auto-policy",
        "cost",
        "--pixel-budget-mib",
        "1",
        "--width",
        "4096",
        "--height",
        "64",
        "--supersample",
        "4",
        "--json",
    ]);
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("OUTPUT_TOO_LARGE"));
    assert!(result.stdout.is_empty());
    assert_eq!(fs::read(path).unwrap(), b"keep");
}

#[test]
fn candidate_scope_is_checked_before_opening_the_input() {
    for extra in [
        vec!["--pixel-budget-mib", "1"],
        vec!["--auto-policy", "cost", "--backend", "dda"],
        vec!["--auto-policy", "cost", "--backend", "cpu"],
        vec!["--auto-policy", "cost", "--band-rows", "1"],
        vec!["--auto-policy", "cost", "--views", "45,135"],
        vec!["--auto-policy", "cost", "--terminal-width", "20"],
        vec!["--auto-policy", "cost", "--no-file"],
    ] {
        let mut args = vec!["render", "absent.litematic", "--json"];
        args.extend(extra);
        let output = run(&args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("INVALID_RENDER_OPTIONS"),
            "{args:?}"
        );
    }
}
