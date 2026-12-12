mod support;
use std::fs;
use support::*;

#[test]
fn full_mesh_entity_bounds_and_failed_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let region = region_with_palette_and_lists(
        "entities",
        [0; 3],
        [1; 3],
        None,
        &[palette_entry("minecraft:stone")],
        &[0],
        &RegionLists {
            entities: vec![entity("minecraft:pig", [1.25, 2., 0.5], [0., 0.])],
            ..Default::default()
        },
    );
    let file = write_fixture(&litematic(
        7,
        None,
        3700,
        &metadata("entities", [1; 3], 1, 1, 1),
        &[region],
    ));
    let output = dir.path().join("out.png");
    let mut args = vec![
        "render",
        file.path().to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
        "--width",
        "121",
        "--height",
        "77",
        "--backend",
        "cpu",
        "--json",
    ];
    let baseline = run(&args);
    assert!(baseline.status.success());
    let bytes = fs::read(&output).unwrap();
    args.extend(["--band-rows", "5", "--stream-mesh", "on"]);
    let result = run(&args);
    assert_eq!(result.stdout, baseline.stdout);
    assert!(result.status.success());
    assert_eq!(fs::read(&output).unwrap(), bytes);
    args[3] = dir.path().to_str().unwrap();
    let failed = run(&args);
    assert_eq!(failed.status.code(), Some(2));
    assert!(failed.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("IO_ERROR"));
    assert_eq!(fs::read(&output).unwrap(), bytes);
}

#[test]
fn bad_combinations_fail_before_touching_input_or_output() {
    for extra in [
        &[][..],
        &["--backend", "gpu"],
        &["--backend", "cpu", "--views", "15,30"],
        &["--backend", "cpu", "--terminal"],
        &["--backend", "cpu", "--terminal-width", "20"],
        &["--backend", "cpu", "--terminal-protocol", "kitty"],
        &["--backend", "cpu", "--terminal-height", "12"],
        &["--backend", "cpu", "--no-file"],
    ] {
        let mut args = vec!["render", "missing.litematic", "--band-rows", "7", "--json"];
        args.extend_from_slice(extra);
        let output = run(&args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("INVALID_RENDER_OPTIONS"),
            "{extra:?} {:?}",
            output.stderr
        );
    }
    for b in ["0", "1025", "-1", "4294967296", "bogus"] {
        let out = run(&[
            "render",
            "missing.litematic",
            "--backend",
            "cpu",
            "--band-rows",
            b,
        ]);
        assert!(String::from_utf8_lossy(&out.stderr).contains("INVALID_RENDER_OPTIONS"));
    }
}
#[test]
fn single_view_all_mesh_modes_keep_files_and_json() {
    let input = write_fixture(&basic_fixture());
    let dir = tempfile::tempdir().unwrap();
    write_material_pack(dir.path());
    let path = dir.path().join("a.png");
    for mode in ["on", "off", "auto"] {
        for precision in ["fast", "exact"] {
            let mut args = vec![
                "render",
                input.path().to_str().unwrap(),
                "--assets",
                dir.path().to_str().unwrap(),
                "--backend",
                "cpu",
                "--output",
                path.to_str().unwrap(),
                "--stream-mesh",
                mode,
                "--json",
                "--views",
                "27",
                "--width",
                "257",
                "--height",
                "131",
                "--precision",
                precision,
            ];
            let expected = run(&args);
            assert!(expected.status.success());
            let bytes = fs::read(&path).unwrap();
            fs::write(&path, b"sentinel").unwrap();
            args.extend(["--band-rows", "7"]);
            let out = run(&args);
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(out.stdout, expected.stdout);
            assert_eq!(bytes, fs::read(&path).unwrap());
        }
    }
}
