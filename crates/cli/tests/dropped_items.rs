mod support;

use std::env;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::Path;
use std::process::Output;
use support::*;

fn dropped_item_fixture(position: [f64; 3], modern: bool) -> Vec<u8> {
    let mut stack = string("id", "minecraft:apple");
    if modern {
        stack.extend(int("count", 17));
        stack.extend(compound("components", &int("minecraft:damage", 0)));
    } else {
        stack.extend(named(1, "Count", &[17]));
        stack.extend(compound("tag", &int("Damage", 0)));
    }

    let mut item = string("id", "minecraft:item");
    item.extend(double_list("Pos", &position));
    item.extend(float_list("Rotation", &[0.0, 0.0]));
    item.extend(compound("Item", &stack));
    let lists = RegionLists {
        entities: vec![compound_payload(&item)],
        ..RegionLists::default()
    };
    let region = region_with_palette_and_lists(
        "drops",
        [0, 0, 0],
        [1, 1, 1],
        None,
        &[palette_entry("minecraft:air")],
        &[0],
        &lists,
    );
    litematic(
        7,
        None,
        if modern { 3953 } else { 3700 },
        &metadata("synthetic-dropped-items", [1, 1, 1], 1, 1, 0),
        &[region],
    )
}

fn write_item_pack(root: &Path) {
    let assets = root.join("assets/minecraft");
    fs::create_dir_all(assets.join("models/item")).unwrap();
    fs::create_dir_all(assets.join("items")).unwrap();
    fs::create_dir_all(assets.join("textures/item")).unwrap();
    fs::write(
        assets.join("models/item/generated.json"),
        r#"{"parent":"builtin/generated"}"#,
    )
    .unwrap();
    fs::write(
        assets.join("models/item/apple.json"),
        r#"{
            "parent":"item/generated",
            "textures":{"layer0":"item/cli_test_drop"},
            "display":{"ground":{"scale":[0.5,0.5,0.5]}}
        }"#,
    )
    .unwrap();
    fs::write(
        assets.join("items/apple.json"),
        r#"{"model":{"type":"minecraft:model","model":"minecraft:item/apple"}}"#,
    )
    .unwrap();

    // This deliberately artificial two-color texture is not a Minecraft asset.
    let pixels: Vec<u8> = (0..16 * 16)
        .flat_map(|index| {
            if index % 16 < 8 {
                [16, 224, 32, 255]
            } else {
                [16, 32, 224, 255]
            }
        })
        .collect();
    let file = File::create(assets.join("textures/item/cli_test_drop.png")).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(file), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
}

fn render_drop(input: &Path, pack: &Path, output: &Path) -> Output {
    run(&[
        "render",
        input.to_str().unwrap(),
        "--assets",
        pack.to_str().unwrap(),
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
        "--lighting",
        "flat-v1",
        "--background",
        "transparent",
    ])
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "dropped-item render failed ({}):\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

fn assert_textured_drop(path: &Path) {
    let decoder = png::Decoder::new(BufReader::new(File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (128, 128));
    assert_eq!(info.color_type, png::ColorType::Rgba);

    let mut green = 0;
    let mut blue = 0;
    let mut visible = 0;
    let mut magenta = 0;
    for (index, pixel) in pixels[..info.buffer_size()]
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
    {
        if pixel[3] == 0 {
            continue;
        }
        visible += 1;
        let [red, g, b] = [pixel[0] as u16, pixel[1] as u16, pixel[2] as u16];
        green += usize::from(g > 2 * red && g > 2 * b);
        blue += usize::from(b > 2 * red && b > 2 * g);
        magenta += usize::from(red > 2 * g && b > 2 * g);

        let (x, y) = (index % 128, index / 128);
        assert!(
            x > 0 && x < 127 && y > 0 && y < 127,
            "dropped item is clipped at the image boundary ({x}, {y})"
        );
    }
    assert!(
        visible > 0,
        "the air-only region must still render its drop"
    );
    assert!(
        green > 0,
        "the item's synthetic green texels must be visible"
    );
    assert!(blue > 0, "the item's synthetic blue texels must be visible");
    assert_eq!(
        magenta, 0,
        "the drop must not use a missing-texture fallback"
    );
}

#[test]
fn materials_reports_actual_dropped_item_texture_usage_and_content_filtering() {
    let pack = tempfile::tempdir().unwrap();
    write_item_pack(pack.path());
    let fixture = write_fixture(&dropped_item_fixture([0.5, 0.0, 0.5], true));
    for include in [true, false] {
        let mut args = vec![
            "materials",
            fixture.path().to_str().unwrap(),
            "--assets",
            pack.path().to_str().unwrap(),
            "--json",
        ];
        if !include {
            args.push("--no-entities");
        }
        let output = run(&args);
        assert_success(&output);
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            report["renderReport"]["entities"]["entities"],
            u64::from(include)
        );
        assert_eq!(
            report["renderMaterials"]["texturedQuads"].as_u64().unwrap() > 0,
            include,
            "coverage must describe the final, enabled geometry: {report}"
        );
        assert_eq!(report["renderReport"]["backendUsed"], "none");
    }
}

#[test]
fn materials_and_dda_preserve_missing_item_resource_diagnostics() {
    let pack = tempfile::tempdir().unwrap();
    write_item_pack(pack.path());
    fs::remove_file(pack.path().join("assets/minecraft/models/item/apple.json")).unwrap();
    let fixture = write_fixture(&dropped_item_fixture([0.5, 0.0, 0.5], true));
    let image = pack.path().join("missing-item.png");
    for command in ["materials", "render"] {
        let mut args = vec![
            command,
            fixture.path().to_str().unwrap(),
            "--assets",
            pack.path().to_str().unwrap(),
            "--json",
        ];
        if command == "render" {
            args.extend([
                "--backend",
                "dda",
                "--width",
                "64",
                "--height",
                "64",
                "--supersample",
                "1",
                "--output",
                image.to_str().unwrap(),
            ]);
        }
        let output = run(&args);
        assert_success(&output);
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(
            report["renderReport"]["resources"]["items"]["missingModels"]
                .as_u64()
                .unwrap()
                > 0,
            "{command} must retain preparation failures in the report: {report}"
        );
    }
}

#[test]
fn modern_and_legacy_dropped_items_render_textured_and_deterministic_pngs() {
    let pack = tempfile::tempdir().unwrap();
    write_item_pack(pack.path());
    let outputs = tempfile::tempdir().unwrap();

    for modern in [false, true] {
        let fixture = write_fixture(&dropped_item_fixture([0.5, 0.0, 0.5], modern));
        let first_path = outputs.path().join(format!("drop-{modern}-first.png"));
        let second_path = outputs.path().join(format!("drop-{modern}-second.png"));
        let first = render_drop(fixture.path(), pack.path(), &first_path);
        assert_success(&first);
        assert_textured_drop(&first_path);
        let second = render_drop(fixture.path(), pack.path(), &second_path);
        assert_success(&second);
        assert_eq!(
            fs::read(&first_path).unwrap(),
            fs::read(&second_path).unwrap(),
            "static dropped items must have deterministic PNG bytes (modern={modern})"
        );
    }
}

#[test]
#[ignore = "requires BLOCKSCOPE_STRESS_LITEMATIC and MINECRAFT_CLIENT_JAR"]
fn real_10mb_stress_fixture_exceeds_default_entity_quads_and_renders_items() {
    let fixture = env::var_os("BLOCKSCOPE_STRESS_LITEMATIC")
        .expect("BLOCKSCOPE_STRESS_LITEMATIC must point to the 10 MB drop fixture");
    let jar = env::var_os("MINECRAFT_CLIENT_JAR")
        .expect("MINECRAFT_CLIENT_JAR must point to a client jar");
    let outputs = tempfile::tempdir().unwrap();
    let output_path = outputs.path().join("drop-stress.png");

    let output = run(&[
        "render",
        fixture.to_str().unwrap(),
        "--force-limits",
        "--client-jar",
        jar.to_str().unwrap(),
        "--output",
        output_path.to_str().unwrap(),
        "--width",
        "1024",
        "--height",
        "1024",
        "--supersample",
        "1",
        "--backend",
        "cpu",
        "--lighting",
        "flat-v1",
        "--json",
    ]);
    assert_success(&output);

    let stats: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("render --json must emit a JSON object");
    let triangles = stats["triangles"].as_u64().expect("triangle count");
    assert!(
        triangles > 5_000_000,
        "stress fixture should exceed the default entity quad limit, got {triangles} triangles"
    );
    assert!(fs::metadata(&output_path).unwrap().len() > 100_000);

    let decoder = png::Decoder::new(BufReader::new(File::open(&output_path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (1024, 1024));

    let mut visible = 0;
    let mut red = 0;
    let mut yellow = 0;
    let mut green = 0;
    let mut magenta = 0;
    for pixel in pixels[..info.buffer_size()].as_chunks::<4>().0 {
        if pixel[3] == 0 {
            continue;
        }
        visible += 1;
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]];
        red += usize::from(r > 120 && g < 80 && b < 80);
        yellow += usize::from(r > 150 && g > 120 && b < 80);
        green += usize::from(g > 100 && b > 100 && r < 100);
        magenta += usize::from(r > 180 && b > 180 && g < 80);
    }
    assert!(visible > 10_000, "the stress render must not be blank");
    assert!(red > 500, "apple/redstone textures must be visible");
    assert!(yellow > 200, "gold texture must be visible");
    assert!(green > 200, "diamond/emerald textures must be visible");
    assert_eq!(
        magenta, 0,
        "missing item textures must not fall back to magenta"
    );
}

#[test]
fn render_bounds_include_dropped_items_outside_the_air_region() {
    let pack = tempfile::tempdir().unwrap();
    write_item_pack(pack.path());
    let outputs = tempfile::tempdir().unwrap();
    let fixture = write_fixture(&dropped_item_fixture([8.5, 2.0, 0.5], true));
    let output_path = outputs.path().join("outside-region.png");

    let output = render_drop(fixture.path(), pack.path(), &output_path);

    assert_success(&output);
    // Without entity bounds this drop lies well outside the one-block camera fit.
    assert_textured_drop(&output_path);
}
