mod support;

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use support::*;

fn banner_fixture() -> tempfile::NamedTempFile {
    let region = region_with_palette(
        "banner",
        [0; 3],
        [1; 3],
        None,
        &[palette_entry("minecraft:white_banner")],
        &[0],
    );
    write_fixture(&litematic(
        7,
        None,
        3700,
        &metadata("base-banner", [1; 3], 1, 1, 1),
        &[region],
    ))
}

#[test]
fn a_banner_without_nbt_keeps_prepared_bounds_in_default_and_forced_cli_streaming() {
    let input = banner_fixture();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("banner.png");
    let mut reference = None;
    for extra in [
        &[][..],
        &["--stream-mesh", "off"][..],
        &["--stream-mesh", "on"][..],
        &["--auto-policy", "cost", "--pixel-budget-mib", "1"][..],
    ] {
        let mut args = vec![
            "render",
            input.path().to_str().unwrap(),
            "--backend",
            "auto",
            "--width",
            "128",
            "--height",
            "128",
            "--supersample",
            "1",
            "--output",
            output.to_str().unwrap(),
            "--json",
            "--no-entities",
            "--no-block-entity-details",
        ];
        args.extend_from_slice(extra);
        let result = run(&args);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert!(
            report["renderReport"]["renderBounds"]["maxExclusive"][1]
                .as_i64()
                .unwrap()
                > 1,
            "base banner must extend the one-cell bounds even with both content layers disabled: {report}"
        );
        assert_eq!(report["renderReport"]["entities"]["quads"], 0);
        let png = std::fs::read(&output).unwrap();
        if let Some(reference) = &reference {
            assert_eq!(
                reference, &png,
                "streaming selection changed base model framing: {extra:?}"
            );
        } else {
            reference = Some(png);
        }
    }
}

#[test]
fn dda_fits_the_same_bare_banner_bounds_as_prepared_cpu_rendering() {
    let input = banner_fixture();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("bounds.png");
    let mut reference = None;
    for backend in ["cpu", "dda"] {
        let result = run(&[
            "render",
            input.path().to_str().unwrap(),
            "--backend",
            backend,
            "--width",
            "128",
            "--height",
            "128",
            "--supersample",
            "1",
            "--output",
            output.to_str().unwrap(),
            "--json",
            "--no-entities",
            "--no-block-entity-details",
        ]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        let bounds = &report["renderReport"]["renderBounds"];
        assert!(bounds["maxExclusive"][1].as_i64().unwrap() > 1, "{report}");
        if let Some(reference) = &reference {
            assert_eq!(
                reference, bounds,
                "DDA must union base geometry, not only supplemental pages"
            );
        } else {
            reference = Some(bounds.clone());
        }
        let mut reader = png::Decoder::new(BufReader::new(std::fs::File::open(&output).unwrap()))
            .read_info()
            .unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut rgba).unwrap();
        let mut visible = 0;
        for (index, pixel) in rgba[..frame.buffer_size()]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            if pixel[3] != 0 {
                visible += 1;
                let (x, y) = (index % 128, index / 128);
                assert!(
                    x > 0 && x < 127 && y > 0 && y < 127,
                    "{backend} clips the base banner"
                );
            }
        }
        assert!(visible > 0, "{backend} dropped the base model");
    }
}

#[test]
fn serve_rejects_base_overhang_streams_even_when_both_content_layers_are_disabled() {
    let input = banner_fixture();
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_blockscope"))
        .arg("serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let hello: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(hello["protocolVersion"], 5);
    for mode in ["off", "on", "auto"] {
        writeln!(
            stdin,
            "{}",
            json!({
                "type":"render", "id":"banner", "input":{"path":input.path()},
                "width":64,"height":64,"supersample":1,"backend":"cpu","streamMesh":mode,
                "includeEntities":false,"includeBlockEntityDetails":false,"outputDir":dir.path(),
            })
        )
        .unwrap();
        stdin.flush().unwrap();
        let result: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        if mode == "off" {
            assert_eq!(result["ok"], true, "{result}");
            assert!(
                result["renderReport"]["renderBounds"]["maxExclusive"][1]
                    .as_i64()
                    .unwrap()
                    > 1
            );
        } else {
            assert_eq!(result["ok"], false, "{result}");
            assert_eq!(result["error"]["code"], "STREAM_MESH_UNSUPPORTED");
        }
    }
    writeln!(stdin, "{}", json!({"type":"shutdown"})).unwrap();
    stdin.flush().unwrap();
    let bye: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(bye["type"], "bye");
    assert!(child.wait().unwrap().success());
}
