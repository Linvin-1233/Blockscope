mod support;
use std::fs;
use support::*;

fn with_records(key: &str, entities: bool) -> Vec<u8> {
    let mut data = string("id", "minecraft:sign");
    for a in ["x", "y", "z"] {
        data.extend(int(a, 0));
    }
    data.extend(string(key, ""));
    let r = region_with_palette_and_lists(
        "records",
        [0; 3],
        [1; 3],
        None,
        &[palette_entry("minecraft:oak_sign")],
        &[0],
        &RegionLists {
            tile_entities: vec![compound_payload(&data)],
            entities: if entities {
                vec![entity("minecraft:pig", [0.5, 0., 0.5], [0., 0.])]
            } else {
                vec![]
            },
            ..Default::default()
        },
    );
    litematic(7, None, 3700, &metadata("test", [1; 3], 1, 1, 1), &[r])
}

fn one_cell(block: &str, records: RegionLists) -> Vec<u8> {
    let region = region_with_palette_and_lists(
        "one",
        [0; 3],
        [1; 3],
        None,
        &[palette_entry(block)],
        &[0],
        &records,
    );
    let blocks = i64::from(block != "minecraft:air");
    litematic(
        7,
        None,
        3700,
        &metadata("one", [1; 3], 1, 1, blocks),
        &[region],
    )
}

fn render_dda(bytes: &[u8]) -> (bool, Vec<u8>) {
    let input = write_fixture(bytes);
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("out.png");
    let out = run(&[
        "render",
        input.path().to_str().unwrap(),
        "--backend",
        "dda",
        "--width",
        "64",
        "--height",
        "64",
        "--supersample",
        "1",
        "--json",
        "--output",
        target.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["backendUsed"], "dda");
    let supplemental = report["supplementalGeometry"].as_bool().unwrap();
    (supplemental, fs::read(target).unwrap())
}

#[test]
fn moving_piston_with_empty_base_renders_as_supplemental_geometry() {
    let mut piston = string("id", "minecraft:piston");
    for axis in ["x", "y", "z"] {
        piston.extend(int(axis, 0));
    }
    piston.extend(compound(
        "blockState",
        &string("Name", "minecraft:gold_block"),
    ));
    piston.extend(int("facing", 5));
    piston.extend(named(5, "progress", &1.0_f32.to_be_bytes()));
    piston.extend(named(1, "extending", &[1]));
    piston.extend(named(1, "source", &[0]));
    let records = RegionLists {
        tile_entities: vec![compound_payload(&piston)],
        ..Default::default()
    };
    let (supplemental, moving) = render_dda(&one_cell("minecraft:moving_piston", records));
    assert!(supplemental);
    let (_, empty) = render_dda(&one_cell(
        "minecraft:moving_piston",
        RegionLists::default(),
    ));
    assert_ne!(moving, empty, "the carried block must be visible");
}

#[test]
fn replacement_heads_export_once_and_dda_rejects_without_overwriting_output() {
    let dir = tempfile::tempdir().unwrap();
    let texture = dir.path().join("assets/minecraft/textures/test/head.png");
    fs::create_dir_all(texture.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(std::fs::File::create(&texture).unwrap(), 64, 64);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&[40, 180, 90, 255].repeat(64 * 64))
        .unwrap();
    writer.finish().unwrap();
    let mut head = string("id", "minecraft:skull");
    for axis in ["x", "y", "z"] {
        head.extend(int(axis, 0));
    }
    head.extend(compound(
        "profile",
        &string("texture", "minecraft:test/head"),
    ));
    let input = write_fixture(&one_cell(
        "minecraft:player_head",
        RegionLists {
            tile_entities: vec![compound_payload(&head)],
            ..Default::default()
        },
    ));
    let mesh = run(&[
        "mesh",
        input.path().to_str().unwrap(),
        "--assets",
        dir.path().to_str().unwrap(),
        "--json",
    ]);
    assert!(
        mesh.status.success(),
        "{}",
        String::from_utf8_lossy(&mesh.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&mesh.stdout).unwrap();
    let detail_quads = report["renderReport"]["entities"]["quads"]
        .as_u64()
        .unwrap();
    assert!(detail_quads > 0);
    assert_eq!(
        report["quads"], detail_quads,
        "base head must not duplicate replacement surfaces"
    );
    let output = dir.path().join("preserved.png");
    fs::write(&output, b"preserve").unwrap();
    let mut args = vec![
        "render",
        input.path().to_str().unwrap(),
        "--assets",
        dir.path().to_str().unwrap(),
        "--backend",
        "dda",
        "--width",
        "64",
        "--height",
        "64",
        "--supersample",
        "1",
        "--output",
        output.to_str().unwrap(),
        "--json",
    ];
    let rejected = run(&args);
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("DDA_REPLACEMENT_UNSUPPORTED"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
    assert_eq!(fs::read(&output).unwrap(), b"preserve");
    args.push("--no-block-entity-details");
    let base_only = run(&args);
    assert!(
        base_only.status.success(),
        "{}",
        String::from_utf8_lossy(&base_only.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&base_only.stdout).unwrap();
    assert_eq!(report["supplementalGeometry"], false);
}
#[test]
fn empty_chest_record_does_not_report_supplemental_geometry() {
    let mut chest = string("id", "minecraft:chest");
    for axis in ["x", "y", "z"] {
        chest.extend(int(axis, 0));
    }
    let records = RegionLists {
        tile_entities: vec![compound_payload(&chest)],
        ..Default::default()
    };
    let (plain, reference) = render_dda(&one_cell("minecraft:chest", RegionLists::default()));
    let (retained, actual) = render_dda(&one_cell("minecraft:chest", records));
    assert_eq!(reference, actual);
    assert!(!plain);
    assert!(!retained, "empty chest NBT adds no quads");
}

#[test]
fn visible_entity_needs_supplemental_geometry_and_block_only_rejects_it() {
    use blockscope_render::dda::{DdaError, DdaRenderer};
    use blockscope_render::{RenderBackend, RenderOptions};

    let records = RegionLists {
        entities: vec![entity("minecraft:pig", [0.5, 0., 0.5], [0., 0.])],
        ..Default::default()
    };
    let input = one_cell("minecraft:air", records);
    let scene = blockscope_core::LitematicFile::parse_bytes(
        &input,
        &Default::default(),
        &Default::default(),
    )
    .unwrap()
    .into_scene()
    .unwrap();
    let options = RenderOptions {
        backend: RenderBackend::Cpu,
        ..Default::default()
    };
    assert!(matches!(
        DdaRenderer::new(
            &scene,
            &blockscope_mesh::ColorBlockCatalog::default(),
            None,
            &options,
            Default::default(),
        ),
        Err(DdaError::Unsupported(message)) if message.contains("minecraft:pig")
    ));

    // There are no blocks, so only the pig can contribute visible pixels.
    let (supplemental, png) = render_dda(&input);
    assert!(supplemental);
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut rgba).unwrap();
    assert_eq!(frame.color_type, png::ColorType::Rgba);
    assert!(
        rgba[..frame.buffer_size()]
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] != 0)
    );
}

#[test]
fn complete_scene_retains_records_and_reports_dda() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("out.png");
    fs::write(&target, b"old").unwrap();
    for (key, entity, skip) in [
        ("front_text", false, false),
        ("back_text", false, false),
        ("Text2", false, false),
        ("Text4", false, false),
        ("other", false, false),
        ("Text1", true, false),
        ("Text1", true, true),
    ] {
        let file = write_fixture(&with_records(key, entity));
        let mut args = vec![
            "render",
            file.path().to_str().unwrap(),
            "--backend",
            "dda",
            "--width",
            "64",
            "--height",
            "64",
            "--supersample",
            "1",
            "--json",
            "--output",
            target.to_str().unwrap(),
        ];
        if skip {
            args.push("--ignore-block-entity-nbt");
        }
        let out = run(&args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(report["backendUsed"], "dda");
        assert_eq!(report["ignoredBlockEntityNbt"], skip);
        assert!(fs::read(&target).unwrap().starts_with(b"\x89PNG"));
    }
}
#[test]
fn opt_in_png_reports_real_backend_and_flags() {
    let dir = tempfile::tempdir().unwrap();
    write_material_pack(dir.path());
    let path = dir.path().join("out.png");
    for skipped in [false, true] {
        let file = write_fixture(&if skipped {
            with_records("Text2", false)
        } else {
            basic_fixture()
        });
        let mut args = vec![
            "render",
            file.path().to_str().unwrap(),
            "--width",
            "59",
            "--height",
            "47",
            "--backend",
            "dda",
            "--output",
            path.to_str().unwrap(),
            "--json",
            "--assets",
            dir.path().to_str().unwrap(),
        ];
        if skipped {
            args.push("--ignore-block-entity-nbt");
        }
        let out = run(&args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(fs::read(&path).unwrap().starts_with(b"\x89PNG"));
        let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(j["backendUsed"], "dda");
        assert_eq!(j["bandRows"], 47);
        assert_eq!(j["ignoredBlockEntityNbt"], skipped);
        assert_eq!(j["rays"], 59 * 47 * 4);
        assert!(j["indexBytes"].as_u64().unwrap() > 0);
        if skipped {
            assert!(String::from_utf8_lossy(&out.stderr).contains("sign text"));
        }
    }
}
#[test]
fn invalid_combinations_precede_input_io() {
    for flags in [
        &["--stream-mesh", "off"][..],
        &["--stream-mesh", "on"],
        &["--precision", "fast"],
        &["--views", "12,45"],
        &["--terminal-protocol", "kitty"],
        &["--no-file"],
        &["--greedy-mesh"],
        &["--quantize-mesh"],
    ] {
        let mut args = vec!["render", "missing.litematic", "--backend", "dda"];
        args.extend_from_slice(flags);
        let out = run(&args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2));
        assert!(
            err.contains("INVALID_RENDER_OPTIONS") && err.contains(flags[0]),
            "{err}"
        );
    }
}
