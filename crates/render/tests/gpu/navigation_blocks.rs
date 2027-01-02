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
fn empty_box_jumps_reach_thin_layers_from_both_sides() {
    if PageResidencySession::warm_up_gpu().is_err() {
        return;
    }
    let (_pack, materials) = materials();
    let blocks = || {
        vec![
            region("low", [0; 3], [3, 1, 3], &["minecraft:stone"], &[0; 9]),
            region("high", [8, 6, 8], [2, 1, 2], &["minecraft:stone"], &[0; 4]),
        ]
    };
    let dense = scene(blocks());
    // Empty corners force the tiled index and long diagonal runs without
    // changing the camera, voxel geometry or lighting.
    let mut padded = blocks();
    padded.push(region("lo", [-257; 3], [1; 3], &["minecraft:air"], &[0]));
    padded.push(region("hi", [257; 3], [1; 3], &["minecraft:air"], &[0]));
    let sparse = scene(padded);
    let render = |world: &blockscope_scene::Scene| {
        let nav = NavigationScene::new(world, &materials, MeshLimits::default()).unwrap();
        let mut view = RenderOptions {
            width: 272,
            height: 224,
            supersample: 1,
            render_bounds: Some(dense.bounds),
            sphere_fit: true,
            ..Default::default()
        };
        let mut session = nav.open(&view).unwrap();
        assert!(!session.is_overview());
        [(0., 0.), (45., 30.), (225., 37.), (90., 75.)].map(|(yaw, elevation)| {
            view.yaw = yaw;
            view.elevation = elevation;
            session.render_frame_no_readback(&view).unwrap();
            let frame = session.readback_frame().unwrap();
            let alpha: Vec<_> = frame.rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
            assert!(alpha.iter().any(|&a| a != 0));
            alpha
        })
    };
    assert!(render(&dense) == render(&sparse), "missing sparse layer");
}

#[test]
fn projected_groups_match_static_masks_after_turning_the_camera() {
    if PageResidencySession::warm_up_gpu().is_err() {
        return;
    }
    let pack = tempfile::tempdir().unwrap();
    support::pack(pack.path());
    let assets = pack.path().join("assets/minecraft");
    // Six separated rods cross the 32-face boundary. The last one extends
    // into the next cell; its visibility must survive an axial reversal.
    let rods = (0..6)
        .map(|i| {
            let x = i * 3;
            format!(
                r##"{{"from":[{x},1,4],"to":[{},15,12],"faces":{{
                "west":{{"texture":"#all"}},"east":{{"texture":"#all"}},
                "down":{{"texture":"#all"}},"up":{{"texture":"#all"}},
                "north":{{"texture":"#all"}},"south":{{"texture":"#all"}}}}}}"##,
                x + 2
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    std::fs::write(
        assets.join("models/block/test_cube.json"),
        format!(r#"{{"textures":{{"all":"block/test_texture"}},"elements":[{rods}]}}"#),
    )
    .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let rods = || region("rods", [0; 3], [1; 3], &["minecraft:stone"], &[0]);
    let bounds = scene(vec![rods()]).bounds;
    let render = |span| {
        // An air-only extension changes the traversal index, not the image.
        let world = scene(vec![
            rods(),
            region("far", [span, 0, 0], [1; 3], &["minecraft:air"], &[0]),
        ]);
        let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
        let mut view = RenderOptions {
            width: 224,
            height: 224,
            supersample: 1,
            render_bounds: Some(bounds),
            sphere_fit: true,
            ..Default::default()
        };
        let mut session = nav.open(&view).unwrap();
        assert!(!session.is_overview());
        [(0., 0.), (90., 0.), (45., 30.), (180., 0.), (0., 0.)].map(|(yaw, elevation)| {
            view.yaw = yaw;
            view.elevation = elevation;
            session.render_frame_no_readback(&view).unwrap();
            let frame = session.readback_frame().unwrap();
            assert!(frame.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
            frame.rgba
        })
    };
    assert!(render(128) == render(1024), "projected face was lost");
}

#[test]
fn large_opaque_tree_keeps_glass_only_in_front_of_the_visible_entity() {
    if PageResidencySession::warm_up_gpu().is_err() {
        return;
    }
    let (pack, _) = materials();
    let assets = pack.path().join("assets/minecraft");
    std::fs::write(
        assets.join("blockstates/blue_stained_glass.json"),
        r#"{"variants":{"":{"model":"block/blue"}}}"#,
    )
    .unwrap();
    std::fs::write(
        assets.join("models/block/blue.json"),
        r#"{"parent":"block/cube_all","textures":{"all":"block/blue"}}"#,
    )
    .unwrap();
    let glass = |alpha| {
        let file = std::fs::File::create(assets.join("textures/block/blue.png")).unwrap();
        let mut encoder = png::Encoder::new(file, 16, 16);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[0, 0, 255, alpha].repeat(256))
            .unwrap();
        writer.finish().unwrap();
        let mut source = AssetSource::new();
        source.add_dir(pack.path()).unwrap();
        MaterialSet::open(source).unwrap()
    };

    let render = |large, count: usize, materials: &MaterialSet| {
        let depth = (5 + 2 * count).max(7);
        let mut cells = vec![0; 9 * depth];
        cells[9 + 4] = 1;
        for i in 0..count {
            cells[(5 + 2 * i) * 9 + 4] = 1;
        }
        let mut r = region(
            "window",
            [0; 3],
            [9, 1, depth as u32],
            &["minecraft:air", "minecraft:blue_stained_glass"],
            &cells,
        );
        let mut visible = display("minecraft:stone", 1.);
        visible.local_pos = [4., 0., 3.];
        r.entities.push(visible);
        if large {
            // Cross 65,536 opaque faces with cubes outside the magnified view.
            r.entities
                .extend(vec![display("minecraft:stone", 0.125); 10_923]);
        }
        let world = scene(vec![r]);
        let nav = NavigationScene::new(&world, materials, MeshLimits::default()).unwrap();
        // At 736² every ray crossing the 17 sheets also overflows the
        // clipped replay list. Repainting bands must preserve all channels.
        let size = if count >= 16 { 736 } else { 272 };
        let mut view = RenderOptions {
            width: size,
            height: size,
            supersample: 1,
            render_bounds: Some(world.bounds),
            sphere_fit: true,
            camera_zoom: Some(if depth > 7 { 160. } else { 40. }),
            elevation: 0.,
            ..Default::default()
        };
        let mut session = nav.open(&view).unwrap();
        [0., 180., 0.].map(|yaw| {
            view.yaw = yaw;
            session.render_frame_no_readback(&view).unwrap();
            let rgba = session.readback_frame().unwrap().rgba;
            assert!(rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
            rgba
        })
    };
    let blue = glass(160);
    let single = render(false, 0, &blue);
    let double = render(false, 1, &blue);
    assert!(single[0] != double[0] && single[1] == double[1]);
    assert!(single == render(true, 0, &blue), "entity depth lost");
    assert!(double == render(true, 1, &blue), "glass replay lost");

    // Thin glass leaves a visible contribution after the 16th sheet.
    // The full-screen replay must advance the cursor into a second window.
    let thin = glass(8);
    let seventeen = render(false, 17, &thin);
    assert!(seventeen[0] != render(false, 16, &thin)[0]);
    assert!(seventeen == render(true, 17, &thin), "second window lost");
}

#[test]
fn crowded_tile_and_partial_lists_match_full_tree_after_rotation() {
    if PageResidencySession::warm_up_gpu().is_err() {
        return;
    }
    let (pack, _) = materials();
    let states = pack.path().join("assets/minecraft/blockstates");
    std::fs::copy(
        states.join("stone.json"),
        states.join("blue_stained_glass.json"),
    )
    .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let mut cells = vec![0; 32 * 8 * 8];
    cells[15] = 1;
    let mut r = region(
        "boxes",
        [0; 3],
        [32, 8, 8],
        &["minecraft:air", "minecraft:blue_stained_glass"],
        &cells,
    );
    // Repeated tiny boxes at one end exceed 96 candidates. A single
    // foreground face there must not disappear, and the other tiles must
    // not retain stale references after a camera change.
    for i in 0..10_924 {
        let mut item = display("minecraft:stone", 0.125);
        item.local_pos = if i < 110 {
            [2., 3., 3. + f64::from(i) / 64.]
        } else {
            [
                4. + f64::from(i % 64) * 0.375,
                f64::from(i / 64 % 16) * 0.5,
                f64::from(i / 1024) * 0.5,
            ]
        };
        r.entities.push(item);
    }
    for x in [2., 12., 20., 29.] {
        let mut item = display("minecraft:stone", 1.);
        item.local_pos = [x, 3., 6.];
        r.entities.push(item);
    }
    let world = scene(vec![r]);
    let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
    let mut view = RenderOptions {
        width: 385,
        height: 185,
        supersample: 1,
        sphere_fit: true,
        ..Default::default()
    };
    // Only the first session can consume the compact capture.
    let mut compact = nav.open(&view).unwrap();
    let mut reference = nav.open(&view).unwrap();
    for (yaw, elevation) in [(0., 0.), (153., 24.), (315., 30.), (0., 0.)] {
        view.yaw = yaw;
        view.elevation = elevation;
        compact.render_frame_no_readback(&view).unwrap();
        reference.render_frame_no_readback(&view).unwrap();
        let pixels = reference.readback_frame().unwrap().rgba;
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        assert!(
            compact.readback_frame().unwrap().rgba == pixels,
            "yaw {yaw}"
        );
    }
}

#[test]
fn projected_glass_replays_the_entire_frame_when_the_list_fills() {
    let catalog = ColorBlockCatalog::from_json_str(
        r##"{"blocks":{
        "minecraft:gold_block":{"color":"#ebce37"},
        "minecraft:blue_stained_glass":{"color":"#0000f030","layer":"translucent"}
    }}"##,
    )
    .unwrap();
    // Five isolated sheets require replay. Air keeps the volume out of the
    // stacked-glass renderer. Both queue sizes must see the same background.
    let mut cells = vec![0; 48];
    cells[0] = 1;
    for z in [2, 4, 6, 8, 10] {
        cells[z] = 2;
    }
    let world = scene(vec![region(
        "sheets",
        [0; 3],
        [1, 1, 48],
        &[
            "minecraft:air",
            "minecraft:gold_block",
            "minecraft:blue_stained_glass",
        ],
        &cells,
    )]);
    let limits = MeshLimits::default();
    let mesh = build_mesh(&world, &catalog, &limits).unwrap();
    for size in [128, 320] {
        let options = RenderOptions {
            width: size,
            height: size,
            yaw: 0.,
            elevation: 0.,
            camera_zoom: Some(100.),
            supersample: 1,
            backend: RenderBackend::Cpu,
            ..Default::default()
        };
        let cpu = render_mesh(&world, &mesh, &options).unwrap();
        assert!(cpu.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        let mesher = PageMesher::new(&world, &catalog, &limits, Default::default()).unwrap();
        let mut session = match PageResidencySession::new_navigation(
            mesher,
            &world,
            &options,
            None,
            64,
            16 << 20,
            64,
        ) {
            Ok(s) => s,
            Err(e) if e.code == RenderErrorCode::BackendUnavailable => return,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(session.navigation_cell_size(), Some(1));
        session.render_frame_no_readback(&options).unwrap();
        let gpu = session.readback_frame().unwrap();
        assert!(
            cpu.rgba
                .iter()
                .zip(&gpu.rgba)
                .all(|(&a, &b)| a.abs_diff(b) <= 1),
            "lost glass or background at {size} pixels per side"
        );
    }
}

#[test]
fn stacked_glass_keeps_every_sheet_in_one_cell_even_on_queue_overflow() {
    if PageResidencySession::warm_up_gpu().is_err() {
        return;
    }
    let pack = tempfile::tempdir().unwrap();
    support::pack(pack.path());
    let assets = pack.path().join("assets/minecraft");
    std::fs::copy(
        assets.join("blockstates/stone.json"),
        assets.join("blockstates/blue_stained_glass.json"),
    )
    .unwrap();
    let file = std::fs::File::create(assets.join("textures/block/test_texture.png")).unwrap();
    let mut encoder = png::Encoder::new(file, 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let row = [[240, 0, 0, 102].repeat(8), [0, 0, 240, 102].repeat(8)].concat();
    writer.write_image_data(&row.repeat(16)).unwrap();
    writer.finish().unwrap();

    // Two hits arrive back-to-front. A third in the same cell requires the
    // stable sorter, including when every pixel in a large viewport needs it.
    for planes in [&[3, 12][..], &[3, 12, 8]] {
        let faces = planes
            .iter()
            .map(|z| {
                let u = if *z == 12 { 10 } else { 2 };
                format!(
                    r##"{{"from":[0,0,{z}],"to":[16,16,{z}],"faces":{{
                        "south":{{"texture":"#all","uv":[{u},0,{},16]}}}}}}"##,
                    u + 4
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        std::fs::write(
            assets.join("models/block/test_cube.json"),
            format!(r#"{{"textures":{{"all":"block/test_texture"}},"elements":[{faces}]}}"#),
        )
        .unwrap();
        let mut source = AssetSource::new();
        source.add_dir(pack.path()).unwrap();
        let materials = MaterialSet::open(source).unwrap();
        let world = scene(vec![region(
            "sheets",
            [0; 3],
            [1; 3],
            &["minecraft:blue_stained_glass"],
            &[0],
        )]);
        let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
        for size in [96, 320] {
            let view = RenderOptions {
                width: size,
                height: size,
                yaw: 0.,
                elevation: 0.,
                camera_zoom: Some(8.),
                supersample: 1,
                ..Default::default()
            };
            let mut session = nav.open(&view).unwrap();
            session.render_frame_no_readback(&view).unwrap();
            let frame = session.readback_frame().unwrap();
            let alpha = (255. * (1. - 0.6_f64.powi(planes.len() as i32))).round() as u8;
            assert!(
                frame
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| p[3] == alpha && p[2] > p[0]),
                "front blue sheet or rear red sheets lost at {size}: {:?}",
                &frame.rgba[..4]
            );
        }
    }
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
