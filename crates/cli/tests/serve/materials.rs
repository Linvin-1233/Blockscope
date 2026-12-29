use super::{fixture, read_json, send, start_with, support};
use serde_json::{Value, json};
use std::{fs, path::Path};

#[test]
fn streaming_reports_only_the_current_scenes_materials() {
    assert_request_materials("on");
}

#[test]
fn full_mesh_reports_only_the_current_scenes_materials() {
    assert_request_materials("off");
}

fn assert_request_materials(mode: &str) {
    let dir = tempfile::tempdir().unwrap();
    support::write_material_pack(dir.path());
    let assets = dir.path().join("assets/minecraft");
    fs::write(
        assets.join("blockstates/dirt.json"),
        r#"{"variants":{"":{"model":"block/test_dirt"}}}"#,
    )
    .unwrap();
    fs::write(
        assets.join("models/block/test_dirt.json"),
        r##"{
            "textures": {"dirt":"block/test_dirt","missing":"block/test_missing"},
            "elements": [{
                "from":[0,0,0], "to":[16,16,16],
                "faces":{"up":{"texture":"#dirt"},"north":{"texture":"#missing"}}
            }]
        }"##,
    )
    .unwrap();
    fs::copy(
        assets.join("textures/block/test_texture.png"),
        assets.join("textures/block/test_dirt.png"),
    )
    .unwrap();

    let control = fixture(dir.path());
    let padded = dir.path().join("padded.litematic");
    let positive = dir.path().join("positive.litematic");
    for (path, packed_slot) in [(&padded, 1), (&positive, 2)] {
        let region = support::region_with_palette(
            "main",
            [0; 3],
            [1; 3],
            None,
            &[
                support::palette_entry("minecraft:air"),
                support::palette_entry("minecraft:stone"),
                support::palette_entry("minecraft:dirt"),
            ],
            &[packed_slot],
        );
        let bytes = support::litematic(
            7,
            None,
            3700,
            &support::metadata("serve-materials", [1; 3], 1, 1, 1),
            &[region],
        );
        fs::write(path, bytes).unwrap();
    }

    let (mut child, mut stdin, mut lines) =
        start_with(&["--assets", dir.path().to_str().unwrap(), "--cache", "3"]);
    assert_eq!(read_json(&mut lines)["protocolVersion"], 6);
    let mut render = |id: &str, path: &Path| -> Value {
        send(
            &mut stdin,
            &json!({
                "type": "render",
                "id": id,
                "input": { "path": path },
                "streamMesh": mode,
                "backend": "cpu",
                "width": 64, "height": 64, "supersample": 1,
                "outputDir": dir.path().join("out"),
            }),
        );
        let result = read_json(&mut lines);
        assert_eq!(result["id"], id);
        assert_eq!(result["ok"], true, "{result}");
        result
    };
    let positive = render("positive", &positive);
    let resources = &positive["renderReport"]["resources"];
    assert_eq!(
        resources["missingTexturePaths"],
        json!(["block/test_missing"])
    );
    assert_eq!(resources["materials"]["missingTextures"], 1);
    assert_eq!(positive["statistics"]["textures"], 1);

    let padded_first = render("padded", &padded);
    let control = render("control", &control);
    let padded_again = render("padded-again", &padded);
    assert_eq!(padded_first["cacheHit"], false);
    assert_eq!(control["cacheHit"], false);
    assert_eq!(padded_again["cacheHit"], true);
    for result in [padded_first, control, padded_again] {
        let resources = &result["renderReport"]["resources"];
        assert_eq!(
            json!([
                resources["missingTexturePaths"],
                resources["materials"]["missingTextures"],
                result["statistics"]["textures"]
            ]),
            json!([[], 0, 1]),
            "{result}"
        );
        assert_eq!(resources["materials"]["packModels"], 1, "{result}");
    }

    send(&mut stdin, &json!({ "type": "shutdown" }));
    assert_eq!(read_json(&mut lines)["type"], "bye");
    assert!(child.wait().unwrap().success());
}
