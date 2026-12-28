#![cfg(feature = "gpu")]

mod support;

use blockscope_mesh::{ColorBlockCatalog, MeshLimits, PageMesher, Rgba, build_mesh};
use blockscope_render::{
    Background, PageResidencySession, RenderBackend, RenderErrorCode, RenderOptions, render_mesh,
};
use support::{region, scene};

fn open<'a>(
    scene: &'a blockscope_scene::Scene,
    options: &RenderOptions,
    budget: u64,
) -> Option<PageResidencySession<'a>> {
    let mesher = PageMesher::new(
        scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        Default::default(),
    )
    .unwrap();
    match PageResidencySession::new(mesher, scene, options, None, 4, budget, 4) {
        Ok(session) => Some(session),
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping residency translucency: {error}");
            None
        }
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn residency_keeps_glass_ice_and_fluid_coverage_at_four_yaws() {
    let scene = scene(vec![region(
        "translucent",
        [0, 0, 0],
        [3, 1, 1],
        &["minecraft:glass", "minecraft:ice", "minecraft:water"],
        &[0, 1, 2],
    )]);
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let mesh = build_mesh(&scene, &catalog, &limits).unwrap();
    let mut options = RenderOptions {
        width: 128,
        height: 96,
        supersample: 1,
        sphere_fit: true,
        backend: RenderBackend::Cpu,
        ..Default::default()
    };
    let mesher = PageMesher::new(&scene, &catalog, &limits, Default::default()).unwrap();
    let mut session =
        match PageResidencySession::new(mesher, &scene, &options, None, 4, 16 * 1024 * 1024, 4) {
            Ok(session) => session,
            Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
                eprintln!("skipping residency translucency: {error}");
                return;
            }
            Err(error) => panic!("{error}"),
        };
    for yaw in [45.0, 135.0, 225.0, 315.0] {
        options.yaw = yaw;
        let expected = render_mesh(&scene, &mesh, &options).unwrap();
        let actual = session.render_frame(&options).unwrap();
        assert_eq!(actual.statistics.missing_pages, 0);
        assert!(actual.statistics.translucent_triangles > 0);
        assert_eq!(
            session.vertex_buffer_binds_per_frame(),
            2,
            "compact glass/ice and off-grid fluid must both draw"
        );
        let mut covered = 0;
        for (cpu, gpu) in expected
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.rgba.as_chunks::<4>().0)
        {
            assert_eq!(cpu[3] > 0, gpu[3] > 0, "coverage at yaw {yaw}");
            covered += usize::from(cpu[3] > 0);
        }
        assert!(
            covered > 100,
            "the comparison must draw translucent surfaces"
        );
    }
}

#[test]
fn residency_upload_diagnostics_reconcile_stream_and_cache_bytes() {
    let scene = scene(vec![region(
        "layers",
        [0, 0, 0],
        [3, 1, 1],
        &["minecraft:stone", "minecraft:glass", "minecraft:water"],
        &[0, 1, 2],
    )]);
    let options = RenderOptions {
        width: 96,
        height: 96,
        supersample: 1,
        ..Default::default()
    };
    let Some(mut session) = open(&scene, &options, PageResidencySession::min_class_bytes()) else {
        return;
    };
    session.set_upload_diagnostics_enabled(true);
    session.enable_ram_geometry(1 << 20).unwrap();
    while !session
        .prepare_ram_geometry(std::time::Duration::ZERO)
        .unwrap()
    {}
    let first = session.render_frame(&options).unwrap();
    assert_eq!(first.statistics.missing_pages, 0);
    let streamed = first.statistics.streamed_geometry_bytes;
    let cached = first.statistics.cache_upload_bytes;
    let first = session.residency_upload_diagnostics();
    let cache = [first.opaque_cache, first.translucent_cache];
    let stream = [first.opaque_stream, first.translucent_stream];
    for layer in cache.into_iter().chain(stream) {
        assert_eq!(
            layer.compact_bytes + layer.fallback_bytes,
            layer.vertex_bytes
        );
    }
    assert_eq!(
        cache.iter().map(|layer| layer.vertex_bytes).sum::<u64>(),
        cached
    );
    assert_eq!(
        stream.iter().map(|layer| layer.vertex_bytes).sum::<u64>(),
        streamed
    );
    assert_eq!(first.host_bytes, cached + streamed + first.origin_bytes);
    assert!(first.host_bytes > cached + streamed);
    let second = session.render_frame(&options).unwrap();
    assert_eq!(second.statistics.missing_pages, 0);
    let streamed = second.statistics.streamed_geometry_bytes;
    let cached = second.statistics.cache_upload_bytes;
    let second = session.residency_upload_diagnostics();
    assert_eq!(
        second.opaque_cache.vertex_bytes + second.translucent_cache.vertex_bytes,
        cached
    );
    assert_eq!(
        second.opaque_stream.vertex_bytes + second.translucent_stream.vertex_bytes,
        streamed
    );
    assert_eq!(second.host_bytes, cached + streamed + second.origin_bytes);
    if streamed != 0 {
        assert!(second.repeated_stream_bytes > 0);
        assert!(second.repeated_stream_bytes <= streamed);
    }
}

#[test]
fn residency_budget_admits_both_layers_or_neither() {
    let scene = scene(vec![region(
        "mixed",
        [0, 0, 0],
        [2, 1, 1],
        &["minecraft:stone", "minecraft:glass"],
        &[0, 1],
    )]);
    let options = RenderOptions {
        width: 96,
        height: 96,
        supersample: 1,
        ..Default::default()
    };
    // Each layer needs an 8 KiB compact class. An opaque-only budget must
    // leave this page missing instead of drawing only its stone half.
    let Some(mut session) = open(&scene, &options, PageResidencySession::min_class_bytes()) else {
        return;
    };
    for _ in 0..2 {
        let frame = session.render_frame(&options).unwrap();
        assert_eq!(frame.statistics.missing_pages, 1);
        assert_eq!(frame.statistics.resident_pages, 0);
        assert_eq!(session.resident_bytes(), 0);
        assert_eq!(session.record_bytes(), 0);
        assert!(
            frame
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 0)
        );
    }
    let Some(mut enough) = open(
        &scene,
        &options,
        2 * PageResidencySession::min_class_bytes(),
    ) else {
        return;
    };
    let frame = enough.render_frame(&options).unwrap();
    assert_eq!(frame.statistics.missing_pages, 0);
    assert!(frame.statistics.opaque_triangles > 0);
    assert!(frame.statistics.translucent_triangles > 0);
    assert_eq!(
        enough.resident_bytes(),
        2 * PageResidencySession::min_class_bytes()
    );
    assert_eq!(enough.vertex_buffer_binds_per_frame(), 2);
}

#[test]
fn residency_profiling_preserves_frames_and_can_be_disabled() {
    let scene = scene(vec![region(
        "profile",
        [0, 0, 0],
        [3, 1, 1],
        &["minecraft:stone", "minecraft:glass", "minecraft:water"],
        &[0, 1, 2],
    )]);
    let mut options = RenderOptions {
        width: 128,
        height: 96,
        supersample: 1,
        ..Default::default()
    };
    let Some(mut session) = open(&scene, &options, 16 << 20) else {
        return;
    };
    let expected = session.render_frame(&options).unwrap();
    let timed = session.set_gpu_timing_enabled(true);
    for _ in 0..3 {
        let actual = session.render_frame(&options).unwrap();
        assert_eq!(actual.rgba, expected.rgba);
        assert!(actual.statistics.gpu.total_us > 0);
        assert_eq!(actual.statistics.gpu.gpu_time_source == "timestamp", timed);
        if actual.statistics.gpu.gpu_time_source == "timestamp" {
            assert!(actual.statistics.gpu.gpu_frame_us > 0);
            assert!(actual.statistics.gpu.gpu_frame_us >= actual.statistics.gpu.gpu_opaque_us);
            assert!(actual.statistics.gpu.gpu_frame_us >= actual.statistics.gpu.gpu_translucent_us);
        }
    }
    options.yaw = 135.0;
    session.render_frame_no_readback(&options).unwrap();
    session.wait_for_gpu().unwrap();
    session.set_gpu_timing_enabled(false);
    let actual = session.render_frame(&options).unwrap();
    assert_eq!(actual.statistics.gpu.gpu_time_source, "wall_clock");
    assert_eq!(actual.statistics.gpu.gpu_frame_us, 0);
}

#[test]
fn residency_draw_bundles_match_direct_draws_after_camera_and_cache_changes() {
    let scene = scene(vec![
        region(
            "near",
            [0, 0, 0],
            [3, 1, 1],
            &["minecraft:stone", "minecraft:glass", "minecraft:water"],
            &[0, 1, 2],
        ),
        region(
            "far",
            [64, 0, 0],
            [3, 1, 1],
            &["minecraft:oak_stairs", "minecraft:glass", "minecraft:water"],
            &[0, 1, 2],
        ),
    ]);
    let mut options = RenderOptions {
        width: 128,
        height: 96,
        supersample: 1,
        sphere_fit: true,
        ..Default::default()
    };
    let Some(mut session) = open(&scene, &options, 64 << 10) else {
        return;
    };
    session.enable_ram_geometry(4 << 20).unwrap();
    while !session
        .prepare_ram_geometry(std::time::Duration::from_secs(1))
        .unwrap()
    {}
    for (yaw, zoom, target) in [
        (45.0, 1.0, [32.0, 0.0, 0.0]),
        (135.0, 8.0, [65.0, 0.0, 0.0]),
        (225.0, 8.0, [1.0, 0.0, 0.0]),
        (315.0, 1.0, [32.0, 0.0, 0.0]),
    ] {
        options.yaw = yaw;
        options.camera_zoom = Some(zoom);
        options.camera_target = Some(target);
        session.set_draw_bundles_enabled(false);
        let expected = session.render_frame(&options).unwrap();
        session.set_draw_bundles_enabled(true);
        for _ in 0..3 {
            let actual = session.render_frame(&options).unwrap();
            assert_eq!(actual.statistics.missing_pages, 0);
            assert_eq!(actual.rgba, expected.rgba, "yaw {yaw}, zoom {zoom}");
        }
    }
}

#[test]
fn resident_orbit_matches_direct_across_axis_crossings_and_selection_changes() {
    let world = scene(
        [-32, 0, 32, 64]
            .into_iter()
            .map(|x| {
                region(
                    &format!("mixed{x}"),
                    [x, 0, 0],
                    [5, 1, 1],
                    &[
                        "minecraft:stone",
                        "minecraft:glass",
                        "minecraft:water",
                        "minecraft:ice",
                        "minecraft:oak_leaves",
                    ],
                    &[0, 1, 2, 3, 4],
                )
            })
            .collect(),
    );
    let mut options = RenderOptions {
        width: 256,
        height: 128,
        supersample: 1,
        sphere_fit: true,
        ..Default::default()
    };
    let Some(mut direct) = open(&world, &options, 32 << 20) else {
        return;
    };
    let Some(mut cached) = open(&world, &options, 32 << 20) else {
        return;
    };
    direct.set_draw_bundles_enabled(false);
    cached.enable_ram_geometry(4 << 20).unwrap();
    while !cached
        .prepare_ram_geometry(std::time::Duration::ZERO)
        .unwrap()
    {}
    for (index, (yaw, elevation, target)) in [
        (45., 30., None),
        (50., 20., None),
        (0., 0., None),
        (90., -15., None),
        (135., -30., None),
        (225., 15., None),
        (315., 45., None),
        (315., 45., Some([-31., 0., 0.])),
        (315., 45., Some([65., 0., 0.])),
        (315., 45., None),
    ]
    .into_iter()
    .enumerate()
    {
        options.background = if index % 2 == 0 {
            Background::Transparent
        } else {
            Background::Solid(Rgba::new(30, 60, 90, 128))
        };
        options.yaw = yaw;
        options.elevation = elevation;
        options.camera_target = target;
        options.camera_zoom = target.map(|_| 12.);
        let expected = direct.render_frame(&options).unwrap();
        let actual = cached.render_frame(&options).unwrap();
        let stats = &actual.statistics;
        assert_eq!(stats.missing_pages, 0);
        assert_eq!(stats.streamed_geometry_bytes, 0);
        if index == 0 {
            assert_eq!(stats.resident_pages, 4);
            assert!(stats.opaque_triangles > 0 && stats.translucent_triangles > 0);
        } else {
            assert_eq!(stats.cache_upload_bytes, 0);
        }
        assert_eq!(stats.visible_quads, expected.statistics.visible_quads);
        assert_eq!(stats.pages_drawn, expected.statistics.pages_drawn);
        assert_eq!(stats.opaque_triangles, expected.statistics.opaque_triangles);
        assert_eq!(stats.cutout_triangles, expected.statistics.cutout_triangles);
        assert_eq!(
            stats.translucent_triangles,
            expected.statistics.translucent_triangles
        );
        assert_eq!(
            actual.rgba, expected.rgba,
            "{yaw} / {elevation} / {target:?}"
        );
    }
}

#[test]
fn residency_translucent_eviction_reuses_budget_and_host_cache() {
    let scene = scene(vec![
        region("near", [0, 0, 0], [1, 1, 1], &["minecraft:ice"], &[0]),
        region("far", [64, 0, 0], [1, 1, 1], &["minecraft:ice"], &[0]),
    ]);
    let mut options = RenderOptions {
        width: 96,
        height: 96,
        supersample: 1,
        sphere_fit: true,
        camera_target: Some([0.5, 0.5, 0.5]),
        camera_zoom: Some(8.0),
        ..Default::default()
    };
    let Some(mut session) = open(&scene, &options, PageResidencySession::min_class_bytes()) else {
        return;
    };
    session.set_upload_diagnostics_enabled(true);
    let first = session.render_frame(&options).unwrap();
    assert_eq!(first.statistics.missing_pages, 0);
    assert!(first.statistics.translucent_triangles > 0);
    let bytes = session.resident_bytes();
    options.camera_target = Some([64.5, 0.5, 0.5]);
    let away = session.render_frame(&options).unwrap();
    assert_eq!(away.statistics.missing_pages, 0);
    assert!(away.statistics.evicted_pages > 0);
    assert_eq!(session.resident_bytes(), bytes);
    options.camera_target = Some([0.5, 0.5, 0.5]);
    let returned = session.render_frame(&options).unwrap();
    assert_eq!(returned.rgba, first.rgba);
    assert!(returned.statistics.host_cache_hits > 0);
    let upload = session.residency_upload_diagnostics();
    assert!(upload.reloads > 0);
    assert!(upload.reload_bytes > 0);
    assert!(upload.reload_interval_frames > 0);
    assert_eq!(session.resident_bytes(), bytes);
    assert_eq!(session.record_bytes(), 6 * 32);
}

#[test]
fn residency_reports_each_drawn_layer_separately() {
    let scene = scene(vec![region(
        "layers",
        [0, 0, 0],
        [3, 1, 1],
        &["minecraft:stone", "minecraft:oak_leaves", "minecraft:glass"],
        &[0, 1, 2],
    )]);
    let options = RenderOptions {
        width: 96,
        height: 96,
        supersample: 1,
        ..Default::default()
    };
    let Some(mut session) = open(&scene, &options, 1024 * 1024) else {
        return;
    };
    let frame = session.render_frame(&options).unwrap();
    let stats = frame.statistics;
    assert!(stats.opaque_triangles > 0);
    assert!(stats.cutout_triangles > 0);
    assert!(stats.translucent_triangles > 0);
    assert_eq!(
        stats.triangles,
        stats.opaque_triangles + stats.cutout_triangles + stats.translucent_triangles
    );
}

#[test]
fn full_still_spans_a_one_page_budget_and_blends_separated_layers_over_stone() {
    let scene = scene(vec![
        region("back", [0, 0, 0], [1; 3], &["minecraft:stone"], &[0]),
        region("middle", [0, 0, 16], [1; 3], &["minecraft:ice"], &[0]),
        region(
            "front",
            [0, 0, 32],
            [1; 3],
            &["minecraft:red_stained_glass"],
            &[0],
        ),
    ]);
    let mut options = RenderOptions {
        width: 128,
        height: 128,
        supersample: 1,
        yaw: 0.0,
        elevation: 0.0,
        ..Default::default()
    };
    let unit = PageResidencySession::min_class_bytes();
    let Some(mut full) = open(&scene, &options, 4 * unit) else {
        return;
    };
    let Some(mut limited) = open(&scene, &options, unit) else {
        return;
    };
    let first = limited.render_frame(&options).unwrap();
    assert!(first.statistics.missing_pages > 0);
    // Interrupt a partially accumulated image, then return to the original camera.
    assert!(limited.refine_preview_frame(&options).unwrap().is_none());
    options.yaw = 45.0;
    limited.render_frame(&options).unwrap();
    for yaw in [0.0, 1.0, 180.0, 0.0] {
        options.yaw = yaw;
        let expected = full.render_frame(&options).unwrap();
        let actual = (0..10)
            .find_map(|_| limited.refine_preview_frame(&options).unwrap())
            .expect("full frame must finish");
        assert_eq!(actual.statistics.missing_pages, 0);
        assert!(actual.statistics.translucent_triangles >= 4);
        assert!(actual.statistics.opaque_triangles >= 2);
        assert!(limited.resident_bytes() <= unit);
        let center = (64 * 128 + 64) * 4;
        assert_eq!(
            actual.rgba[center + 3],
            255,
            "stone remains opaque behind both layers"
        );
        let delta = actual
            .rgba
            .iter()
            .zip(&expected.rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(
            delta <= 1,
            "full-detail image differs at yaw {yaw} by {delta}"
        );
    }
    // Each layer must change the same image pixel. Agreement between two
    // paths alone would also pass if both dropped the rear pane.
    let center = (64 * 128 + 64) * 4;
    let layered = full.render_frame(&options).unwrap();
    options.render_bounds = Some(scene.bounds);
    for remove in 0..3 {
        let mut regions = scene.regions.clone();
        regions.remove(remove);
        let reduced = support::scene(regions);
        let mut view = open(&reduced, &options, 4 * unit).unwrap();
        let image = view.render_frame(&options).unwrap();
        assert_ne!(
            &layered.rgba[center..center + 4],
            &image.rgba[center..center + 4],
            "layer {remove} must contribute"
        );
    }
}

#[test]
fn moving_frame_streams_nonresident_pages_from_ram_and_matches_full_geometry() {
    let world = scene(vec![
        region("stone", [0, 0, 0], [1; 3], &["minecraft:stone"], &[0]),
        region("water", [0, 0, 16], [1; 3], &["minecraft:water"], &[0]),
        region(
            "glass",
            [1, 0, 32],
            [1; 3],
            &["minecraft:red_stained_glass"],
            &[0],
        ),
    ]);
    let mut camera = RenderOptions {
        width: 160,
        height: 128,
        supersample: 1,
        ..Default::default()
    };
    let unit = PageResidencySession::min_class_bytes();
    let Some(mut reference) = open(&world, &camera, 64 * unit) else {
        return;
    };
    let Some(mut limited) = open(&world, &camera, 2 * unit) else {
        return;
    };
    limited.set_upload_diagnostics_enabled(true);
    limited.enable_ram_geometry(1024 * 1024).unwrap();
    while !limited
        .prepare_ram_geometry(std::time::Duration::ZERO)
        .unwrap()
    {}
    let mut previous = Vec::new();
    for yaw in [0.0, 12.0, 90.0, 180.0, 0.0] {
        camera.yaw = yaw;
        let actual = limited.render_frame(&camera).unwrap();
        let expected = reference.render_frame(&camera).unwrap();
        assert_eq!(actual.statistics.missing_pages, 0);
        assert_eq!(actual.statistics.ram_geometry_pages, 3);
        assert!(actual.statistics.resident_pages < 3);
        assert!(actual.statistics.streamed_geometry_bytes > 0);
        let upload = limited.residency_upload_diagnostics();
        assert_eq!(
            upload.opaque_stream.vertex_bytes + upload.translucent_stream.vertex_bytes,
            actual.statistics.streamed_geometry_bytes
        );
        assert_eq!(
            upload.opaque_cache.vertex_bytes + upload.translucent_cache.vertex_bytes,
            actual.statistics.cache_upload_bytes
        );
        assert_eq!(
            upload.host_bytes,
            actual.statistics.streamed_geometry_bytes
                + actual.statistics.cache_upload_bytes
                + upload.origin_bytes
        );
        assert!(upload.origin_bytes > 0);
        assert_eq!(actual.statistics.residency_mesh_us, 0);
        assert_eq!(
            actual.statistics.visible_quads,
            expected.statistics.visible_quads
        );
        assert!(
            actual
                .rgba
                .iter()
                .zip(&expected.rgba)
                .all(|(a, b)| a.abs_diff(*b) <= 1)
        );
        assert_ne!(actual.rgba, previous);
        previous = actual.rgba;
    }
}

#[test]
fn page_larger_than_both_the_cache_and_transfer_buffer_draws_in_one_frame() {
    let mut blocks = Vec::new();
    for y in 0..8 {
        for z in 0..8 {
            for x in 0..8 {
                blocks.push(if (x + y + z) % 2 == 0 {
                    0
                } else if y < 4 {
                    1
                } else {
                    2
                });
            }
        }
    }
    let world = scene(vec![region(
        "checkerboard",
        [-16, 0, 0],
        [8; 3],
        &["minecraft:air", "minecraft:stone", "minecraft:ice"],
        &blocks,
    )]);
    let options = RenderOptions {
        width: 128,
        height: 96,
        supersample: 1,
        ..Default::default()
    };
    let Some(mut reference) = open(&world, &options, 1 << 20) else {
        return;
    };
    let Some(mut limited) = open(&world, &options, PageResidencySession::min_class_bytes()) else {
        return;
    };
    // Fail before consuming a page, then retry with a fresh session and budget.
    assert!(limited.enable_ram_geometry(1).is_err());
    limited.enable_ram_geometry(1 << 20).unwrap();
    let cold = limited.render_frame_no_readback(&options).unwrap();
    assert_eq!(cold.missing_pages, 1);
    assert!(
        limited
            .prepare_ram_geometry(std::time::Duration::ZERO)
            .unwrap()
    );
    let actual = limited.render_frame(&options).unwrap();
    let expected = reference.render_frame(&options).unwrap();
    assert_eq!(actual.statistics.resident_pages, 0);
    assert_eq!(actual.statistics.missing_pages, 0);
    assert!(actual.statistics.streamed_geometry_bytes > PageResidencySession::min_class_bytes());
    assert_eq!(
        actual.statistics.visible_quads,
        expected.statistics.visible_quads
    );
    assert_eq!(actual.rgba, expected.rgba);
}

#[test]
fn indexed_water_and_solid_pages_match_full_records_across_views() {
    let world = scene(vec![
        region("bank", [-16, 0, 0], [1; 3], &["minecraft:stone"], &[0]),
        region(
            "water",
            [0, 0, 0],
            [2, 1, 1],
            &["minecraft:water", "minecraft:glass"],
            &[0, 1],
        ),
    ]);
    let mut camera = RenderOptions {
        width: 160,
        height: 128,
        supersample: 1,
        ..Default::default()
    };
    let Some(mut full) = open(&world, &camera, 32 << 20) else {
        return;
    };
    let Some(mut ram) = open(&world, &camera, 32 << 20) else {
        return;
    };
    ram.enable_ram_geometry(1 << 20).unwrap();
    ram.set_upload_diagnostics_enabled(true);
    while !ram.prepare_ram_geometry(std::time::Duration::ZERO).unwrap() {}
    for yaw in [45., 135., 215., 315.] {
        camera.yaw = yaw;
        let expected = full.render_frame(&camera).unwrap();
        let actual = ram.render_frame(&camera).unwrap();
        assert_eq!(actual.statistics.missing_pages, 0);
        assert_eq!(
            actual.statistics.visible_quads,
            expected.statistics.visible_quads
        );
        assert_eq!(actual.rgba, expected.rgba, "yaw {yaw}");
        if yaw == 45. {
            let uploads = ram.residency_upload_diagnostics();
            assert!(uploads.translucent_cache.fallback_bytes > 0);
            assert!(actual.statistics.cache_upload_bytes < expected.statistics.cache_upload_bytes);
            assert_eq!(ram.resident_bytes(), full.resident_bytes());
        }
    }
}

#[test]
fn direct_staging_matches_buffered_uploads_across_formats_and_transfer_splits() {
    let blocks: Vec<_> = (0..512).map(|i| (i % 4) as u32).collect();
    let world = scene(vec![region(
        "mixed upload",
        [-16, 0, 0],
        [8; 3],
        &[
            "minecraft:stone",
            "minecraft:oak_leaves",
            "minecraft:water",
            "minecraft:glass",
        ],
        &blocks,
    )]);
    let mut options = RenderOptions {
        width: 128,
        height: 96,
        supersample: 1,
        ..Default::default()
    };
    let Some(mut session) = open(&world, &options, PageResidencySession::min_class_bytes()) else {
        return;
    };
    session.enable_ram_geometry(4 << 20).unwrap();
    while !session
        .prepare_ram_geometry(std::time::Duration::ZERO)
        .unwrap()
    {}
    for yaw in [45.0, 135.0, 225.0, 315.0] {
        options.yaw = yaw;
        session.set_direct_geometry_upload_enabled(false);
        let expected = session.render_frame(&options).unwrap();
        session.set_direct_geometry_upload_enabled(true);
        let actual = session.render_frame(&options).unwrap();
        assert_eq!(actual.statistics.resident_pages, 0);
        assert_eq!(actual.statistics.missing_pages, 0);
        assert!(actual.statistics.streamed_geometry_bytes > 8 << 10);
        assert_eq!(
            actual.statistics.streamed_geometry_bytes,
            expected.statistics.streamed_geometry_bytes
        );
        assert_eq!(actual.rgba, expected.rgba, "yaw {yaw}");
    }
}
