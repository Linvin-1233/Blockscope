mod support;

use std::io::Write;
use std::path::Path;
use std::process::Command;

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
    assert!(!collision.status.success());
    assert!(String::from_utf8_lossy(&collision.stderr).contains("--output"));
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
        assert_eq!(line.lines().count(), 1);
    }
    let conflict = command.arg("--width").arg("63").output().unwrap();
    assert!(!conflict.status.success());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("--size"));
}

#[test]
fn removed_command_has_migration_hint() {
    let result = support::run(&["render", "house.litematic"]);
    assert!(!result.status.success());
    let message = String::from_utf8(result.stderr).unwrap();
    assert_eq!(message.lines().count(), 1);
    assert!(message.contains("blockscope house.litematic"), "{message}");
}
