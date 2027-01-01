mod support;

use blockscope_core::{LitematicErrorCode, LitematicFile, LitematicLimits};
use blockscope_nbt::DecodeLimits;
use support::*;

fn input(version: i32, size: i32, lists: RegionLists, metadata: &[u8]) -> Vec<u8> {
    let region = region_with_palette_and_lists(
        "r",
        [2, 0, 0],
        [size, 1, 1],
        None,
        &[palette_entry("air")],
        &vec![0; (size.unsigned_abs() as usize).div_ceil(32)],
        &lists,
    );
    litematic(version, None, 3700, metadata, &[region])
}

#[test]
fn instance_keys_ignore_frame_anchors_and_discarded_book_pages() {
    let entities = (0..1024)
        .map(|i| {
            let tag = compound("tag", &string("pages", &format!("{i:03500}")));
            let item = compound(
                "Item",
                &[string("id", "minecraft:written_book"), tag].concat(),
            );
            let uuid = named(
                11,
                "UUID",
                &[4i32, 0, 0, 0, i].map(i32::to_be_bytes).concat(),
            );
            let pos = double_list("Pos", &[i as f64, 0., 0.]);
            let placement = if i % 3 == 2 { [pos, uuid] } else { [uuid, pos] };
            compound_payload(
                &[
                    string("id", "minecraft:item_frame"),
                    placement.concat(),
                    int("TileX", i),
                    int("TileY", i / 16),
                    int("TileZ", -i),
                    item,
                ]
                .concat(),
            )
        })
        .collect();
    let bytes = input(
        7,
        1,
        RegionLists {
            entities,
            ..Default::default()
        },
        &[],
    );
    let budget = DecodeLimits {
        max_total_bytes: 2 << 20,
        ..Default::default()
    };
    let file =
        LitematicFile::parse_for_render(&bytes, &budget, &LitematicLimits::default()).unwrap();
    assert_eq!(file.regions[0].instances.len(), 1024);
    assert_eq!(file.regions[0].instances[1].position, [1., 0., 0.]);
    assert_eq!(file.regions[0].instances[2].position, [2., 0., 0.]);
    assert_eq!(file.regions[0].instances[1023].position, [1023., 0., 0.]);
    assert_eq!(file.regions[0].entities.values.len(), 1);
}

#[test]
fn repeated_layers_before_dimensions_and_palette_fit_budget() {
    let region = compound(
        "r",
        &[
            long_array("BlockStates", &vec![0; 16384]),
            vec3i("Size", 32, 16384, 1),
            vec3i("Position", 0, 0, 0),
            list_of_compounds("BlockStatePalette", &[palette_entry("air")]),
        ]
        .concat(),
    );
    let bytes = litematic(7, None, 3700, &[], &[region]);
    let budget = DecodeLimits {
        max_total_bytes: 8192,
        ..Default::default()
    };
    let limits = LitematicLimits {
        compact_layers: true,
        ..Default::default()
    };
    for parse in [LitematicFile::parse_for_render, LitematicFile::parse_bytes] {
        assert_eq!(
            parse(&bytes, &budget, &limits).unwrap().regions[0].block_state_repetitions,
            16384
        );
    }
}

#[test]
fn replay_keeps_the_last_deferred_block_states() {
    let region = compound(
        "r",
        &[
            long_array("BlockStates", &vec![0; 16384]),
            long_array("BlockStates", &vec![1; 16384]),
            vec3i("Size", 32, 16384, 1),
            vec3i("Position", 0, 0, 0),
            list_of_compounds(
                "BlockStatePalette",
                &[palette_entry("air"), palette_entry("stone")],
            ),
        ]
        .concat(),
    );
    let bytes = litematic(7, None, 3700, &[], &[region]);
    let limits = LitematicLimits {
        compact_layers: true,
        ..Default::default()
    };
    for parse in [LitematicFile::parse_for_render, LitematicFile::parse_bytes] {
        let file = parse(&bytes, &DecodeLimits::default(), &limits).unwrap();
        assert_eq!(&file.regions[0].block_states[..], &[1]);
        assert_eq!(file.regions[0].block_state_repetitions, 16384);
    }
}

#[test]
fn replay_charges_known_arrays_before_reading_truncated_payloads() {
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;

    let first = compound("a", &long_array("BlockStates", &vec![0; 16384]));
    let second = region("b", [0; 3], [32, 1, 16384], None, &vec![0; 16384]);
    let bytes = litematic(7, None, 3700, &[], &[first, second]);
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    // Keep the second input window full so EOF is discovered during the array read.
    encoder.write_all(&bytes[..bytes.len() - 100]).unwrap();
    let input = encoder.finish().unwrap();
    let budget = DecodeLimits {
        max_total_bytes: 20000,
        ..Default::default()
    };
    let limits = LitematicLimits {
        compact_layers: true,
        ..Default::default()
    };
    for parse in [LitematicFile::parse_for_render, LitematicFile::parse_bytes] {
        let error = parse(&input, &budget, &limits).unwrap_err();
        assert!(error.message.starts_with("NBT_LIMIT_EXCEEDED:"), "{error}");
    }
}

fn check_positions(version: i32, size: i32, record: Vec<u8>) {
    let bytes = input(
        version,
        size,
        RegionLists {
            entities: vec![record; 1024],
            ..Default::default()
        },
        &[],
    );
    let limits = LitematicLimits::default();
    let nbt = DecodeLimits::default();
    let full = LitematicFile::parse_bytes(&bytes, &nbt, &limits)
        .unwrap()
        .into_scene()
        .unwrap();
    let compact = LitematicFile::parse_for_render(&bytes, &nbt, &limits)
        .unwrap()
        .into_scene()
        .unwrap();
    assert_eq!(full.entity_count(0), 1024);
    assert_eq!(compact.entity_count(0), full.entity_count(0));
    assert_eq!(
        compact.entity_instances[0][0].position,
        full.regions[0].entities[0].local_pos
    );
}

#[test]
fn compact_negative_extent_uses_accepted_raw_position() {
    check_positions(7, -30_000_002, entity("pig", [-2., 0., 0.], [0.; 2]));
}

#[test]
fn compact_v1_falls_back_to_inner_position() {
    check_positions(
        1,
        1,
        compound_payload(
            &[
                double_list("Pos", &[f64::NAN; 3]),
                named(10, "EntityData", &entity("pig", [1.; 3], [0.; 2])),
            ]
            .concat(),
        ),
    );
}

#[test]
fn render_validates_metadata_type() {
    let bytes = input(7, 1, RegionLists::default(), &int("Name", 1));
    assert_eq!(
        LitematicFile::parse_for_render(
            &bytes,
            &DecodeLimits::default(),
            &LitematicLimits::default()
        )
        .unwrap_err()
        .code,
        LitematicErrorCode::InvalidMetadata
    );
}

#[test]
fn render_validates_skipped_tick_count() {
    let bytes = input(
        7,
        1,
        RegionLists {
            pending_block_ticks: vec![vec![0]],
            ..Default::default()
        },
        &[],
    );
    let limits = LitematicLimits {
        max_pending_ticks: 0,
        ..Default::default()
    };
    assert_eq!(
        LitematicFile::parse_for_render(&bytes, &DecodeLimits::default(), &limits)
            .unwrap_err()
            .code,
        LitematicErrorCode::ResourceLimit
    );
}
