mod support;

use std::process::Command;
use support::*;

fn fixture() -> tempfile::NamedTempFile {
    let region = region_with_palette(
        "main",
        [0; 3],
        [2, 1, 1],
        None,
        &[
            palette_entry("minecraft:stone"),
            palette_entry("minecraft:glass"),
        ],
        &[4],
    );
    write_fixture(&litematic(
        7,
        None,
        3700,
        &metadata("prepare-timing", [2, 1, 1], 1, 2, 2),
        &[region],
    ))
}

#[test]
fn optional_timings_do_not_change_json_or_png() {
    let input = fixture();
    let dir = tempfile::tempdir().unwrap();
    let mut reference = None;
    for enabled in [false, true] {
        let output = dir.path().join(format!("{enabled}.png"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_blockscope"));
        command.args([
            "render",
            input.path().to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--backend",
            "cpu",
            "--stream-mesh",
            "on",
            "--width",
            "96",
            "--height",
            "96",
            "--supersample",
            "1",
            "--threads",
            "2",
            "--json",
            "--color",
            "never",
        ]);
        command.env_remove("BLOCKSCOPE_STREAM_TIMING");
        if enabled {
            command.env("BLOCKSCOPE_STREAM_TIMING", "1");
        }
        let result = command.output().unwrap();
        assert!(result.status.success(), "{:?}", result);
        let json: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        let png = std::fs::read(output).unwrap();
        if let Some((expected_json, expected_png)) = &reference {
            assert_eq!(expected_json, &json);
            assert_eq!(expected_png, &png);
        } else {
            reference = Some((json, png));
        }
        let stderr = String::from_utf8(result.stderr).unwrap();
        if enabled {
            for phase in [
                "selection",
                "material_open",
                "snapshot",
                "bounds",
                "backend_selection",
                "scene_prepare",
                "renderer_init",
            ] {
                let prefix = format!("prepare timing: {phase} ");
                let value = stderr
                    .lines()
                    .find_map(|line| line.strip_prefix(&prefix))
                    .unwrap_or_else(|| panic!("missing {phase}: {stderr}"));
                let seconds: f64 = value.strip_suffix(" s").unwrap().parse().unwrap();
                assert!(seconds.is_finite() && seconds >= 0.0);
            }
        } else {
            assert!(!stderr.contains("prepare timing:"));
            assert!(!stderr.contains("stream timing:"));
        }
    }
}

#[test]
fn failed_material_open_reports_its_phase_without_replacing_output() {
    let input = fixture();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("keep.png");
    std::fs::write(&output, b"existing output").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_blockscope"))
        .args([
            "render",
            input.path().to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--backend",
            "cpu",
            "--client-jar",
            dir.path().join("missing.jar").to_str().unwrap(),
            "--width",
            "96",
            "--height",
            "96",
            "--supersample",
            "1",
            "--color",
            "never",
        ])
        .env("BLOCKSCOPE_STREAM_TIMING", "1")
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(std::fs::read(output).unwrap(), b"existing output");
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(stderr.contains("prepare timing: material_open "));
    assert!(!stderr.contains("prepare timing: snapshot "));
}
