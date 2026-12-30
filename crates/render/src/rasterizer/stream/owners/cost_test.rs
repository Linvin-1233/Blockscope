use super::*;
use blockscope_scene::{BlockStateKey, PackedIndices, Region};

fn stone_owners(side: usize, cells: &[u32], width: u32) -> bool {
    let region = Region {
        name: "checker".into(),
        origin: [0; 3],
        size: [side as u32; 3],
        data_version: 3700,
        palette: vec![
            BlockStateKey::simple("minecraft:air"),
            BlockStateKey::simple("minecraft:stone"),
        ],
        states: PackedIndices::from_values(1, cells).unwrap(),
        block_entities: vec![],
        entities: vec![],
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    let snapshot = MaterialSnapshot::color_only(region.palette.iter().cloned()).unwrap();
    let scene = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    let options = crate::RenderOptions {
        width,
        height: width,
        supersample: 1,
        ..Default::default()
    };
    let renderer = StreamingRenderer::new(&scene, &options, None).unwrap();
    renderer.visible_owners(&scene, &snapshot).is_some()
}

#[test]
fn a_small_checkerboard_skips_speculative_tracing() {
    let cells: Vec<_> = (0..32usize.pow(3))
        .map(|i| u32::from((i + i / 32 + i / 1024) % 2 == 0))
        .collect();
    assert!(!stone_owners(32, &cells, 384));
}

#[test]
fn scattered_interfaces_pay_for_tracing_but_a_solid_half_does_not() {
    let mut cells: Vec<_> = (0..96usize.pow(3))
        .map(|i| u32::from((i + i / 96 + i / 9216) % 2 == 0))
        .collect();
    assert!(stone_owners(96, &cells, 768));
    cells.sort_unstable();
    assert!(!stone_owners(96, &cells, 768));
}
