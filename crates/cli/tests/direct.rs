mod support;

use std::io::Write;
use std::path::Path;
use std::process::Command;

#[cfg(unix)]
#[test]
fn png_uses_normal_file_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("model.litematic"), support::basic_fixture()).unwrap();
    let result = support::isolated_cli()
        .current_dir(root)
        .args(["model.litematic", "--size", "64"])
        .output()
        .unwrap();
    assert!(result.status.success());
    let mode = |name: &str| root.join(name).metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!(mode("model.png"), mode("model.litematic"));
}

#[cfg(unix)]
#[test]
fn png_writes_through_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("model.litematic"), support::basic_fixture()).unwrap();
    std::fs::write(root.join("target.png"), b"old").unwrap();
    std::os::unix::fs::symlink("target.png", root.join("link.png")).unwrap();
    let result = support::isolated_cli()
        .current_dir(root)
        .args(["model.litematic", "--size", "64", "-o", "link.png"])
        .output()
        .unwrap();
    assert!(result.status.success());
    assert!(root.join("link.png").is_symlink());
    assert!(
        std::fs::read(root.join("target.png"))
            .unwrap()
            .starts_with(b"\x89PNG")
    );
}

fn jar(root: &Path, path: &str, id: &str, version: i32) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut archive = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    archive
        .start_file("version.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    write!(archive, r#"{{"id":"{id}","world_version":{version}}}"#).unwrap();
    archive.finish().unwrap();
}

#[test]
fn local_versions_and_implicit_output() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("model.litematic"), support::basic_fixture()).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_blockscope"));
    command
        .current_dir(root)
        .env("HOME", root)
        .env("USERPROFILE", root)
        .env("APPDATA", root)
        .env("LOCALAPPDATA", root)
        .env("XDG_DATA_HOME", root)
        .arg("model.litematic");
    let result = command.output().unwrap();
    assert!(result.status.success(), "{:?}", result.stderr);
    assert!(String::from_utf8_lossy(&result.stderr).contains("--jar"));
    let png = root.join("model.png");
    let bytes = std::fs::read(&png).unwrap();
    assert_eq!(&bytes[16..24], &[0, 0, 4, 0, 0, 0, 4, 0]);
    std::fs::write(&png, b"keep").unwrap();
    let collision = command.output().unwrap();
    assert!(collision.status.success());
    assert!(String::from_utf8_lossy(&collision.stdout).contains("model-2.png"));
    assert_eq!(std::fs::read(root.join("model-2.png")).unwrap(), bytes);
    assert_eq!(std::fs::read(&png).unwrap(), b"keep");
    jar(
        root,
        "PrismLauncher/libraries/com/mojang/minecraft/1.20.4/minecraft-1.20.4-client.jar",
        "installed",
        3700,
    );
    command.args(["-o", "model.png", "--size", "63x57"]);
    let auto = command.output().unwrap();
    assert!(auto.status.success() && String::from_utf8_lossy(&auto.stdout).contains("installed"));
    assert_eq!(
        &std::fs::read(&png).unwrap()[16..24],
        &[0, 0, 0, 63, 0, 0, 0, 57]
    );
    jar(root, "jars/forge/forge.jar", "modified", 3700);
    for i in 0..6 {
        jar(root, &format!("jars/{i}.jar"), "distant", 3800 + i);
    }
    jar(root, "jars/b.jar", "newer", 3701);
    jar(root, "jars/a.jar", "older", 3699);
    command.args(["--jar", "jars"]);
    for expected in ["older", "exact"] {
        if expected == "exact" {
            jar(root, "jars/z.jar", "exact", 3700);
        }
        let out = command.output().unwrap();
        let line = String::from_utf8(out.stdout).unwrap();
        assert!(
            out.status.success() && line.contains(expected) && line.contains("63x57"),
            "{line}"
        );
        assert_eq!(line.matches("Schematic").count(), 1);
        assert!(line.contains("2x1x1, 1 block, 0 entities"), "{line}");
        assert!(line.contains("Textures") && line.contains("Time") && line.contains(" ms"));
        assert!(!line.contains("triangles:"));
    }
    let conflict = command.arg("--width").arg("63").output().unwrap();
    assert!(!conflict.status.success());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("--size"));
}

#[test]
fn multi_view_summary_and_quiet_use_actual_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("sample.litematic"), support::basic_fixture()).unwrap();
    let mut command = support::isolated_cli();
    command.current_dir(root).args([
        "sample.litematic",
        "--size",
        "64",
        "--views",
        "0,90",
        "--assets",
        ".",
    ]);
    let output = command.output().unwrap();
    assert!(output.status.success());
    let summary = String::from_utf8(output.stdout).unwrap();
    assert_eq!(summary.matches("Schematic").count(), 1);
    assert_eq!(summary.matches("Time").count(), 1);
    assert!(summary.contains("draw + save"));
    for name in ["sample-yaw-0.png", "sample-yaw-90.png"] {
        let len = root.join(name).metadata().unwrap().len();
        let row = summary.lines().find(|row| row.contains(name)).unwrap();
        assert!(row.contains(&format!("64x64, {len} B")), "{row}");
    }
    let warning = String::from_utf8(output.stderr).unwrap();
    assert!(
        warning.contains("1 missing texture") && warning.contains("--verbose"),
        "{warning}"
    );
    let quiet = command.arg("-q").output().unwrap();
    assert!(quiet.status.success());
    assert_eq!(quiet.stdout, b"sample-2-yaw-0.png\nsample-2-yaw-90.png\n");
    assert!(String::from_utf8_lossy(&quiet.stderr).contains("1 missing texture"));
    let none = command.arg("--no-file").output().unwrap();
    assert!(none.status.success() && none.stdout.is_empty());
}

#[test]
fn concurrent_outputs_skip_existing_names_as_a_group() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("house.litematic"), support::basic_fixture()).unwrap();
    for name in ["house.png", "house-yaw-225.png"] {
        std::fs::write(root.join(name), b"keep").unwrap();
    }
    for (views, suffixes) in [
        ("45", vec![".png"]),
        ("2,225", vec!["-yaw-2.png", "-yaw-225.png"]),
    ] {
        let mut command = support::isolated_cli();
        command
            .current_dir(root)
            .args([
                "house.litematic",
                "--size",
                "64",
                "--json",
                "--views",
                views,
            ])
            .stdout(std::process::Stdio::piped());
        let children = [command.spawn().unwrap(), command.spawn().unwrap()];
        let mut groups = children.map(|child| {
            let result = child.wait_with_output().unwrap();
            assert!(result.status.success());
            let json: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
            let entries = json
                .as_array()
                .map_or(std::slice::from_ref(&json), Vec::as_slice);
            entries
                .iter()
                .map(|entry| {
                    let path = entry["output"].as_str().unwrap();
                    assert!(
                        std::fs::read(root.join(path))
                            .unwrap()
                            .starts_with(b"\x89PNG")
                    );
                    path.to_owned()
                })
                .collect::<Vec<_>>()
        });
        groups.sort();
        assert_eq!(
            groups,
            [2, 3].map(|n| suffixes
                .iter()
                .map(|suffix| format!("house-{n}{suffix}"))
                .collect::<Vec<_>>())
        );
    }
    assert!(!root.join("house-yaw-2.png").exists());
    for name in ["house.png", "house-yaw-225.png"] {
        assert_eq!(std::fs::read(root.join(name)).unwrap(), b"keep");
    }
    for expected in ["house-4.png", "house-5.png"] {
        let result = support::isolated_cli()
            .current_dir(root)
            .args([
                "house.litematic",
                "--size",
                "64",
                "--json",
                "--backend",
                "cpu",
                "--band-rows",
                "16",
            ])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let json: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(json["output"], expected);
        assert!(root.join(expected).is_file());
    }
}

#[test]
fn mismatch_names_the_game_release() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("house.litematic"), support::basic_fixture()).unwrap();
    jar(
        root,
        "PrismLauncher/libraries/com/mojang/minecraft/1.21.1/client.jar",
        "1.21.1",
        3955,
    );
    let result = support::isolated_cli()
        .current_dir(root)
        .env("HOME", root)
        .env("USERPROFILE", root)
        .args(["house.litematic", "--size", "64"])
        .output()
        .unwrap();
    let warning = String::from_utf8(result.stderr).unwrap();
    assert!(
        result.status.success()
            && warning.contains("schematic is from 1.20.4; using installed Minecraft 1.21.1"),
        "{warning}"
    );
    assert!(!warning.contains("3700") && !warning.contains("3955"));
}

#[test]
fn removed_command_has_migration_hint() {
    let result = support::run(&["render", "house.litematic"]);
    assert!(!result.status.success());
    let message = String::from_utf8(result.stderr).unwrap();
    assert_eq!(message.lines().count(), 1);
    assert!(message.contains("blockscope house.litematic"), "{message}");
}
