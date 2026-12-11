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

#[test]
fn rejects_unsupported_content_without_replacing_the_target() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("out.png");
    fs::write(&target, b"old").unwrap();
    for (key, entity, skip, reason) in [
        ("front_text", false, false, "sign_text"),
        ("back_text", false, false, "sign_text"),
        ("Text2", false, false, "sign_text"),
        ("Text4", false, false, "sign_text"),
        ("other", false, false, "block_entity"),
        ("Text1", true, false, "entity"),
        ("Text1", true, true, "entity"),
    ] {
        let file = write_fixture(&with_records(key, entity));
        let mut args = vec![
            "render",
            file.path().to_str().unwrap(),
            "--backend",
            "dda",
            "--json",
            "--output",
            target.to_str().unwrap(),
        ];
        if skip {
            args.push("--ignore-block-entity-nbt");
        }
        let out = run(&args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{err}");
        assert!(
            err.contains(&format!("DDA_UNSUPPORTED_CONTENT: {reason}"))
                && err.contains("--backend cpu --stream-mesh off")
                && err.contains("records"),
            "{err}"
        );
        assert!(out.stdout.is_empty());
        assert_eq!(fs::read(&target).unwrap(), b"old");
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
            err.contains("INVALID_RENDER_OPTIONS")
                && err.contains(flags[0].split("-protocol").next().unwrap()),
            "{err}"
        );
    }
}
