use super::*;

#[test]
fn oversized_disjoint_regions_skip_full_page_enumeration() {
    if PageResidencySession::warm_up_gpu().is_err() {
        return;
    }
    let (_pack, materials) = materials();
    let mut r = region("solid", [0; 3], [1; 3], &["minecraft:stone"], &[0]);
    r.size = [1024, 256, 1024];
    r.states = blockscope_scene::PackedIndices::from_pattern(2, vec![0], 1 << 28, 1 << 23).unwrap();
    let extra = region(
        "extra",
        [1024, 0, 0],
        [1; 3],
        &["minecraft:gold_block"],
        &[0],
    );
    let world = scene(vec![r, extra]);
    // Enumerating even a second page would exceed this limit.
    let limits = MeshLimits {
        max_pages: 1,
        ..Default::default()
    };
    let nav = NavigationScene::new(&world, &materials, limits).unwrap();
    assert!(nav.open(&RenderOptions::default()).unwrap().is_overview());
}

#[test]
fn large_uniform_volume_keeps_the_exact_index() {
    if PageResidencySession::warm_up_gpu().is_err() {
        return;
    }
    let (_pack, materials) = materials();
    let mut r = region("solid", [0; 3], [1; 3], &["minecraft:stone"], &[0]);
    r.size = [1024, 256, 1024];
    r.states = blockscope_scene::PackedIndices::from_pattern(2, vec![0], 1 << 28, 1 << 23).unwrap();
    let world = scene(vec![r]);
    let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
    let session = nav.open(&RenderOptions::default()).unwrap();
    assert!(!session.is_overview(), "uniform tiles fit the exact index");
}

#[test]
fn overview_uses_the_same_voxel_across_region_boundaries() {
    if PageResidencySession::warm_up_gpu().is_err() {
        return;
    }
    let (_pack, materials) = materials();
    let render = |regions| {
        let world = scene(regions);
        let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
        let view = RenderOptions {
            width: 512,
            height: 128,
            supersample: 1,
            elevation: 75.,
            yaw: 0.,
            ..Default::default()
        };
        let mut session = nav.open(&view).unwrap();
        assert!(session.is_overview());
        session.render_frame_no_readback(&view).unwrap();
        session.readback_frame().unwrap().rgba
    };
    let palette = ["minecraft:stone", "minecraft:gold_block"];
    let layer = 16384 * 64;
    let mut cells = vec![0; layer * 2];
    cells[layer..].fill(1);
    let reference = render(vec![region(
        "both",
        [0; 3],
        [16384, 2, 64],
        &palette,
        &cells,
    )]);
    assert!(reference.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
    let split = render(vec![
        region("top", [0, 1, 0], [16384, 1, 64], &palette, &cells[layer..]),
        region("bottom", [0; 3], [16384, 1, 64], &palette, &cells[..layer]),
    ]);
    assert!(split == reference, "region order changed overview color");
}

#[test]
fn offscreen_block_preserves_the_entire_zoomed_wall() {
    if PageResidencySession::warm_up_gpu().is_err() {
        return;
    }
    if std::env::var_os("TEST_WALL_CHILD").is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "navigation_blocks::offscreen_block_preserves_the_entire_zoomed_wall",
                "--nocapture",
            ])
            .env("TEST_WALL_CHILD", "1")
            .env("BLOCKSCOPE_RESIDENCY_TRACE", "1")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{log}");
        assert_eq!(log.matches("navigation frame split").count(), 0, "{log}");
        return;
    }
    let (_pack, materials) = materials();
    let render = |depth: usize| {
        let mut cells = vec![0; 608 * 48 * depth];
        for layer in cells.chunks_exact_mut(608 * depth) {
            layer[..608].fill(1);
        }
        cells[381 * 608] = 1;
        cells[(depth - 1) * 608] = 1;
        let world = scene(vec![region(
            "wall",
            [0; 3],
            [608, 48, depth as u32],
            &["minecraft:air", "minecraft:stone"],
            &cells,
        )]);
        let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
        let view = RenderOptions {
            width: 3840,
            height: 2160,
            supersample: 1,
            yaw: 0.,
            elevation: 0.,
            camera_zoom: Some(16.),
            ..Default::default()
        };
        let mut session = nav.open(&view).unwrap();
        session.render_frame_no_readback(&view).unwrap();
        let frame = session.readback_frame().unwrap().rgba;
        session
            .render_frame_no_readback(&RenderOptions { yaw: 0.75, ..view })
            .unwrap();
        frame
    };
    let reference = render(382);
    assert!(reference.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
    assert!(render(383) == reference, "offscreen stone changed the wall");
}
