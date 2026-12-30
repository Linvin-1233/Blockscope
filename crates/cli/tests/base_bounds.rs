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
    for (backend, extra) in [
        ("auto", &[][..]),
        ("auto", &["--stream-mesh", "off"][..]),
        ("auto", &["--stream-mesh", "on"][..]),
        (
            "auto",
            &["--auto-policy", "cost", "--pixel-budget-mib", "1"][..],
        ),
        ("cpu", &["--band-rows", "16"][..]),
    ] {
        let mut args = vec![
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
fn serve_streams_base_overhang_with_both_content_layers_disabled() {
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
    assert_eq!(hello["protocolVersion"], 6);
    let mut reference = None;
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
        assert_eq!(result["ok"], true, "{mode}: {result}");
        let report = &result["renderReport"];
        let bounds = &report["renderBounds"];
        assert!(
            bounds["maxExclusive"][1].as_i64().unwrap() > 1,
            "{mode}: {result}"
        );
        assert_eq!(report["backendUsed"], "cpu");
        assert_eq!(report["content"]["includeEntities"], false);
        assert_eq!(report["content"]["includeBlockEntityDetails"], false);
        assert_eq!(report["entities"]["entities"], 0);
        assert_eq!(report["entities"]["quads"], 0);
        assert_eq!(result["outputs"][0]["kind"], "image");
        let png = std::fs::read(result["outputs"][0]["path"].as_str().unwrap()).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        if let Some((expected_bounds, expected_png)) = &reference {
            assert_eq!(bounds, expected_bounds, "{mode}: service changed framing");
            assert_eq!(&png, expected_png, "{mode}: service changed PNG bytes");
        } else {
            reference = Some((bounds.clone(), png));
        }
    }
    writeln!(stdin, "{}", json!({"type":"shutdown"})).unwrap();
    stdin.flush().unwrap();
    let bye: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(bye["type"], "bye");
    assert!(child.wait().unwrap().success());
}

#[test]
fn cost_selector_streams_bare_sign_and_banner_with_full_mesh_framing() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("cost.png");
    for block in ["minecraft:oak_sign", "minecraft:white_banner"] {
        let region =
            region_with_palette("bare", [0; 3], [1; 3], None, &[palette_entry(block)], &[0]);
        let input = write_fixture(&litematic(
            7,
            None,
            3700,
            &metadata("bare-cost", [1; 3], 1, 1, 1),
            &[region],
        ));
        let mut reference = None;
        for cost in [false, true] {
            let mut args = vec![
                "render",
                input.path().to_str().unwrap(),
                "--backend",
                "auto",
                "--width",
                "64",
                "--height",
                "64",
                "--supersample",
                "1",
                "--output",
                output.to_str().unwrap(),
                "--json",
                "--no-entities",
                "--no-block-entity-details",
            ];
            if cost {
                args.extend(["--auto-policy", "cost", "--pixel-budget-mib", "1"]);
            } else {
                args.extend(["--stream-mesh", "off"]);
            }
            let result = run(&args);
            assert!(
                result.status.success(),
                "{block}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            let report: Value = serde_json::from_slice(&result.stdout).unwrap();
            let bounds = &report["renderReport"]["renderBounds"];
            assert!(
                bounds["maxExclusive"][1].as_i64().unwrap() > 1,
                "{block}: {report}"
            );
            assert_eq!(report["renderReport"]["entities"]["quads"], 0);
            let png = std::fs::read(&output).unwrap();
            if let Some((expected_bounds, expected_png)) = &reference {
                assert_eq!(bounds, expected_bounds, "{block}: cost changed bounds");
                assert_eq!(&png, expected_png, "{block}: cost changed PNG bytes");
            } else {
                reference = Some((bounds.clone(), png));
            }
            if cost {
                let stderr = String::from_utf8_lossy(&result.stderr);
                let mut decisions = stderr
                    .lines()
                    .filter_map(|line| line.strip_prefix("auto-decision "));
                let decision: Value =
                    serde_json::from_str(decisions.next().expect("cost decision")).unwrap();
                assert!(decisions.next().is_none());
                assert_eq!(decision["mesh"], "streamed", "{block}: {decision}");
                assert_eq!(report["renderReport"]["backendUsed"], "cpu");
            }
        }
    }
}

#[test]
fn streamed_pack_bounds_use_resolved_visible_blocks_not_overhang_palette_entries() {
    let dir = tempfile::tempdir().unwrap();
    let pack = dir.path().join("pack");
    write_material_pack(&pack);
    let assets = pack.join("assets/minecraft");
    std::fs::write(
        assets.join("blockstates/white_banner.json"),
        json!({"variants":{"":{"model":"block/overhang"}}}).to_string(),
    )
    .unwrap();
    let faces = ["down", "up", "north", "south", "west", "east"]
        .into_iter()
        .map(|face| (face.to_owned(), json!({"texture":"#all"})))
        .collect::<serde_json::Map<String, Value>>();
    std::fs::write(
        assets.join("models/block/overhang.json"),
        json!({
            "textures":{"all":"block/test_texture"},
            "elements":[{
                "from":[-8,-16,-4], "to":[24,48,20], "faces":faces,
            }],
        })
        .to_string(),
    )
    .unwrap();

    let origin = [-17, -1, 15];
    let palette = [
        palette_entry("minecraft:stone"),
        palette_entry("minecraft:white_banner"),
    ];
    let output = dir.path().join("pack-bounds.png");
    for case in [
        "resolved-override",
        "unused-overhang",
        "later-air",
        "rotated",
    ] {
        let mut regions = vec![region_with_palette(
            "base",
            origin,
            [1; 3],
            None,
            &palette,
            &[i64::from(case != "unused-overhang")],
        )];
        let (enclosing, volume, blocks, expected_bounds) = if case == "later-air" {
            regions.push(region_with_palette(
                "survivor",
                [16, 0, 16],
                [1; 3],
                None,
                &[palette_entry("minecraft:stone")],
                &[0],
            ));
            regions.push(region_with_palette(
                "erase",
                origin,
                [1; 3],
                None,
                &[palette_entry("minecraft:air")],
                &[0],
            ));
            (
                [34, 2, 2],
                3,
                2,
                json!({"min":[-17,-1,15],"maxExclusive":[17,1,17]}),
            )
        } else if case == "rotated" {
            // After rotation the model reaches 1.5 cells beyond both X faces.
            // Air erases the first cell, but the second still crosses the edge.
            std::fs::write(
                assets.join("blockstates/white_banner.json"),
                json!({"variants":{"":{"model":"block/overhang","y":90}}}).to_string(),
            )
            .unwrap();
            std::fs::write(
                assets.join("models/block/overhang.json"),
                json!({
                    "textures":{"all":"block/test_texture"},
                    "elements":[{"from":[2,2,-24], "to":[14,14,40], "faces":faces}],
                })
                .to_string(),
            )
            .unwrap();
            let mut cells = [0i64; 2];
            for index in [28, 29, 34] {
                cells[index / 32] |= 1 << (2 * (index % 32));
            }
            regions = vec![
                region_with_palette(
                    "base",
                    origin,
                    [7, 3, 3],
                    None,
                    &[
                        palette_entry("minecraft:air"),
                        palette_entry("minecraft:white_banner"),
                    ],
                    &cells,
                ),
                region_with_palette(
                    "erase",
                    [-17, 0, 16],
                    [1; 3],
                    None,
                    &[palette_entry("minecraft:air")],
                    &[0],
                ),
            ];
            (
                [7, 3, 3],
                64,
                3,
                json!({"min":[-18,-1,15],"maxExclusive":[-8,2,18]}),
            )
        } else if case == "unused-overhang" {
            (
                [1; 3],
                1,
                1,
                json!({"min":[-17,-1,15],"maxExclusive":[-16,0,16]}),
            )
        } else {
            (
                [1; 3],
                1,
                1,
                json!({"min":[-18,-2,14],"maxExclusive":[-15,2,17]}),
            )
        };
        let input = write_fixture(&litematic(
            7,
            None,
            3700,
            &metadata(
                "resolved-bounds",
                enclosing,
                regions.len() as i32,
                volume,
                blocks,
            ),
            &regions,
        ));
        for options in [&[][..], &["--greedy-mesh", "--quantize-mesh"][..]] {
            let mut reference = None;
            for mode in ["off", "on", "auto"] {
                let mut args = vec![
                    "render",
                    input.path().to_str().unwrap(),
                    "--assets",
                    pack.to_str().unwrap(),
                    "--background",
                    "transparent",
                    "--backend",
                    "cpu",
                    "--width",
                    "64",
                    "--height",
                    "64",
                    "--supersample",
                    "1",
                    "--output",
                    output.to_str().unwrap(),
                    "--json",
                    "--no-entities",
                    "--no-block-entity-details",
                    "--stream-mesh",
                    mode,
                ];
                args.extend_from_slice(options);
                let result = run(&args);
                assert!(
                    result.status.success(),
                    "{case} {mode} {options:?}: {}",
                    String::from_utf8_lossy(&result.stderr)
                );
                let report: Value = serde_json::from_slice(&result.stdout).unwrap();
                let bounds = &report["renderReport"]["renderBounds"];
                assert_eq!(
                    bounds, &expected_bounds,
                    "{case} {mode} {options:?}: {report}"
                );
                let png = std::fs::read(&output).unwrap();
                {
                    let mut reader = png::Decoder::new(std::io::Cursor::new(png.as_slice()))
                        .read_info()
                        .unwrap();
                    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
                    let frame = reader.next_frame(&mut pixels).unwrap();
                    assert!(
                        pixels[..frame.buffer_size()]
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .any(|pixel| pixel[3] != 0),
                        "{case} {mode}: dropped visible geometry"
                    );
                }
                if let Some((expected_report_bounds, expected_png)) = &reference {
                    assert_eq!(bounds, expected_report_bounds, "{case} {mode} {options:?}");
                    assert_eq!(&png, expected_png, "{case} {mode} {options:?}");
                } else {
                    reference = Some((bounds.clone(), png));
                }
            }
        }
    }
}
