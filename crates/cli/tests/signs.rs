mod support;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::Path;
use support::*;

fn text_side(color: &str, text: &str) -> Vec<u8> {
    let mut values = vec![8];
    values.extend(4i32.to_be_bytes());
    for value in [text, "", "", ""] {
        let json = serde_json::json!({"text":value}).to_string();
        values.extend((json.len() as u16).to_be_bytes());
        values.extend(json.as_bytes());
    }
    let mut data = named(9, "messages", &values);
    data.extend(string("color", color));
    data.extend(named(1, "has_glowing_text", &[1]));
    data
}

fn fixture(text: &str, legacy: bool) -> Vec<u8> {
    sign_fixture(text, legacy.then_some("Text1"))
}

fn sign_fixture(text: &str, legacy_line: Option<&str>) -> Vec<u8> {
    sign_fixture_with_entities(text, legacy_line, Vec::new())
}

fn sign_fixture_with_entities(
    text: &str,
    legacy_line: Option<&str>,
    entities: Vec<Vec<u8>>,
) -> Vec<u8> {
    let mut data = string("id", "minecraft:sign");
    for key in ["x", "y", "z"] {
        data.extend(int(key, 0));
    }
    if let Some(line) = legacy_line {
        data.extend(string(line, &serde_json::json!({"text":text}).to_string()));
        data.extend(string("Color", "red"));
        data.extend(named(1, "GlowingText", &[1]));
    } else {
        data.extend(compound("front_text", &text_side("red", text)));
        data.extend(compound("back_text", &text_side("blue", text)));
    }
    let lists = RegionLists {
        tile_entities: vec![compound_payload(&data)],
        entities,
        ..Default::default()
    };
    let mut sign = string("Name", "minecraft:oak_sign");
    sign.extend(compound("Properties", &string("rotation", "0")));
    let region = region_with_palette_and_lists(
        "sign",
        [0, 0, 0],
        [1, 1, 1],
        None,
        &[compound_payload(&sign)],
        &[0],
        &lists,
    );
    litematic(
        7,
        None,
        3465,
        &metadata("sign", [1, 1, 1], 1, 1, 1),
        &[region],
    )
}

fn png(path: &Path, width: u32, height: u32, color: [u8; 4]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&color.repeat((width * height) as usize))
        .unwrap();
    writer.finish().unwrap();
}

fn pack(path: &Path) {
    let assets = path.join("assets/minecraft");
    png(
        &assets.join("textures/entity/signs/oak.png"),
        64,
        32,
        [140, 100, 50, 255],
    );
    png(
        &assets.join("textures/font/test.png"),
        8,
        8,
        [255, 255, 255, 255],
    );
    fs::create_dir_all(assets.join("font")).unwrap();
    fs::write(assets.join("font/default.json"),r#"{"providers":[{"type":"bitmap","file":"minecraft:font/test.png","ascent":7,"height":8,"chars":["A"]}]}"#).unwrap();
}

fn render(input: &Path, pack: &Path, output: &Path, yaw: &str, extra: &[&str]) -> Vec<u8> {
    let mut args = vec![
        input.to_str().unwrap(),
        "--assets",
        pack.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
        "--width",
        "256",
        "--height",
        "256",
        "--supersample",
        "1",
        "--lighting",
        "flat-v1",
        "--background",
        "transparent",
        "--yaw",
        yaw,
        "--elevation",
        "0",
    ];
    if !extra.contains(&"--backend") {
        args.extend(["--backend", "cpu"]);
    }
    args.extend(extra);
    let result = run(&args);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut reader = png::Decoder::new(BufReader::new(File::open(output).unwrap()))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    pixels.truncate(info.buffer_size());
    pixels
}

fn has_red_glyph(pixels: &[u8]) -> bool {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[0] > 200 && p[1] < 40 && p[2] < 40 && p[3] > 0)
}

#[test]
fn missing_sign_resources_are_summarized_unless_verbose() {
    let file = write_fixture(&fixture("A", false));
    let dir = tempfile::tempdir().unwrap();
    let mut args = vec![
        file.path().to_str().unwrap(),
        "--assets",
        dir.path().to_str().unwrap(),
        "--size",
        "64",
        "--no-file",
    ];
    let result = run(&args);
    assert!(result.status.success());
    let warning = String::from_utf8(result.stderr).unwrap();
    assert_eq!(warning.lines().count(), 1, "{warning}");
    assert!(
        warning.contains("text resource") && warning.contains("--verbose"),
        "{warning}"
    );
    args.push("--verbose");
    let verbose = run(&args);
    assert!(verbose.status.success());
    assert!(String::from_utf8_lossy(&verbose.stderr).contains("ENTITY_MESH_MISSING_TEXT"));
}

#[test]
fn entity_content_flags_are_independent_for_streamed_and_full_meshes() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let input = write_fixture(&sign_fixture_with_entities(
        "A",
        None,
        vec![entity("minecraft:armor_stand", [2.0, 0.0, 0.5], [0.0, 0.0])],
    ));
    for mode in ["auto", "off"] {
        for (entities, details) in [(true, true), (true, false), (false, true), (false, false)] {
            let output = dir.path().join("matrix.png");
            let mut args = vec![
                input.path().to_str().unwrap(),
                "--assets",
                dir.path().to_str().unwrap(),
                "--output",
                output.to_str().unwrap(),
                "--width",
                "128",
                "--height",
                "128",
                "--supersample",
                "1",
                "--backend",
                "cpu",
                "--stream-mesh",
                mode,
                "--yaw",
                "0",
                "--elevation",
                "0",
                "--lighting",
                "flat-v1",
                "--json",
            ];
            if !entities {
                args.push("--no-entities");
            }
            if !details {
                args.push("--no-block-entity-details");
            }
            let result = run(&args);
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let json: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
            let report = &json["renderReport"];
            assert_eq!(report["schemaVersion"], 1);
            assert_eq!(report["content"]["includeEntities"], entities);
            assert_eq!(report["content"]["includeBlockEntityDetails"], details);
            assert_eq!(report["entities"]["entities"], u64::from(entities));
            assert_eq!(report["backendUsed"], "cpu");
            let mut reader = png::Decoder::new(BufReader::new(File::open(&output).unwrap()))
                .read_info()
                .unwrap();
            let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
            let frame = reader.next_frame(&mut pixels).unwrap();
            assert_eq!(
                has_red_glyph(&pixels[..frame.buffer_size()]),
                details,
                "sign text must be independent of ordinary entities: {mode} {entities} {details}"
            );
        }
    }
}

#[test]
fn ignored_block_entity_nbt_is_reported_only_when_details_are_requested() {
    let input = write_fixture(&fixture("A", false));
    for disabled in [false, true] {
        let mut args = vec![
            "mesh",
            input.path().to_str().unwrap(),
            "--json",
            "--ignore-block-entity-nbt",
        ];
        if disabled {
            args.push("--no-block-entity-details");
        }
        let output = run(&args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let omitted: Vec<_> = report["renderReport"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|diagnostic| diagnostic["code"] == "BLOCK_ENTITY_NBT_IGNORED")
            .collect();
        assert_eq!(omitted.len(), usize::from(!disabled));
    }
}

#[test]
fn later_legacy_lines_survive_auto_cpu_and_default_bands() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let output = dir.path().join("sign.png");
    for line in ["Text2", "Text3", "Text4"] {
        let file = write_fixture(&sign_fixture("A", Some(line)));
        let draw = |args: &[&str]| render(file.path(), dir.path(), &output, "0", args);
        let full = draw(&["--stream-mesh", "off"]);
        assert!(has_red_glyph(&full), "missing {line} in full mesh");
        for args in [
            ["--backend", "auto"],
            ["--backend", "cpu"],
            ["--band-rows", "7"],
        ] {
            assert!(draw(&args) == full, "{line} differs for {args:?}");
        }
        if line == "Text2" {
            let band = draw(&["--stream-mesh", "off", "--band-rows", "7"]);
            assert_eq!(full, band);
            assert!(!has_red_glyph(&draw(&["--ignore-block-entity-nbt"])));
        }
    }
}

#[test]
fn candidate_bands_preserve_glyphs_with_only_a_later_legacy_line() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let reference = dir.path().join("full.png");
    let candidate = dir.path().join("candidate.png");
    for line in ["Text2", "Text3", "Text4"] {
        let input = write_fixture(&sign_fixture("A", Some(line)));
        let full = render(
            input.path(),
            dir.path(),
            &reference,
            "0",
            &["--stream-mesh", "off"],
        );
        let actual = render(
            input.path(),
            dir.path(),
            &candidate,
            "0",
            &[
                "--backend",
                "auto",
                "--auto-policy",
                "cost",
                "--pixel-budget-mib",
                "1",
            ],
        );
        assert!(has_red_glyph(&full));
        assert_eq!(actual, full);
        assert_eq!(fs::read(&candidate).unwrap(), fs::read(&reference).unwrap());
    }
}

#[test]
fn sign_front_back_and_legacy_text_survive_default_cli_rendering() {
    let temp = tempfile::tempdir().unwrap();
    pack(temp.path());
    for legacy in [false, true] {
        let sign = write_fixture(&fixture("A", legacy));
        let front = render(
            sign.path(),
            temp.path(),
            &temp.path().join("front.png"),
            "0",
            &[],
        );
        assert!(
            has_red_glyph(&front),
            "missing red front text, legacy={legacy}"
        );
        let banded = render(
            sign.path(),
            temp.path(),
            &temp.path().join("band.png"),
            "0",
            &["--band-rows", "7"],
        );
        assert_eq!(front, banded);
        if !legacy {
            let back = render(
                sign.path(),
                temp.path(),
                &temp.path().join("back.png"),
                "180",
                &[],
            );
            let band_back = render(
                sign.path(),
                temp.path(),
                &temp.path().join("back-band.png"),
                "180",
                &["--band-rows", "7"],
            );
            assert_eq!(band_back, back);
            assert!(
                back.as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[2] > 200 && p[0] < 40 && p[1] < 40 && p[3] > 0),
                "missing blue back text"
            );
        }
    }
}

#[test]
fn explicit_nbt_skip_removes_sign_text_and_long_lines_do_not_wrap_onto_the_board() {
    let temp = tempfile::tempdir().unwrap();
    pack(temp.path());
    let short = write_fixture(&fixture(&"A".repeat(10), false));
    let long = write_fixture(&fixture(&"A".repeat(100), false));
    let a = render(
        short.path(),
        temp.path(),
        &temp.path().join("short.png"),
        "0",
        &[],
    );
    let b = render(
        long.path(),
        temp.path(),
        &temp.path().join("long.png"),
        "0",
        &[],
    );
    assert_eq!(
        a, b,
        "only the first 90-pixel fragment of a saved line may render"
    );
    let forced_stream = render(
        short.path(),
        temp.path(),
        &temp.path().join("stream.png"),
        "0",
        &["--stream-mesh", "on"],
    );
    assert_eq!(
        a, forced_stream,
        "CLI streaming must preserve sign text through its full-mesh fallback"
    );
    let skipped = render(
        short.path(),
        temp.path(),
        &temp.path().join("skip.png"),
        "0",
        &["--ignore-block-entity-nbt"],
    );
    assert!(!has_red_glyph(&skipped));
}

#[test]
fn serve_streams_sign_text_and_respects_the_details_flag() {
    use std::io::{BufRead, Write};
    use std::process::{Command, Stdio};
    let temp = tempfile::tempdir().unwrap();
    pack(temp.path());
    let sign = write_fixture(&fixture("A", false));
    let later_line = write_fixture(&sign_fixture("A", Some("Text4")));
    let mut child = Command::new(env!("CARGO_BIN_EXE_blockscope"))
        .args(["serve", "--assets", temp.path().to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let hello: serde_json::Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(hello["type"], "hello");
    let mut reference = None;
    for (id, mode, input) in [
        ("off", "off", &sign),
        ("on", "on", &sign),
        ("late", "auto", &later_line),
        ("disabled", "on", &sign),
    ] {
        writeln!(
            stdin,
            "{}",
            serde_json::json!({"type":"render","id":id,"input":{"path":input.path()},
            "views":[0],"elevation":0,"width":256,"height":256,"supersample":1,"backend":"cpu",
            "lighting":"flat-v1","background":"transparent","streamMesh":mode,
            "includeBlockEntityDetails":id != "disabled","outputDir":temp.path().join(id)})
        )
        .unwrap();
        stdin.flush().unwrap();
        let response: serde_json::Value =
            serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(response["ok"], true, "{response}");
        let file = File::open(response["outputs"][0]["path"].as_str().unwrap()).unwrap();
        let mut reader = png::Decoder::new(BufReader::new(file)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(has_red_glyph(&pixels), id != "disabled");
        if id == "off" {
            reference = Some(pixels);
        } else if id == "on" {
            assert!(
                response["timings"]["meshMs"].as_f64().unwrap() > 0.0,
                "{response}"
            );
            assert_eq!(&pixels, reference.as_ref().unwrap());
        }
    }
    writeln!(stdin, "{{\"type\":\"shutdown\"}}").unwrap();
    stdin.flush().unwrap();
    assert!(lines.next().unwrap().unwrap().contains("bye"));
    assert!(child.wait().unwrap().success());
}

#[test]
fn full_mesh_renders_legacy_and_modern_sign_glyphs() {
    for legacy in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        pack(temp.path());
        let sign = write_fixture(&fixture("A", legacy));
        let output = temp.path().join("full.png");
        let result = run(&[
            sign.path().to_str().unwrap(),
            "--backend",
            "cpu",
            "--stream-mesh",
            "off",
            "--assets",
            temp.path().to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--width",
            "256",
            "--height",
            "256",
            "--supersample",
            "1",
            "--yaw",
            "0",
            "--elevation",
            "0",
            "--lighting",
            "flat-v1",
            "--json",
        ]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let stats: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(stats["backendUsed"], "cpu");
        assert!(stats["renderReport"]["entities"]["quads"].as_u64().unwrap() > 0);
        let mut reader = png::Decoder::new(BufReader::new(File::open(output).unwrap()))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert!(
            pixels[..info.buffer_size()]
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] > 200 && p[1] < 40 && p[2] < 40 && p[3] > 0),
            "glyph missing"
        );
    }
}
