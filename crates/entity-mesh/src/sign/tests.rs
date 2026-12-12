use super::*;
use blockscope_scene::{BlockEntity, BlockStateKey, PackedIndices};

#[test]
fn later_lines_require_an_in_bounds_sign_block() {
    let mut data = NbtCompound::default();
    data.insert("Text2".into(), NbtValue::String("saved".into()));
    let region = Region {
        name: "test".into(),
        origin: [4, 5, 6],
        size: [2, 1, 1],
        data_version: 3700,
        palette: vec![
            BlockStateKey::simple("minecraft:chest"),
            BlockStateKey::simple("minecraft:oak_sign"),
        ],
        states: PackedIndices::from_values(2, &[0, 1]).unwrap(),
        block_entities: vec![BlockEntity {
            id: "custom".into(),
            local_pos: [0; 3],
            data,
        }],
        entities: vec![],
        pending_fluid_tick_count: 0,
        pending_block_tick_count: 0,
    };
    let mut scene = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    for (x, expected) in [(0, false), (1, true), (2, false)] {
        scene.regions[0].block_entities[0].local_pos[0] = x;
        assert_eq!(has_sign_text_with_legacy_lines(&scene), expected);
    }
}
