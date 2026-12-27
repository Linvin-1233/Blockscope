use super::*;
use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "../../../crates/cli/tests/support/fixture.rs"]
mod fixture;
use fixture::*;

fn sample(region: &str, version: i32, block: &str, id: &str, fields: Vec<u8>) -> Vec<u8> {
    sample_state(region, version, palette_entry(block), id, fields)
}

fn sample_state(region: &str, version: i32, state: Vec<u8>, id: &str, fields: Vec<u8>) -> Vec<u8> {
    sample_state_at(region, [-9, 4, 7], version, state, id, fields)
}

fn sample_state_at(
    region: &str,
    origin: [i32; 3],
    version: i32,
    state: Vec<u8>,
    id: &str,
    fields: Vec<u8>,
) -> Vec<u8> {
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
        origin,
        [2, 2, 3],
        Some(version),
        &[palette_entry("minecraft:air"), state],
        &[1 << 14],
        &RegionLists {
            tile_entities: vec![compound_payload(&tile)],
            ..Default::default()
        },
    )
}

#[test]
fn beacon_base_does_not_prove_beam_geometry_or_consume_level_metadata() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("26.2/reports");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("registries.json"),
        json!({
            "minecraft:block_entity_type":{"entries":{"minecraft:beacon":{"protocol_id":0}}},
            "minecraft:block":{"entries":{"minecraft:beacon":{"protocol_id":10}}}
        })
        .to_string(),
    )
    .unwrap();
    let report = audit_at(
        &[sample(
            "a",
            4903,
            "minecraft:beacon",
            "minecraft:beacon",
            int("Levels", 4),
        )],
        root.path(),
    );
    let blocks = &report["blockEntities"];
    let entry = &blocks["ids"]["minecraft:beacon"];
    assert_eq!(entry["geometryImplemented"], false);
    assert_eq!(entry["missingLayers"], json!(["beam"]));
    assert_eq!(blocks["geometryImplemented"], 0);
    let record = &blocks["records"][0];
    assert_eq!(record["geometry"]["quads"], 18);
    assert_eq!(
        record["diagnosticPaths"]["ENTITY_MESH_MISSING_CONTEXT"],
        json!(["Levels"])
    );
    assert_eq!(record["uncheckedPaths"], json!(["Levels"]));
    assert_eq!(record["consumedPaths"], json!([]));
}

#[test]
fn facing_uses_the_owning_block_domain_before_geometry_is_credited() {
    let facing = |name, block, id, direction| {
        let state = compound_payload(
            &[
                string("Name", block),
                compound("Properties", &string("facing", direction)),
            ]
            .concat(),
        );
        sample_state(name, 3465, state, id, vec![])
    };
    let report = audit_regions(&[
        facing("a", "minecraft:red_bed", "minecraft:bed", "up"),
        facing("b", "minecraft:chest", "minecraft:chest", "down"),
        facing("c", "minecraft:hopper", "minecraft:hopper", "up"),
        facing("d", "minecraft:hopper", "minecraft:hopper", "down"),
        facing("e", "minecraft:shulker_box", "minecraft:shulker_box", "up"),
        facing("f", "minecraft:oak_wall_sign", "minecraft:sign", "west"),
    ]);
    let records = report["blockEntities"]["records"].as_array().unwrap();
    for record in &records[..3] {
        assert_eq!(
            record["diagnosticPaths"]["ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE"],
            json!(["state.facing"])
        );
        assert_eq!(record["geometry"], Value::Null);
    }
    for record in &records[3..] {
        assert!(
            !record["diagnostics"]
                .as_array()
                .unwrap()
                .contains(&json!("ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE"))
        );
    }
}

#[test]
fn sign_without_a_text_pass_leaves_style_unchecked() {
    let fields = [string("Color", "red"), int("GlowingText", 1)].concat();
    let report = audit_regions(&[sample(
        "a",
        3465,
        "minecraft:oak_sign",
        "minecraft:sign",
        fields,
    )]);
    let blocks = &report["blockEntities"];
    assert_eq!(blocks["records"][0]["consumedPaths"], json!([]));
    assert_eq!(blocks["ids"]["minecraft:sign"]["consumedPaths"], json!([]));
    assert_eq!(
        blocks["records"][0]["uncheckedPaths"],
        json!(["Color", "GlowingText"])
    );
}

#[test]
fn resource_paths_point_to_selected_lines_and_saved_indices_not_slot_numbers() {
    let item =
        |slot| compound_payload(&[int("Slot", slot), string("id", "minecraft:stone")].concat());
    let report = audit_regions(&[
        sample(
            "a",
            3465,
            "minecraft:oak_sign",
            "minecraft:sign",
            string("Text3", "private-third"),
        ),
        sample(
            "b",
            4903,
            "minecraft:campfire",
            "minecraft:campfire",
            list_of_compounds("Items", &[item(2), item(5), item(2), item(1)]),
        ),
    ]);
    let records = &report["blockEntities"]["records"];
    assert_eq!(records[0]["consumedPaths"], json!([]));
    assert_eq!(records[0]["uncheckedPaths"], json!(["Text3"]));
    assert_eq!(
        records[0]["diagnosticPaths"]["ENTITY_MESH_MISSING_TEXT"],
        json!(["Text3"])
    );
    assert_eq!(
        records[1]["diagnosticPaths"]["ENTITY_MESH_MISSING_ITEM"],
        json!(["Items[2].id", "Items[3].id"])
    );
    assert!(!report.to_string().contains("private-third"));
}

#[test]
fn gateway_age_tracks_the_executed_gate_and_distinguishes_bad_or_absent_values() {
    let gateway = |name, version, fields| {
        sample(
            name,
            version,
            "minecraft:end_gateway",
            "minecraft:end_gateway",
            fields,
        )
    };
    let report = audit_regions(&[
        gateway("a", 4903, int("Age", 200)),
        gateway("b", 4903, long("Age", 199)),
        gateway("c", 4903, long("Age", 200)),
        gateway("d", 4903, vec![]),
        gateway("e", 4904, long("Age", 200)),
    ]);
    let records = &report["blockEntities"]["records"];
    assert_eq!(
        records[0]["diagnosticPaths"]["ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE"],
        json!(["Age"])
    );
    assert_eq!(records[0]["uncheckedPaths"], json!(["Age"]));
    for index in [1, 3, 4] {
        assert_eq!(
            records[index]["diagnosticPaths"]["ENTITY_MESH_MISSING_CONTEXT"],
            json!(["Age"])
        );
    }
    for index in [1, 2] {
        assert_eq!(records[index]["consumedPaths"], json!(["Age"]));
        assert_eq!(records[index]["uncheckedPaths"], json!([]));
    }
    assert!(
        !records[2]["diagnostics"]
            .as_array()
            .unwrap()
            .contains(&json!("ENTITY_MESH_MISSING_CONTEXT"))
    );
    for index in [0, 3, 4] {
        assert_eq!(records[index]["consumedPaths"], json!([]));
    }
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
fn moving_piston_redacts_property_keys_after_matching_exact_reads() {
    let piston = |region, properties: Vec<u8>, extra: Vec<u8>| {
        let state = [
            string("Name", "minecraft:stone"),
            compound("Properties", &properties),
        ]
        .concat();
        sample(
            region,
            3465,
            "minecraft:moving_piston",
            "minecraft:piston",
            [compound("blockState", &state), extra].concat(),
        )
    };
    let report = audit_regions(&[
        piston(
            "a-read",
            [
                string("facing", "north"),
                string("private-sentinel", "read"),
                string("x", "read"),
                string("<other>", "read"),
                string("type.name", "read"),
                string("facing[7]", "read"),
            ]
            .concat(),
            vec![],
        ),
        piston(
            "b-mixed",
            [
                string("facing[0]", "read"),
                string("p", "read"),
                int("q", 3),
                string("r-private-after-invalid", "unchecked"),
                compound("type", &string("name", "unchecked")),
            ]
            .concat(),
            int("blockState.Properties.facing[0]", 4),
        ),
        piston("c-literal-marker", int("<other>", 5), vec![]),
    ]);
    let blocks = &report["blockEntities"];
    assert!(
        !report.to_string().contains("private-sentinel"),
        "private key in piston audit: rows={}, summary={}",
        blocks["records"],
        blocks["ids"]["minecraft:piston"]
    );
    let records = &blocks["records"];
    let summary = &blocks["ids"]["minecraft:piston"];
    let redacted = "blockState.Properties.<other>";
    assert_eq!(
        records[0]["consumedPaths"],
        json!(["blockState.Name", redacted, "blockState.Properties.facing"])
    );
    assert_eq!(records[0]["uncheckedPaths"], json!([]));
    assert_eq!(
        records[0]["diagnosticPaths"]["ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE"],
        json!(["facing"])
    );
    assert_eq!(
        records[1]["consumedPaths"],
        json!(["blockState.Name", redacted])
    );
    let unchecked = json!(["<other>", redacted, "blockState.Properties.type"]);
    assert_eq!(records[1]["uncheckedPaths"], unchecked);
    assert_eq!(
        records[1]["diagnosticPaths"]["ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE"],
        json!(["blockState.Properties"])
    );
    assert_eq!(summary["consumedPaths"], records[0]["consumedPaths"]);
    assert_eq!(summary["uncheckedPaths"], unchecked);
    assert_eq!(records[2]["consumedPaths"], json!(["blockState.Name"]));
    assert_eq!(records[2]["uncheckedPaths"], json!([redacted]));
    assert!(!report.to_string().contains("private-after-invalid"));
}

#[test]
fn empty_moving_piston_base_does_not_mask_the_carried_block_diagnostics() {
    let piston = |x, region, carried, facing| {
        sample_state_at(
            region,
            [x, 4, 7],
            3465,
            palette_entry("minecraft:moving_piston"),
            "minecraft:piston",
            [
                compound("blockState", &string("Name", carried)),
                facing,
                named(5, "progress", &0.5_f32.to_be_bytes()),
                named(1, "extending", &[1]),
                named(1, "source", &[0]),
            ]
            .concat(),
        )
    };
    let blocks = audit_with_assets(&[
        piston(0, "a-textured", "minecraft:stone", int("facing", 5)),
        piston(2, "b-no-model", "minecraft:piston_head", int("facing", 5)),
        piston(4, "c-no-texture", "minecraft:glass", int("facing", 5)),
        piston(6, "d-invalid", "minecraft:stone", int("facing", 6)),
        sample(
            "e-sign",
            3465,
            "minecraft:oak_sign",
            "minecraft:sign",
            vec![],
        ),
    ]);
    let records = &blocks["records"];
    let model = "ENTITY_MESH_MISSING_MODEL";
    let texture = "ENTITY_MESH_MISSING_TEXTURE";
    let invalid = "ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE";
    assert_eq!(records[0]["material"], "fallback");
    assert_eq!(records[0]["diagnosticPaths"][model], Value::Null);
    assert_eq!(records[0]["diagnosticPaths"][texture], Value::Null);
    assert_eq!(records[1]["diagnosticPaths"][model], json!(["blockState"]));
    assert_eq!(records[1]["diagnosticPaths"][texture], Value::Null);
    assert_eq!(records[2]["diagnosticPaths"][model], Value::Null);
    assert_eq!(
        records[2]["diagnosticPaths"][texture],
        json!(["blockState"])
    );
    assert_eq!(records[3]["diagnosticPaths"][model], Value::Null);
    assert_eq!(records[3]["diagnosticPaths"][invalid], json!(["facing"]));
    assert_eq!(records[4]["diagnosticPaths"][texture], json!(["state"]));
    let piston = &blocks["ids"]["minecraft:piston"];
    assert_eq!(piston["observed"], 4);
    assert_eq!(
        piston["consumedPaths"],
        json!([
            "blockState.Name",
            "extending",
            "facing",
            "progress",
            "source"
        ])
    );
    assert_eq!(
        piston["uncheckedPaths"],
        json!(["extending", "facing", "progress", "source"])
    );
}

#[test]
fn loaded_sign_fonts_report_only_the_renderer_located_fields() {
    let missing = r#"{"text":"A","font":"private-Text4"}"#;
    let empty = r#"{"text":""}"#;
    let side = |side, lines: &[&str]| {
        let mut payload = vec![8];
        payload.extend_from_slice(&(lines.len() as i32).to_be_bytes());
        for line in lines {
            payload.extend_from_slice(&(line.len() as u16).to_be_bytes());
            payload.extend_from_slice(line.as_bytes());
        }
        compound(side, &named(9, "messages", &payload))
    };
    let blocks = audit_with_assets(&[
        sample(
            "a-legacy",
            3465,
            "minecraft:oak_sign",
            "minecraft:sign",
            [
                string("Text1", "A"),
                string("Text2", missing),
                string("Text3", empty),
            ]
            .concat(),
        ),
        sample_state_at(
            "b-modern",
            [0, 4, 7],
            4903,
            palette_entry("minecraft:oak_sign"),
            "minecraft:sign",
            [
                side("front_text", &["A", empty, missing]),
                side("back_text", &[empty, missing, "A", empty, missing]),
                string("Text4", "private-shadowed-legacy"),
            ]
            .concat(),
        ),
    ]);
    let records = &blocks["records"];
    let legacy = json!(["Text1", "Text2", "Text3"]);
    assert_eq!(records[0]["localPos"], json!([1, 1, 0]));
    assert_eq!(records[0]["consumedPaths"], legacy);
    assert_eq!(records[0]["uncheckedPaths"], json!([]));
    const MISSING: &str = "ENTITY_MESH_MISSING_TEXT";
    assert_eq!(records[0]["diagnosticPaths"][MISSING], json!(["Text2"]));
    assert_eq!(
        records[1]["diagnosticPaths"][MISSING],
        json!(["back_text.messages[1]", "front_text.messages[2]"])
    );
    assert_eq!(
        records[1]["uncheckedPaths"],
        json!(["Text4", "back_text.messages[4]"])
    );
    let sign = &blocks["ids"]["minecraft:sign"];
    assert_eq!(sign["observed"], 2);
    assert_eq!(sign["uncheckedPaths"], records[1]["uncheckedPaths"]);
    let mut consumed = legacy.as_array().unwrap().clone();
    consumed.extend(records[1]["consumedPaths"].as_array().unwrap().clone());
    assert_eq!(sign["consumedPaths"], json!(consumed));
    assert!(!blocks.to_string().contains("private-"));
}

fn audit_with_assets(regions: &[Vec<u8>]) -> Value {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in [
        (
            "font/default.json",
            r#"{"providers":[{"type":"bitmap","file":"minecraft:font/a.png","ascent":7,"height":8,"chars":["A"]}]}"#,
        ),
        (
            "blockstates/stone.json",
            r#"{"variants":{"":{"model":"minecraft:block/stone"}}}"#,
        ),
        (
            "models/block/stone.json",
            r##"{"textures":{"all":"minecraft:font/a"},"elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{"up":{"texture":"#all"}}}]}"##,
        ),
        (
            "blockstates/moving_piston.json",
            r#"{"variants":{"":{"model":"minecraft:block/moving_piston"}}}"#,
        ),
        (
            "models/block/moving_piston.json",
            r#"{"textures":{"particle":"minecraft:font/a"}}"#,
        ),
    ] {
        let path = dir.path().join("assets/minecraft").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let image = dir.path().join("assets/minecraft/textures/font/a.png");
    fs::create_dir_all(image.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(fs::File::create(image).unwrap(), 8, 8);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255; 8 * 8 * 4]).unwrap();
    writer.finish().unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let scene = LitematicFile::parse_bytes(
        &litematic(7, None, 4903, &[], regions),
        &DecodeLimits::default(),
        &LitematicLimits::default(),
    )
    .unwrap()
    .into_scene()
    .unwrap();
    serde_json::to_value(blocks::BlockAudit::build(
        &scene,
        registry::Registry::default(),
        Some(&materials),
    ))
    .unwrap()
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
    let regions = [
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
    ];
    // Missing glyphs still execute the line decoder. A missing font snapshot
    // would skip it entirely, so supply an actual local font.
    let dir = tempfile::tempdir().unwrap();
    let fonts = dir.path().join("assets/minecraft/font");
    fs::create_dir_all(&fonts).unwrap();
    fs::write(
        fonts.join("default.json"),
        r#"{"providers":[{"type":"space","advances":{" ":4}}]}"#,
    )
    .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let scene = LitematicFile::parse_bytes(
        &litematic(7, None, 4903, &[], &regions),
        &DecodeLimits::default(),
        &LitematicLimits::default(),
    )
    .unwrap()
    .into_scene()
    .unwrap();
    let blocks = serde_json::to_value(blocks::BlockAudit::build(
        &scene,
        registry::Registry::default(),
        Some(&materials),
    ))
    .unwrap();
    assert_eq!(blocks["observed"], 3);
    assert!(!blocks.to_string().contains("private-"));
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
