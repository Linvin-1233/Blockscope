use super::*;

#[test]
fn fallback_texture_rules_cover_common_shapes() {
    let state = BlockStateKey::simple("minecraft:oak_stairs");
    assert_eq!(
        fallback_texture_name(&state, FaceDirection::Up, false).as_deref(),
        Some("block/oak_planks")
    );

    let state = BlockStateKey::simple("minecraft:stone_brick_wall");
    assert_eq!(
        fallback_texture_name(&state, FaceDirection::North, false).as_deref(),
        Some("block/stone_bricks")
    );

    for (wall, texture, viewer_texture) in [
        ("minecraft:brick_wall", "block/brick", "block/bricks"),
        (
            "minecraft:deepslate_tile_wall",
            "block/deepslate_tile",
            "block/deepslate_tiles",
        ),
    ] {
        let state = BlockStateKey::simple(wall);
        assert_eq!(
            fallback_texture_name(&state, FaceDirection::North, false).as_deref(),
            Some(texture)
        );
        assert_eq!(
            fallback_texture_name(&state, FaceDirection::North, true).as_deref(),
            Some(viewer_texture)
        );
    }

    let state = BlockStateKey::simple("minecraft:white_stained_glass_pane");
    assert_eq!(
        fallback_texture_name(&state, FaceDirection::North, false).as_deref(),
        Some("block/white_stained_glass")
    );
}
