use blockscope_item::{
    ItemCoverage, ItemMeshKind, SpecialItemHandlers, scan_coverage, special_coverage,
};
use blockscope_material::AssetSource;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn write_png(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255u8; 16 * 16 * 4]).unwrap();
    writer.finish().unwrap();
}

fn write_generated_chain(root: &Path) {
    write(
        &root.join("assets/minecraft/models/item/generated.json"),
        r#"{ "parent": "builtin/generated" }"#,
    );
}

fn write_item(root: &Path, name: &str) {
    write(
        &root.join(format!("assets/minecraft/models/item/{name}.json")),
        &format!(r#"{{ "parent": "item/generated", "textures": {{ "layer0": "item/{name}" }} }}"#),
    );
    write_png(&root.join(format!("assets/minecraft/textures/item/{name}.png")));
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

#[test]
fn modern_coverage_counts_generated_and_special() {
    let dir = tempfile::tempdir().unwrap();
    write_generated_chain(dir.path());
    write_item(dir.path(), "apple");
    write(
        &dir.path().join("assets/minecraft/items/apple.json"),
        r#"{ "model": { "type": "minecraft:model", "model": "minecraft:item/apple" } }"#,
    );
    write(
        &dir.path()
            .join("assets/minecraft/models/item/template_chest.json"),
        r#"{ "display": { "fixed": {} } }"#,
    );
    write(
        &dir.path().join("assets/minecraft/items/chest.json"),
        r#"{
            "model": {
                "type": "minecraft:special",
                "base": "minecraft:item/template_chest",
                "model": { "type": "minecraft:chest" }
            }
        }"#,
    );

    write_png(
        &dir.path()
            .join("assets/minecraft/textures/entity/chest/normal.png"),
    );
    let coverage = scan_coverage(source(dir.path()), 4189, SpecialItemHandlers::default()).unwrap();
    assert_eq!(coverage.total, 2);
    assert_eq!(coverage.generated, 1);
    assert_eq!(coverage.special, 1);
    assert_eq!(coverage.missing_special_handlers, 0);
    assert!(coverage.is_complete());
    assert!(special_coverage(&SpecialItemHandlers::default(), 4189).contains(&"chest"));

    let mut handlers = SpecialItemHandlers::default();
    handlers.register("chest");
    let coverage = scan_coverage(source(dir.path()), 4189, handlers).unwrap();
    assert_eq!(coverage.missing_special_handlers, 0);
    assert!(coverage.is_complete());
}

#[test]
fn legacy_coverage_excludes_referenced_submodels() {
    let dir = tempfile::tempdir().unwrap();
    write_generated_chain(dir.path());
    write_item(dir.path(), "apple");
    write_item(dir.path(), "bow");
    write_item(dir.path(), "bow_pulling_0");
    write(
        &dir.path().join("assets/minecraft/models/item/bow.json"),
        r#"{
            "parent": "item/generated",
            "textures": { "layer0": "item/bow" },
            "overrides": [
                { "predicate": { "pulling": 1 }, "model": "item/bow_pulling_0" }
            ]
        }"#,
    );

    let coverage = scan_coverage(source(dir.path()), 3463, SpecialItemHandlers::default()).unwrap();
    assert_eq!(coverage.total, 2);
    assert_eq!(coverage.generated, 2);
    assert_eq!(coverage.missing, 0);
    assert!(
        coverage
            .entries
            .iter()
            .any(|entry| entry.id == "minecraft:bow")
    );
    assert!(
        !coverage
            .entries
            .iter()
            .any(|entry| entry.id == "minecraft:bow_pulling_0")
    );
}

#[test]
fn legacy_coverage_uses_only_the_matching_registry_denominator() {
    let assets = tempfile::tempdir().unwrap();
    write_generated_chain(assets.path());
    write_item(assets.path(), "bow");
    write_item(assets.path(), "trident_in_hand");
    write(
        &assets.path().join("assets/minecraft/models/item/bow.json"),
        r#"{
            "parent": "item/generated",
            "textures": { "layer0": "item/bow" },
            "overrides": [{ "predicate": { "custom_model_data": 1 }, "model": "item/bow" }]
        }"#,
    );
    write(
        &assets.path().join("version.json"),
        r#"{ "world_version": 3463 }"#,
    );

    let matching = tempfile::tempdir().unwrap();
    write(
        &matching.path().join("version.json"),
        r#"{ "world_version": 3463 }"#,
    );
    write(
        &matching.path().join("reports/registries.json"),
        r#"{ "minecraft:item": { "entries": {
            "minecraft:bow": { "protocol_id": 1 },
            "minecraft:missing_model": { "protocol_id": 2 }
        } } }"#,
    );

    let other = tempfile::tempdir().unwrap();
    write(
        &other.path().join("version.json"),
        r#"{ "world_version": 3465 }"#,
    );
    let unversioned = tempfile::tempdir().unwrap();
    for dir in [&other, &unversioned] {
        write(
            &dir.path().join("reports/registries.json"),
            r#"{ "minecraft:item": { "entries": {
                "minecraft:trident_in_hand": { "protocol_id": 1 }
            } } }"#,
        );
    }

    let mut source = source(assets.path());
    for dir in [&matching, &other, &unversioned] {
        source.add_overlay_dir(dir.path()).unwrap();
    }
    let coverage = scan_coverage(source, 3463, SpecialItemHandlers::default()).unwrap();
    let entries: Vec<_> = coverage
        .entries
        .iter()
        .map(|entry| (entry.id.as_str(), entry.kind.as_str()))
        .collect();
    assert_eq!(
        entries,
        [
            ("minecraft:bow", "generated"),
            ("minecraft:missing_model", "missing"),
        ]
    );
    assert_eq!(coverage.missing, 1);
    assert!(!coverage.is_complete());
}

#[test]
fn coverage_rejects_an_invalid_matching_registry() {
    let dir = tempfile::tempdir().unwrap();
    write_generated_chain(dir.path());
    write_item(dir.path(), "apple");
    write(
        &dir.path().join("version.json"),
        r#"{ "world_version": 3463 }"#,
    );
    write(
        &dir.path().join("reports/registries.json"),
        r#"{ "minecraft:item": { "entries": {} } }"#,
    );

    let error = scan_coverage(source(dir.path()), 3463, SpecialItemHandlers::default())
        .expect_err("an empty registry cannot establish complete coverage");
    assert!(error.message.contains("reports/registries.json"));
}

#[test]
fn coverage_kinds_are_named() {
    assert_eq!(ItemMeshKind::Generated.as_str(), "generated");
    assert_eq!(ItemMeshKind::Special.as_str(), "special");

    let mut handlers = SpecialItemHandlers::default();
    for kind in blockscope_item::SPECIAL_ITEM_KINDS {
        handlers.register(kind);
    }
    assert!(special_coverage(&handlers, 4903).is_empty());
}

#[test]
fn serializes_coverage() {
    let coverage = ItemCoverage {
        total: 1,
        generated: 1,
        ..ItemCoverage::default()
    };
    let json = serde_json::to_string(&coverage).unwrap();
    assert!(json.contains("\"total\":1"));
    assert!(json.contains("\"generated\":1"));
}
