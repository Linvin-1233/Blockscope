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

#[test]
fn repeated_posts_keep_the_same_samples_across_worker_counts() {
    use blockscope_mesh::{MeshPage, MeshStream};
    use std::ops::ControlFlow;

    let region = Region {
        name: "posts".into(),
        origin: [-17, 0, 3],
        size: [32; 3],
        data_version: 3700,
        palette: vec![BlockStateKey::simple("minecraft:oak_fence")],
        states: PackedIndices::from_values(1, &vec![0; 32usize.pow(3)]).unwrap(),
        block_entities: vec![],
        entities: vec![],
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    let snapshot = MaterialSnapshot::color_only(region.palette.clone()).unwrap();
    let scene = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    let draw = |threads, filtered: bool| {
        let options = crate::RenderOptions {
            width: 60,
            height: 60,
            padding: 0.,
            supersample: 1,
            threads,
            ..Default::default()
        };
        let mut renderer = StreamingRenderer::new(&scene, &options, None).unwrap();
        let owners = filtered.then(|| renderer.select_owners(&scene, &snapshot, true).unwrap());
        let visible: &dyn OwnerFilter = match &owners {
            Some(o) => o,
            None => &|_: [i64; 3]| true,
        };
        let mask: Vec<_> = (0..32i64.pow(3))
            .map(|i| visible.visible([i % 32 - 17, i / 1024, i / 32 % 32 + 3], 0, 0))
            .collect();
        let stream = MeshStream {
            scene: &scene,
            limits: &Default::default(),
            threads,
            options: Default::default(),
            progress: None,
        };
        let keep = renderer.model_face_filter();
        let result = stream
            .try_stream_visible_to(&snapshot, Some(&keep), visible, &mut |pages: Vec<
                MeshPage,
            >| {
                renderer.render_pages(&pages).unwrap();
                ControlFlow::<()>::Continue(())
            })
            .unwrap();
        assert!(result.is_continue());
        (mask, renderer.finish().unwrap().rgba)
    };
    let (mask, rgba) = draw(1, true);
    assert!(mask.iter().filter(|&&v| v).count() < mask.len() / 2);
    assert_eq!(rgba, draw(1, false).1);
    assert_eq!((mask, rgba), draw(4, true));
}
