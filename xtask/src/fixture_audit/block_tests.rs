use super::*;
use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "../../../crates/cli/tests/support/fixture.rs"]
mod fixture;
use fixture::*;

fn sample(region: &str, version: i32, block: &str, id: &str, fields: Vec<u8>) -> Vec<u8> {
    let tile = [
        string("id", id),
        int("x", 1),
        int("y", 1),
        int("z", 0),
        fields,
    ]
    .concat();
    region_with_palette_and_lists(
        region,
        [-9, 4, 7],
        [2, 2, 3],
        Some(version),
        &[palette_entry("minecraft:air"), palette_entry(block)],
        &[1 << 14],
        &RegionLists {
            tile_entities: vec![compound_payload(&tile)],
            ..Default::default()
        },
    )
}

fn audit_regions(regions: &[Vec<u8>]) -> Value {
    let file = tempfile::NamedTempFile::new().unwrap();
    fs::write(file.path(), litematic(7, None, 4903, &[], regions)).unwrap();
    let report = build_report(file.path().to_str().unwrap(), false, None, None).unwrap();
    serde_json::to_value(report).unwrap()
}

#[test]
fn empty_block_corpus_keeps_entity_fields_and_cannot_pass() {
    let report = audit_regions(&[region("air", [0; 3], [1; 3], None, &[0])]);
    assert_eq!(report["entities"], 0);
    assert_eq!(report["ids"], json!({}));
    let blocks = &report["blockEntities"];
    assert_eq!(blocks["observed"], 0);
    assert_eq!(blocks["complete"], false);
    assert_eq!(blocks["registry"]["versions"].as_array().unwrap().len(), 24);
}

#[test]
fn overlapping_records_keep_local_state_version_and_only_executed_sign_fields() {
    let text = [
        compound("front_text", &string("color", "red")),
        string("Text1", "private-fallback"),
        string("Text3", "private-line"),
        compound("Book", &string("pages", "private-book")),
        compound("profile", &string("private-key", "private-skin")),
    ]
    .concat();
    let report = audit_regions(&[
        sample(
            "a",
            3465,
            "minecraft:oak_wall_sign",
            "minecraft:sign",
            text.clone(),
        ),
        sample("b", 0, "minecraft:chest", "minecraft:sign", text),
        sample(
            "c",
            4903,
            "minecraft:oak_sign",
            "minecraft:sign",
            string("Text3", "private-third"),
        ),
    ]);
    let blocks = &report["blockEntities"];
    assert_eq!(blocks["observed"], 3);
    assert!(!report.to_string().contains("private-"));
    let records = &blocks["records"];
    assert_eq!(records[0]["region"], "a");
    assert_eq!(records[0]["localPos"], json!([1, 1, 0]));
    assert_eq!(records[0]["state"], "minecraft:oak_wall_sign");
    assert_eq!(records[0]["dataVersion"], 3465);
    assert_eq!(records[0]["consumedPaths"], json!(["front_text.color"]));
    assert!(
        records[0]["uncheckedPaths"]
            .as_array()
            .unwrap()
            .contains(&json!("Text1"))
    );
    assert_eq!(records[1]["state"], "minecraft:chest");
    assert_eq!(records[1]["id"], "minecraft:sign");
    assert_eq!(records[1]["dataVersion"], 4903);
    assert_eq!(records[1]["consumedPaths"], json!([]));
    assert!(
        records[1]["diagnostics"]
            .as_array()
            .unwrap()
            .contains(&json!("ENTITY_MESH_BLOCK_ENTITY_MISMATCH"))
    );
    assert_eq!(records[2]["consumedPaths"], json!(["Text3"]));
}

#[test]
fn visible_slots_trace_concrete_reads_without_claiming_the_item_or_inventory() {
    let item = |slot| {
        compound_payload(
            &[
                int("Slot", slot),
                string("id", "minecraft:stone"),
                int("count", 2),
                int("Count", 3),
                compound("components", &string("name", "private-item")),
            ]
            .concat(),
        )
    };
    let fields = list_of_compounds("Items", &[item(4), item(1)]);
    let report = audit_regions(&[
        sample(
            "a",
            4903,
            "minecraft:soul_campfire",
            "minecraft:campfire",
            fields.clone(),
        ),
        sample("b", 4903, "minecraft:chest", "minecraft:chest", fields),
    ]);
    let records = &report["blockEntities"]["records"];
    assert_eq!(
        records[0]["consumedPaths"],
        json!([
            "Items[0].Slot",
            "Items[1].Slot",
            "Items[1].count",
            "Items[1].id"
        ])
    );
    let gaps = records[0]["uncheckedPaths"].as_array().unwrap();
    assert!(gaps.contains(&json!("Items[0].id")));
    assert!(gaps.contains(&json!("Items[1].Count")));
    assert_eq!(records[1]["consumedPaths"], json!([]));
    assert!(!report.to_string().contains("private-item"));
}
