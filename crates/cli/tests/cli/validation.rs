use super::*;

#[test]
fn forced_array_lengths_still_require_the_declared_payload() {
    for tag in [7, 11, 12] {
        let file = write_fixture(&named(tag, "", &i32::MAX.to_be_bytes()));
        let path = file.path().to_str().unwrap();
        let default = run(&["validate", path]);
        assert_eq!(default.status.code(), Some(2));
        let stderr = String::from_utf8(default.stderr).unwrap();
        assert!(
            stderr.contains("NBT_LIMIT_EXCEEDED") && stderr.contains("64000000"),
            "{stderr}"
        );
        assert!(!stderr.contains("--force-limits"));
        let local = run(&[path]);
        let message = String::from_utf8(local.stderr).unwrap();
        assert!(
            message.contains("NBT_LIMIT_EXCEEDED")
                && message.contains("default safety limit")
                && message.contains("--force-limits"),
            "{message}"
        );

        let forced = run(&["validate", path, "--force-limits"]);
        assert_eq!(forced.status.code(), Some(2));
        let stderr = String::from_utf8(forced.stderr).unwrap();
        assert!(stderr.contains("TRUNCATED_INPUT"), "{stderr}");
    }
}

#[test]
fn force_limits_accepts_many_regions_without_changing_the_default_cap() {
    let regions: Vec<_> = (0..4097)
        .map(|x| region(&x.to_string(), [x, 0, 0], [1; 3], None, &[0]))
        .collect();
    for (count, force, accepted) in [
        (1024, false, true),
        (1025, false, false),
        (3126, true, true),
        (4097, true, true),
    ] {
        let meta = metadata("regions", [count, 1, 1], count, i64::from(count), 0);
        let fixture = write_fixture(&litematic(7, None, 3700, &meta, &regions[..count as usize]));
        let mut args = vec!["validate", fixture.path().to_str().unwrap()];
        if force {
            args.push("--force-limits");
        }
        let output = run(&args);
        let stderr = String::from_utf8(output.stderr).unwrap();
        if accepted {
            assert!(output.status.success(), "{stderr}");
        } else {
            assert_eq!(output.status.code(), Some(2));
            assert!(stderr.contains("RESOURCE_LIMIT: region count"), "{stderr}");
        }
    }
}

#[test]
fn invalid_file_exits_with_input_error() {
    let file = write_fixture(&[0, 1, 2]);
    let path = file.path().to_str().unwrap();
    let output = run(&["validate", path]);

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("INVALID_NBT"));
}

#[test]
fn missing_file_exits_with_input_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.litematic");
    let output = run(&["validate", path.to_str().unwrap()]);

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("IO_ERROR"));
}

#[test]
fn force_limits_prints_a_warning() {
    let fixture = write_fixture(&basic_fixture());
    let path = fixture.path().to_str().unwrap();

    let forced = run(&["mesh", path, "--json", "--force-limits"]);
    assert!(forced.status.success());
    let stderr = String::from_utf8(forced.stderr).unwrap();
    assert!(
        stderr.contains("warning: resource limits are disabled"),
        "{stderr}"
    );
    let stats: MeshStatistics = serde_json::from_slice(&forced.stdout).unwrap();
    assert!(stats.quads > 0);

    let default = run(&["mesh", path, "--json"]);
    assert!(default.status.success());
    assert!(
        default.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&default.stderr)
    );
}
