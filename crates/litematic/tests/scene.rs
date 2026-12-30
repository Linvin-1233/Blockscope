mod support;

use blockscope_core::{LitematicFile, LitematicLimits};
use blockscope_nbt::DecodeLimits;
use blockscope_scene::DiagnosticCode;
use support::*;

fn metadata(enclosing_size: [i32; 3], total_blocks: i64) -> Vec<u8> {
    let mut children = Vec::new();
    children.extend(string("Name", "scene"));
    children.extend(vec3i(
        "EnclosingSize",
        enclosing_size[0],
        enclosing_size[1],
        enclosing_size[2],
    ));
    children.extend(int("RegionCount", 2));
    children.extend(long("TotalVolume", 3));
    children.extend(long("TotalBlocks", total_blocks));
    children
}

fn parse(bytes: &[u8]) -> blockscope_scene::Scene {
    LitematicFile::parse_bytes(bytes, &DecodeLimits::default(), &LitematicLimits::default())
        .unwrap()
        .into_scene()
        .unwrap()
}

fn two_regions() -> Vec<Vec<u8>> {
    let first = region_with_palette(
        "a",
        [0, 0, 0],
        [2, 1, 1],
        None,
        &[
            palette_entry("minecraft:air"),
            palette_entry("minecraft:stone"),
        ],
        &[4],
    );
    let second = region("b", [10, 0, 0], [1, 1, 1], None, &[0]);
    vec![first, second]
}

#[test]
fn builds_scene_statistics_and_bounds() {
    let bytes = litematic(7, None, 3700, &metadata([11, 1, 1], 1), &two_regions());
    let scene = parse(&bytes);

    assert_eq!(scene.metadata.name.as_deref(), Some("scene"));
    assert_eq!(scene.metadata.litematic_version, 7);
    assert_eq!(scene.bounds.min, [0, 0, 0]);
    assert_eq!(scene.bounds.max_exclusive, [11, 1, 1]);
    assert_eq!(scene.bounds.size(), [11, 1, 1]);
    assert_eq!(scene.regions.len(), 2);
    assert_eq!(scene.statistics.volume, 3);
    assert_eq!(scene.statistics.air, 2);
    assert_eq!(scene.statistics.non_air, 1);
    assert_eq!(
        scene
            .statistics
            .blocks
            .get(&blockscope_scene::BlockStateKey::simple("minecraft:stone")),
        Some(&1)
    );
    assert!(
        !scene
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::MetadataMismatch)
    );
}

#[test]
fn old_cauldron_level_only_changes_for_rendering() {
    let palette = ["0", "2"]
        .map(|level| palette_entry_with_properties("minecraft:cauldron", &[("level", level)]));
    let region = region_with_palette("main", [0; 3], [2, 1, 1], None, &palette, &[4]);
    let bytes = litematic(5, None, 2586, &string("Name", "cauldrons"), &[region]);
    assert_eq!(
        parse(&bytes).regions[0].palette[1].canonical(),
        "minecraft:cauldron[level=2]"
    );
    let scene = LitematicFile::parse_bytes(
        &bytes,
        &DecodeLimits::default(),
        &LitematicLimits::default(),
    )
    .unwrap()
    .into_render_scene()
    .unwrap();
    let states = &scene.regions[0].palette;
    assert_eq!(states[1].canonical(), "minecraft:water_cauldron[level=2]");
    assert_eq!(states[0].canonical(), "minecraft:cauldron");
}

#[test]
fn scene_fills_only_missing_vanilla_palette_properties() {
    let palette = [
        palette_entry("minecraft:quartz_pillar"),
        palette_entry_with_properties("minecraft:oak_stairs", &[("facing", "west")]),
        palette_entry_with_properties("minecraft:deepslate", &[("axis", "invalid")]),
        palette_entry("custom:quartz_pillar"),
    ];
    let region = region_with_palette("main", [0; 3], [4, 1, 1], None, &palette, &[0xe4]);
    let bytes = litematic(7, None, 3465, &string("Name", "defaults"), &[region]);
    let scene = LitematicFile::parse_bytes(
        &bytes,
        &DecodeLimits::default(),
        &LitematicLimits::default(),
    )
    .unwrap()
    .into_render_scene()
    .unwrap();
    let states = &scene.regions[0].palette;
    assert_eq!(states[0].canonical(), "minecraft:quartz_pillar[axis=y]");
    assert_eq!(
        states[1].canonical(),
        "minecraft:oak_stairs[facing=west,half=bottom,shape=straight,waterlogged=false]"
    );
    assert_eq!(states[2].canonical(), "minecraft:deepslate[axis=invalid]");
    assert_eq!(states[3].canonical(), "custom:quartz_pillar");
}

#[test]
fn repeated_inventory_text_preserves_the_full_hash_under_budget() {
    let mut pages = vec![8, 0, 0, 0, 32];
    for _ in 0..32 {
        pages.extend(4096u16.to_be_bytes());
        pages.extend([b'x'; 4096]);
    }
    let items = list_of_compounds("Items", &[compound_payload(&named(9, "pages", &pages))]);
    let tile = compound_payload(
        &[
            string("id", "minecraft:barrel"),
            int("x", 0),
            int("y", 0),
            int("z", 0),
            items,
        ]
        .concat(),
    );
    let region = region_with_palette_and_lists(
        "main",
        [0; 3],
        [1; 3],
        None,
        &[palette_entry("minecraft:barrel")],
        &[0],
        &RegionLists {
            tile_entities: vec![tile],
            ..Default::default()
        },
    );
    let bytes = litematic(6, None, 3465, &[], &[region]);
    let limits = LitematicLimits {
        compact_layers: true,
        ..Default::default()
    };
    let budget = DecodeLimits {
        max_total_bytes: 16384,
        ..Default::default()
    };
    let compact = LitematicFile::parse_bytes(&bytes, &budget, &limits)
        .unwrap()
        .into_scene()
        .unwrap();
    assert_eq!(compact.statistics.block_entities, 1);
    assert_eq!(compact.scene_hash(), parse(&bytes).scene_hash());
    let mut changed = bytes;
    let last = changed.iter().rposition(|&b| b == b'x').unwrap();
    changed[last] = b'y';
    assert!(LitematicFile::parse_bytes(&changed, &budget, &limits).is_err());
}

#[test]
fn repeated_layers_fit_the_retained_budget_and_keep_the_scene_hash() {
    let layer = [0x5555_5555_5555_5555, 1, 0];
    let mut words = layer.repeat(8192);
    let fixture = |words: &[i64]| {
        let region = region_with_palette(
            "stack",
            [0; 3],
            [32, 8192, 3],
            None,
            &[palette_entry("air"), palette_entry("stone")],
            words,
        );
        litematic(7, None, 3700, &[], &[region])
    };
    let limits = LitematicLimits {
        compact_layers: true,
        ..Default::default()
    };
    let budget = DecodeLimits {
        max_total_bytes: 8192,
        ..Default::default()
    };
    let bytes = fixture(&words);
    let expected = parse(&bytes);
    let compact = LitematicFile::parse_bytes(&bytes, &budget, &limits)
        .unwrap()
        .into_scene()
        .unwrap();
    assert_eq!(compact.scene_hash(), expected.scene_hash());
    assert_eq!(compact.statistics.non_air, 33 * 8192);
    let states = &compact.regions[0].states;
    assert_eq!(states.get(states.volume() - 64), 1);
    assert_eq!(states.get(states.volume() - 63), 0);
    *words.last_mut().unwrap() = 1;
    let changed = fixture(&words);
    assert!(LitematicFile::parse_for_render(&changed, &budget, &limits).is_err());
    let scene = LitematicFile::parse_for_render(&changed, &DecodeLimits::default(), &limits)
        .unwrap()
        .into_scene()
        .unwrap();
    assert_eq!(scene.statistics.non_air, 33 * 8192 + 1);
}

#[test]
fn zero_padded_block_states_keep_the_scene_hash() {
    let palette = [
        palette_entry("minecraft:air"),
        palette_entry("minecraft:stone"),
    ];
    let packed = region_with_palette("main", [0, 0, 0], [2, 1, 1], None, &palette, &[4]);
    let padded = region_with_palette("main", [0, 0, 0], [2, 1, 1], None, &palette, &[4, 0, 0, 0]);
    let packed = parse(&litematic(
        7,
        None,
        3700,
        &string("Name", "padded"),
        &[packed],
    ));
    let padded = parse(&litematic(
        7,
        None,
        3700,
        &string("Name", "padded"),
        &[padded],
    ));

    assert_eq!(packed.scene_hash(), padded.scene_hash());
}

#[test]
fn reports_metadata_mismatch() {
    let bytes = litematic(7, None, 3700, &metadata([11, 1, 1], 999), &two_regions());
    let scene = parse(&bytes);

    assert!(
        scene
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::MetadataMismatch)
    );
}

#[test]
fn reports_enclosing_size_mismatch() {
    let bytes = litematic(7, None, 3700, &metadata([99, 1, 1], 1), &two_regions());
    let scene = parse(&bytes);

    assert!(
        scene
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::MetadataMismatch)
    );
}

#[test]
fn reports_empty_region() {
    let empty = region("empty", [0, 0, 0], [2, 1, 1], None, &[0]);
    let bytes = litematic(7, None, 3700, &metadata([2, 1, 1], 0), &[empty]);
    let scene = parse(&bytes);

    assert!(
        scene
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::EmptyRegion)
    );
}

#[test]
fn reports_region_overlap() {
    let first = region("a", [0, 0, 0], [2, 1, 1], None, &[0]);
    let second = region("b", [0, 0, 0], [2, 1, 1], None, &[0]);
    let bytes = litematic(7, None, 3700, &metadata([2, 1, 1], 0), &[first, second]);
    let scene = parse(&bytes);

    assert!(
        scene
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::RegionOverlap)
    );
}

#[test]
fn reports_old_data_version() {
    let bytes = litematic(7, None, 1139, &metadata([11, 1, 1], 1), &two_regions());
    let scene = parse(&bytes);

    assert!(
        scene
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::UnsupportedDataVersion)
    );
}
