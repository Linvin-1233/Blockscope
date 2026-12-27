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
    audit_at(regions, tempfile::tempdir().unwrap().path())
}

fn audit_at(regions: &[Vec<u8>], registry: &Path) -> Value {
    let file = tempfile::NamedTempFile::new().unwrap();
    fs::write(file.path(), litematic(7, None, 4903, &[], regions)).unwrap();
    let report =
        build_report_at(file.path().to_str().unwrap(), false, None, None, registry).unwrap();
    serde_json::to_value(report).unwrap()
}

#[test]
fn registry_union_does_not_imply_observation_implementation_or_release_verification() {
    let root = tempfile::tempdir().unwrap();
    for (version, ids) in [
        ("1.20.1", vec!["minecraft:bed", "minecraft:barrel"]),
        ("26.2", vec!["minecraft:potent_sulfur", "minecraft:barrel"]),
        ("26.3", vec![]),
    ] {
        let dir = root.path().join(version).join("reports");
        fs::create_dir_all(&dir).unwrap();
        let entries: BTreeMap<_, _> = ids
            .into_iter()
            .enumerate()
            .map(|(index, id)| (id, json!({"protocol_id": index})))
            .collect();
        fs::write(
            dir.join("registries.json"),
            json!({
                "minecraft:block_entity_type": {"entries": entries},
                "minecraft:block": {"entries": {
                    "minecraft:red_bed": {"protocol_id": 0},
                    "minecraft:barrel": {"protocol_id": 1},
                    "minecraft:potent_sulfur": {"protocol_id": 2}
                }}
            })
            .to_string(),
        )
        .unwrap();
    }
    let bed = |name, version| sample(name, version, "minecraft:red_bed", "minecraft:bed", vec![]);
    let report = audit_at(
        &[bed("a", 3465), bed("b", 4903), bed("c", 9999)],
        root.path(),
    );
    let blocks = &report["blockEntities"];
    assert_eq!(blocks["registered"], 3);
    assert_eq!(blocks["registry"]["availableVersions"], 2);
    assert_eq!(blocks["registry"]["complete"], false);
    assert_eq!(blocks["records"][0]["registered"], true);
    assert_eq!(blocks["records"][1]["registered"], false);
    assert_eq!(blocks["records"][2]["registered"], Value::Null);
    let ids = &blocks["ids"];
    assert_eq!(
        ids["minecraft:bed"]["registeredVersions"],
        json!(["1.20.1"])
    );
    assert_eq!(ids["minecraft:bed"]["geometryImplemented"], true);
    assert_eq!(ids["minecraft:bed"]["versionVerified"], false);
    assert_eq!(ids["minecraft:bed"]["reviewed"], false);
    assert_eq!(ids["minecraft:barrel"]["observed"], 0);
    assert_eq!(ids["minecraft:barrel"]["geometryImplemented"], Value::Null);
    assert_eq!(blocks["complete"], false);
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
fn renderer_diagnostics_keep_the_field_location_without_copying_messages_or_values() {
    let report = audit_regions(&[sample(
        "pot",
        4903,
        "minecraft:decorated_pot",
        "minecraft:decorated_pot",
        string("sherds", "private-malformed-value"),
    )]);
    let record = &report["blockEntities"]["records"][0];
    assert_eq!(
        record["diagnosticPaths"]["ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE"],
        json!(["sherds"])
    );
    assert_eq!(record["uncheckedPaths"], json!(["sherds"]));
    assert!(!report.to_string().contains("private-malformed-value"));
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
