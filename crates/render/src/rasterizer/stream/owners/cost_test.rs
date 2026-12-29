use super::*;
use blockscope_scene::{BlockStateKey, PackedIndices, Region};

#[test]
fn a_checkerboard_without_guaranteed_faces_skips_speculative_tracing() {
    let cells: Vec<_> = (0..32usize.pow(3))
        .map(|i| u32::from((i + i / 32 + i / 1024) % 2 == 0))
        .collect();
    let region = Region {
        name: "checker".into(),
        origin: [0; 3],
        size: [32; 3],
        data_version: 3700,
        palette: vec![
            BlockStateKey::simple("minecraft:air"),
            BlockStateKey::simple("minecraft:stone"),
        ],
        states: PackedIndices::from_values(1, &cells).unwrap(),
        block_entities: vec![],
        entities: vec![],
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    let snapshot = MaterialSnapshot::color_only(region.palette.iter().cloned()).unwrap();
    let scene = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    let options = crate::RenderOptions {
        width: 384,
        height: 384,
        supersample: 1,
        ..Default::default()
    };
    let renderer = StreamingRenderer::new(&scene, &options, None).unwrap();
    assert!(renderer.visible_owners(&scene, &snapshot).is_none());
}
