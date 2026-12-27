use super::write_item_coverage;
use blockscope_material::AssetSource;
use std::fs;
use std::path::Path;

fn write(root: &Path, path: &str, content: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn coverage(root: &Path) -> (crate::error::Result<()>, String) {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    let mut output = Vec::new();
    let result = write_item_coverage(source, 4189, true, &mut output);
    (result, String::from_utf8(output).unwrap())
}

#[test]
fn strict_item_coverage_reports_safe_special_model_details() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "version.json", r#"{"world_version":4189}"#);
    write(
        dir.path(),
        "reports/registries.json",
        r#"{"minecraft:item":{"entries":{
            "minecraft:blue_bundle":{"protocol_id":1},
            "minecraft:trapped_chest":{"protocol_id":2}
        }}}"#,
    );
    for (id, on_true) in [
        (
            "blue_bundle",
            r#"{"type":"minecraft:bundle/selected_item"}"#,
        ),
        (
            "trapped_chest",
            r#"{"type":"minecraft:special","model":{"type":"minecraft:chest","chest_type":"PRIVATE_VALUE"}}"#,
        ),
    ] {
        write(
            dir.path(),
            &format!("assets/minecraft/items/{id}.json"),
            &format!(
                r#"{{"model":{{"type":"minecraft:condition","property":"minecraft:bundle/has_selected_item",
                "on_true":{on_true},"on_false":{{"type":"minecraft:empty"}}}}}}"#
            ),
        );
    }
    let (result, output) = coverage(dir.path());
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("coverage is incomplete")
    );
    assert!(output.contains("missing textures: 0, missing special handlers: 0"));
    assert!(output.contains("special model issues: 2"), "{output}");
    assert!(output.contains(
        "minecraft:blue_bundle (bundle/selected_item): selection is transient GUI state and is not stored in saves"
    ));
    assert!(output.contains("minecraft:trapped_chest (chest):"));
    assert!(!output.contains("PRIVATE_VALUE"));
}

#[test]
fn clean_item_coverage_keeps_the_existing_summary() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "version.json", r#"{"world_version":4189}"#);
    write(
        dir.path(),
        "reports/registries.json",
        r#"{"minecraft:item":{"entries":{"minecraft:air":{"protocol_id":0}}}}"#,
    );
    let (result, output) = coverage(dir.path());
    result.unwrap();
    assert_eq!(
        output,
        "items: 1\n\
         denominator: same-version item registry\n\
         generated: 0, cuboid: 0, composite: 0, special: 0, empty: 1, missing: 0\n\
         unsupported: definitions 0, namespaces 0, properties 0, tints 0\n\
         missing textures: 0, missing special handlers: 0\n"
    );
}
