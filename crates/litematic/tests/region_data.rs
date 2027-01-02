mod support;

use blockscope_core::{
    LitematicError, LitematicErrorCode, LitematicFile, LitematicLimits, RegionData,
};
use blockscope_nbt::{DecodeLimits, NbtValue};
use blockscope_scene::{DiagnosticCode, DiagnosticSeverity};
use support::*;

fn parse_region(
    size: [i32; 3],
    palette: &[Vec<u8>],
    block_states: &[i64],
) -> Result<RegionData, LitematicError> {
    let region = region_with_palette("main", [0, 0, 0], size, None, palette, block_states);
    let bytes = litematic(7, None, 3700, &string("Name", "data"), &[region]);
    let file = LitematicFile::parse_bytes(
        &bytes,
        &DecodeLimits::default(),
        &LitematicLimits::default(),
    )?;
    file.regions.into_iter().next().unwrap().into_data()
}

fn parse_region_with_lists(
    format_version: i32,
    size: [i32; 3],
    lists: &RegionLists,
) -> Result<RegionData, LitematicError> {
    parse_region_with_lists_and_limits(format_version, size, lists, &LitematicLimits::default())
}

fn parse_region_with_lists_and_limits(
    format_version: i32,
    size: [i32; 3],
    lists: &RegionLists,
    limits: &LitematicLimits,
) -> Result<RegionData, LitematicError> {
    let region = region_with_palette_and_lists(
        "main",
        [0, 0, 0],
        size,
        None,
        &[palette_entry("minecraft:air")],
        &[0],
        lists,
    );
    let bytes = litematic(
        format_version,
        None,
        3700,
        &string("Name", "data"),
        &[region],
    );
    let file = LitematicFile::parse_bytes(&bytes, &DecodeLimits::default(), limits)?;
    file.regions.into_iter().next().unwrap().into_data()
}

fn block_entity(id: &str, position: [i32; 3]) -> Vec<u8> {
    let mut children = Vec::new();
    children.extend(string("id", id));
    children.extend(int("x", position[0]));
    children.extend(int("y", position[1]));
    children.extend(int("z", position[2]));
    children.extend(string("CustomName", "test"));
    compound_payload(&children)
}

fn block_entity_without_id(position: [i32; 3]) -> Vec<u8> {
    let mut children = Vec::new();
    children.extend(int("x", position[0]));
    children.extend(int("y", position[1]));
    children.extend(int("z", position[2]));
    compound_payload(&children)
}

fn v1_block_entity(id: &str, position: [i32; 3]) -> Vec<u8> {
    let mut tile_children = Vec::new();
    tile_children.extend(string("id", id));
    let tile_nbt = compound_payload(&tile_children);

    let mut wrapper = Vec::new();
    wrapper.extend(named(10, "TileNBT", &tile_nbt));
    wrapper.extend(int("x", position[0]));
    wrapper.extend(int("y", position[1]));
    wrapper.extend(int("z", position[2]));
    compound_payload(&wrapper)
}

#[test]
fn decodes_palette_and_packed_indices() {
    let palette = [
        palette_entry("minecraft:air"),
        palette_entry("minecraft:stone"),
    ];
    let data = parse_region([2, 1, 1], &palette, &[4]).unwrap();

    assert_eq!(data.palette.len(), 2);
    assert_eq!(data.palette[0].canonical(), "minecraft:air");
    assert_eq!(data.palette[1].canonical(), "minecraft:stone");
    assert_eq!(data.states.bits(), 2);
    assert_eq!(data.states.get(0), 0);
    assert_eq!(data.states.get(1), 1);
}

#[test]
fn normalizes_namespace_and_sorts_properties() {
    let palette = [palette_entry_with_properties(
        "oak_stairs",
        &[("half", "bottom"), ("facing", "east")],
    )];
    let data = parse_region([1, 1, 1], &palette, &[0]).unwrap();

    assert_eq!(data.palette[0].name, "minecraft:oak_stairs");
    assert_eq!(
        data.palette[0].canonical(),
        "minecraft:oak_stairs[facing=east,half=bottom]"
    );
}

#[test]
fn all_air_region_decodes() {
    let data = parse_region([2, 3, 4], &[palette_entry("minecraft:air")], &[0]).unwrap();

    assert_eq!(data.states.volume(), 24);
    assert!(data.states.iter().all(|value| value == 0));
}

#[test]
fn rejects_invalid_palette_index() {
    let palette = [
        palette_entry("minecraft:air"),
        palette_entry("minecraft:stone"),
    ];
    let error = parse_region([2, 1, 1], &palette, &[12]).unwrap_err();

    assert_eq!(error.code, LitematicErrorCode::InvalidPaletteIndex);
}

#[test]
fn rejects_block_state_length_mismatch() {
    let palette = [
        palette_entry("minecraft:air"),
        palette_entry("minecraft:stone"),
    ];
    let error = parse_region([33, 1, 1], &palette, &[0]).unwrap_err();

    assert_eq!(error.code, LitematicErrorCode::BlockStateDataLengthMismatch);
}

#[test]
fn accepts_zero_padded_block_states() {
    let palette = [
        palette_entry("minecraft:air"),
        palette_entry("minecraft:stone"),
    ];
    let data = parse_region([2, 1, 1], &palette, &[4, 0, 0, 0]).unwrap();

    assert_eq!(data.states.get(0), 0);
    assert_eq!(data.states.get(1), 1);
    assert!(data.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == DiagnosticCode::BlockStatePaddingIgnored
            && diagnostic.severity == DiagnosticSeverity::Warning
    }));
}

#[test]
fn rejects_nonzero_padded_block_states() {
    let palette = [
        palette_entry("minecraft:air"),
        palette_entry("minecraft:stone"),
    ];
    let error = parse_region([2, 1, 1], &palette, &[4, 0, 1]).unwrap_err();

    assert_eq!(error.code, LitematicErrorCode::BlockStateDataLengthMismatch);
}

#[test]
fn rejects_missing_block_name() {
    let mut children = Vec::new();
    children.extend(compound("Properties", &string("facing", "east")));
    let entry = compound_payload(&children);

    let error = parse_region([1, 1, 1], &[entry], &[0]).unwrap_err();
    assert_eq!(error.code, LitematicErrorCode::UnsupportedPaletteFormat);
}

#[test]
fn rejects_bad_property_type() {
    let mut property_children = Vec::new();
    property_children.extend(int("facing", 1));
    let mut children = Vec::new();
    children.extend(string("Name", "minecraft:oak_stairs"));
    children.extend(compound("Properties", &property_children));
    let entry = compound_payload(&children);

    let error = parse_region([1, 1, 1], &[entry], &[0]).unwrap_err();
    assert_eq!(error.code, LitematicErrorCode::InvalidPalette);
}

#[test]
fn rejects_invalid_resource_location() {
    let error = parse_region([1, 1, 1], &[palette_entry("bad name")], &[0]).unwrap_err();
    assert_eq!(error.code, LitematicErrorCode::UnsupportedPaletteFormat);

    let error = parse_region([1, 1, 1], &[palette_entry("a:b:c")], &[0]).unwrap_err();
    assert_eq!(error.code, LitematicErrorCode::UnsupportedPaletteFormat);
}

#[test]
fn parses_modern_block_entity() {
    let mut lists = RegionLists::default();
    lists
        .tile_entities
        .push(block_entity("minecraft:chest", [1, 0, 1]));

    let data = parse_region_with_lists(7, [2, 2, 2], &lists).unwrap();

    assert_eq!(data.block_entities.len(), 1);
    let entity = &data.block_entities[0];
    assert_eq!(entity.local_pos, [1, 0, 1]);
    assert_eq!(entity.id, "minecraft:chest");
    assert_eq!(
        entity.data.get("CustomName"),
        Some(&NbtValue::String("test".into()))
    );
    assert!(
        data.diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code == DiagnosticCode::EmptyRegion)
    );
}

#[test]
fn parses_v1_block_entity() {
    let mut lists = RegionLists::default();
    lists
        .tile_entities
        .push(v1_block_entity("minecraft:chest", [0, 1, 0]));

    let data = parse_region_with_lists(1, [2, 2, 2], &lists).unwrap();

    assert_eq!(data.block_entities.len(), 1);
    assert_eq!(data.block_entities[0].local_pos, [0, 1, 0]);
    assert_eq!(data.block_entities[0].id, "minecraft:chest");
}

#[test]
fn parses_block_entity_pos_list_fallback() {
    let mut children = Vec::new();
    children.extend(string("id", "minecraft:chest"));
    children.extend(int_list("Pos", &[1, 0, 1]));
    let entity = compound_payload(&children);

    let mut lists = RegionLists::default();
    lists.tile_entities.push(entity);

    let data = parse_region_with_lists(7, [2, 2, 2], &lists).unwrap();
    assert_eq!(data.block_entities[0].local_pos, [1, 0, 1]);
}

#[test]
fn drops_out_of_bounds_block_entity() {
    let mut lists = RegionLists::default();
    lists
        .tile_entities
        .push(block_entity("minecraft:chest", [5, 0, 0]));

    let data = parse_region_with_lists(7, [2, 2, 2], &lists).unwrap();

    assert!(data.block_entities.is_empty());
    assert!(
        data.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::OutOfBoundsBlockEntity)
    );
}

#[test]
fn duplicate_block_entity_last_wins() {
    let mut lists = RegionLists::default();
    lists
        .tile_entities
        .push(block_entity("minecraft:chest", [0, 0, 0]));
    lists
        .tile_entities
        .push(block_entity("minecraft:barrel", [0, 0, 0]));

    let data = parse_region_with_lists(7, [2, 2, 2], &lists).unwrap();

    assert_eq!(data.block_entities.len(), 1);
    assert_eq!(data.block_entities[0].id, "minecraft:barrel");
    assert!(
        data.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::DuplicateBlockEntity)
    );
}

#[test]
fn missing_block_entity_id_is_diagnostic() {
    let mut lists = RegionLists::default();
    lists.tile_entities.push(block_entity_without_id([0, 0, 0]));

    let data = parse_region_with_lists(7, [2, 2, 2], &lists).unwrap();

    assert_eq!(data.block_entities.len(), 1);
    assert_eq!(data.block_entities[0].id, "unknown");
    assert!(
        data.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::MissingBlockEntityId)
    );
}

#[test]
fn skips_only_block_entities_without_a_valid_position() {
    let nested = block_entity("minecraft:sign", [0, 0, 0]);
    let missing = compound_payload(&named(10, "components", &nested));
    for version in [1, 7] {
        let mut lists = RegionLists::default();
        let valid = if version == 1 {
            lists
                .tile_entities
                .push(compound_payload(&named(10, "TileNBT", &missing)));
            v1_block_entity("minecraft:chest", [1, 0, 0])
        } else {
            lists.tile_entities.push(missing.clone());
            block_entity("minecraft:chest", [1, 0, 0])
        };
        lists.tile_entities.push(valid);

        let data = parse_region_with_lists(version, [2, 2, 2], &lists).unwrap();
        assert_eq!(data.block_entities.len(), 1);
        assert_eq!(data.block_entities[0].id, "minecraft:chest");
        assert!(data.diagnostics.iter().any(|d| {
            d.code.as_str() == "MISSING_BLOCK_ENTITY_POSITION"
                && d.severity == DiagnosticSeverity::Warning
        }));
    }
}

#[test]
fn rejects_block_entity_count_limit() {
    let mut lists = RegionLists::default();
    for _ in 0..9 {
        lists
            .tile_entities
            .push(block_entity("minecraft:chest", [0, 0, 0]));
    }

    let error = parse_region_with_lists_and_limits(7, [2, 2, 2], &lists, &LitematicLimits::small())
        .unwrap_err();

    assert_eq!(error.code, LitematicErrorCode::BlockEntityLimitExceeded);
}

#[test]
fn parses_entities_and_counts_pending_ticks() {
    let mut lists = RegionLists::default();
    lists.entities.push(entity(
        "minecraft:armor_stand",
        [0.5, 0.0, 0.5],
        [90.0, 0.0],
    ));
    lists.pending_block_ticks.push(compound_payload(&[]));
    lists.pending_fluid_ticks.push(compound_payload(&[]));

    let data = parse_region_with_lists(7, [1, 1, 1], &lists).unwrap();

    assert_eq!(data.entities.len(), 1);
    assert_eq!(data.entities[0].id, "minecraft:armor_stand");
    assert_eq!(data.entities[0].local_pos, [0.5, 0.0, 0.5]);
    assert_eq!(data.pending_block_tick_count, 1);
    assert_eq!(data.pending_fluid_tick_count, 1);
    assert!(
        data.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::PendingTicksIgnored)
    );
}

#[test]
fn parses_modern_entity_fields() {
    let mut children = Vec::new();
    children.extend(string("id", "minecraft:armor_stand"));
    children.extend(double_list("Pos", &[1.25, 2.0, 0.75]));
    children.extend(float_list("Rotation", &[45.0, 10.0]));
    children.extend(double_list("Motion", &[0.0, -0.0784, 0.0]));
    children.extend(string("CustomName", "guard"));

    let mut lists = RegionLists::default();
    lists.entities.push(compound_payload(&children));

    let data = parse_region_with_lists(7, [1, 1, 1], &lists).unwrap();
    let entity = &data.entities[0];

    assert_eq!(entity.id, "minecraft:armor_stand");
    assert_eq!(entity.local_pos, [1.25, 2.0, 0.75]);
    assert_eq!(entity.rotation, [45.0, 10.0]);
    assert_eq!(entity.motion, Some([0.0, -0.0784, 0.0]));
    assert_eq!(
        entity.data.get("CustomName"),
        Some(&NbtValue::String("guard".to_string()))
    );
}

#[test]
fn parses_v1_entity_wrapper() {
    let mut entity_data = Vec::new();
    entity_data.extend(string("id", "minecraft:pig"));
    entity_data.extend(float_list("Rotation", &[180.0, 0.0]));

    let mut wrapper = Vec::new();
    wrapper.extend(double_list("Pos", &[1.0, 0.0, 2.0]));
    wrapper.extend(named(10, "EntityData", &compound_payload(&entity_data)));

    let mut lists = RegionLists::default();
    lists.entities.push(compound_payload(&wrapper));

    let data = parse_region_with_lists(1, [1, 1, 1], &lists).unwrap();
    let entity = &data.entities[0];

    assert_eq!(entity.id, "minecraft:pig");
    assert_eq!(entity.local_pos, [1.0, 0.0, 2.0]);
    assert_eq!(entity.rotation, [180.0, 0.0]);
    assert!(entity.motion.is_none());
}

#[test]
fn v1_entity_position_falls_back_to_entity_data() {
    let mut entity_data = Vec::new();
    entity_data.extend(string("id", "minecraft:cow"));
    entity_data.extend(double_list("Pos", &[2.0, 0.0, 0.0]));

    let mut wrapper = Vec::new();
    wrapper.extend(named(10, "EntityData", &compound_payload(&entity_data)));

    let mut lists = RegionLists::default();
    lists.entities.push(compound_payload(&wrapper));

    let data = parse_region_with_lists(1, [1, 1, 1], &lists).unwrap();

    assert_eq!(data.entities[0].id, "minecraft:cow");
    assert_eq!(data.entities[0].local_pos, [2.0, 0.0, 0.0]);
}

#[test]
fn v1_entity_uses_wrapper_position_first() {
    let mut entity_data = Vec::new();
    entity_data.extend(string("id", "minecraft:sheep"));
    entity_data.extend(double_list("Pos", &[2.0, 0.0, 0.0]));

    let mut wrapper = Vec::new();
    wrapper.extend(double_list("Pos", &[1.0, 0.0, 0.0]));
    wrapper.extend(named(10, "EntityData", &compound_payload(&entity_data)));

    let mut lists = RegionLists::default();
    lists.entities.push(compound_payload(&wrapper));

    let data = parse_region_with_lists(1, [1, 1, 1], &lists).unwrap();

    assert_eq!(data.entities[0].local_pos, [1.0, 0.0, 0.0]);
}

#[test]
fn v1_entity_uses_wrapper_id_when_data_has_no_id() {
    let mut entity_data = Vec::new();
    entity_data.extend(double_list("Pos", &[0.5, 0.0, 0.5]));

    let mut wrapper = Vec::new();
    wrapper.extend(string("id", "minecraft:slime"));
    wrapper.extend(named(10, "EntityData", &compound_payload(&entity_data)));

    let mut lists = RegionLists::default();
    lists.entities.push(compound_payload(&wrapper));

    let data = parse_region_with_lists(1, [1, 1, 1], &lists).unwrap();

    assert_eq!(data.entities[0].id, "minecraft:slime");
}

#[test]
fn missing_entity_id_is_diagnostic() {
    let mut children = Vec::new();
    children.extend(double_list("Pos", &[0.5, 0.0, 0.5]));

    let mut lists = RegionLists::default();
    lists.entities.push(compound_payload(&children));

    let data = parse_region_with_lists(7, [1, 1, 1], &lists).unwrap();

    assert_eq!(data.entities[0].id, "minecraft:unknown");
    assert!(
        data.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::MissingEntityId)
    );
}

#[test]
fn drops_entities_with_invalid_positions() {
    let missing = Vec::new();

    let mut short = Vec::new();
    short.extend(double_list("Pos", &[0.0, 0.0]));

    let mut not_finite = Vec::new();
    not_finite.extend(double_list("Pos", &[f64::NAN, 0.0, 0.0]));

    let mut lists = RegionLists::default();
    lists.entities.push(compound_payload(&missing));
    lists.entities.push(compound_payload(&short));
    lists.entities.push(compound_payload(&not_finite));

    let data = parse_region_with_lists(7, [1, 1, 1], &lists).unwrap();

    assert!(data.entities.is_empty());
    assert_eq!(
        data.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == DiagnosticCode::InvalidEntity)
            .count(),
        3
    );
}

#[test]
fn invalid_optional_entity_fields_use_defaults() {
    let mut children = Vec::new();
    children.extend(string("id", "minecraft:zombie"));
    children.extend(double_list("Pos", &[0.5, 0.0, 0.5]));
    children.extend(float_list("Rotation", &[90.0]));
    children.extend(double_list("Motion", &[1.0, 2.0]));

    let mut lists = RegionLists::default();
    lists.entities.push(compound_payload(&children));

    let data = parse_region_with_lists(7, [1, 1, 1], &lists).unwrap();
    let entity = &data.entities[0];

    assert_eq!(entity.rotation, [0.0, 0.0]);
    assert!(entity.motion.is_none());
    assert_eq!(
        data.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == DiagnosticCode::InvalidEntity)
            .count(),
        2
    );
}

#[test]
fn preserves_duplicate_entity_positions_and_order() {
    let mut lists = RegionLists::default();
    lists
        .entities
        .push(entity("minecraft:armor_stand", [0.5, 0.0, 0.5], [0.0, 0.0]));
    lists
        .entities
        .push(entity("minecraft:pig", [0.5, 0.0, 0.5], [0.0, 0.0]));

    let data = parse_region_with_lists(7, [1, 1, 1], &lists).unwrap();

    assert_eq!(data.entities.len(), 2);
    assert_eq!(data.entities[0].id, "minecraft:armor_stand");
    assert_eq!(data.entities[1].id, "minecraft:pig");
}

#[test]
fn normalizes_entity_positions_for_negative_sizes() {
    let mut lists = RegionLists::default();
    lists.entities.push(entity(
        "minecraft:armor_stand",
        [-4.0, 0.0, 0.0],
        [0.0, 0.0],
    ));
    lists
        .entities
        .push(entity("minecraft:pig", [-0.5, 0.0, 0.0], [0.0, 0.0]));

    let region = region_with_palette_and_lists(
        "main",
        [10, 0, 0],
        [-5, 1, 1],
        None,
        &[palette_entry("minecraft:air")],
        &[0],
        &lists,
    );
    let bytes = litematic(7, None, 3700, &string("Name", "data"), &[region]);
    let file = LitematicFile::parse_bytes(
        &bytes,
        &DecodeLimits::default(),
        &LitematicLimits::default(),
    )
    .unwrap();
    let data = file
        .regions
        .into_iter()
        .next()
        .unwrap()
        .into_data()
        .unwrap();

    assert_eq!(data.entities[0].local_pos[0], 0.0);
    assert_eq!(data.entities[1].local_pos[0], 3.5);
}

#[test]
fn keeps_entities_outside_block_bounds() {
    let mut lists = RegionLists::default();
    lists
        .entities
        .push(entity("minecraft:painting", [5.5, 0.0, 0.5], [0.0, 0.0]));

    let data = parse_region_with_lists(7, [1, 1, 1], &lists).unwrap();

    assert_eq!(data.entities.len(), 1);
    assert_eq!(data.entities[0].local_pos, [5.5, 0.0, 0.5]);
}

#[test]
fn drops_entities_beyond_the_coordinate_limit() {
    let mut lists = RegionLists::default();
    lists.entities.push(entity(
        "minecraft:armor_stand",
        [1001.0, 0.0, 0.0],
        [0.0, 0.0],
    ));

    let data = parse_region_with_lists_and_limits(7, [1, 1, 1], &lists, &LitematicLimits::small())
        .unwrap();

    assert!(data.entities.is_empty());
    assert!(
        data.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::InvalidEntity)
    );
}

#[test]
fn v1_entity_without_entity_data_is_invalid() {
    let mut wrapper = Vec::new();
    wrapper.extend(double_list("Pos", &[0.5, 0.0, 0.5]));

    let mut lists = RegionLists::default();
    lists.entities.push(compound_payload(&wrapper));

    let data = parse_region_with_lists(1, [1, 1, 1], &lists).unwrap();

    assert!(data.entities.is_empty());
    assert!(
        data.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::InvalidEntity)
    );
}
