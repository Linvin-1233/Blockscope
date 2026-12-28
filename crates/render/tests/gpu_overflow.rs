#![cfg(feature = "gpu")]

mod support;

use blockscope_mesh::{ColorBlockCatalog, MeshLimits, PageMesher};
use blockscope_render::{PageResidencySession, RenderErrorCode, RenderOptions};
use support::{region, scene};

#[test]
fn repeated_overflow_keeps_exact_face_groups_across_camera_turns() {
    compare_overflow(16 << 20, false);
}

#[test]
fn packed_pages_match_a_session_that_started_drawing_before_all_pages_were_ready() {
    compare_overflow(64 << 20, true);
}

fn compare_overflow(budget: u64, progressive: bool) {
    let world = scene(
        (-3..4)
            .map(|x| {
                region(
                    &format!("page{x}"),
                    [16 * x, 0, 0],
                    [4, 1, 1],
                    &[
                        "minecraft:stone",
                        "minecraft:water",
                        "minecraft:oak_leaves",
                        "minecraft:glass",
                    ],
                    &[0, 1, 2, 3],
                )
            })
            .collect(),
    );
    let mut camera = RenderOptions {
        width: 256,
        height: 128,
        supersample: 1,
        ..Default::default()
    };
    let mesher = PageMesher::new(
        &world,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        Default::default(),
    )
    .unwrap();
    // Keep the same four admitted pages, even with ample room for individual face groups.
    let open = || PageResidencySession::new(mesher.clone(), &world, &camera, None, 4, budget, 4);
    let mut view = match open() {
        Ok(view) => view,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping overflow test: {error}");
            return;
        }
        Err(error) => panic!("{error}"),
    };
    let mut reference = open().unwrap();
    reference.set_direct_geometry_upload_enabled(false);
    reference.set_draw_bundles_enabled(false);
    view.enable_ram_geometry(4 << 20).unwrap();
    reference.enable_ram_geometry(4 << 20).unwrap();
    assert!(
        !view
            .prepare_ram_geometry(std::time::Duration::ZERO)
            .unwrap()
    );
    assert_eq!(view.prepared_ram_pages(), (1, 7));
    while !view
        .prepare_ram_geometry(std::time::Duration::from_secs(1))
        .unwrap()
    {}
    if progressive {
        assert!(
            !reference
                .prepare_ram_geometry(std::time::Duration::ZERO)
                .unwrap()
        );
        let partial = reference.render_frame_no_readback(&camera).unwrap();
        assert_eq!(partial.resident_pages, 1);
        assert!(partial.missing_pages > 0);
    }
    while !reference
        .prepare_ram_geometry(std::time::Duration::ZERO)
        .unwrap()
    {}
    view.set_upload_diagnostics_enabled(true);
    for yaw in [45., 89., 91., 45., 47., 225., 90., 315., 45.] {
        camera.yaw = yaw;
        let expected = reference.render_frame(&camera).unwrap();
        assert!(expected.statistics.streamed_geometry_bytes > 0);
        for step in 0..3 {
            let frame = view.render_frame(&camera).unwrap();
            let stats = &frame.statistics;
            assert_eq!(frame.rgba, expected.rgba, "yaw {yaw}, step {step}");
            assert_eq!(stats.visible_quads, expected.statistics.visible_quads);
            assert_eq!(
                stats.ram_geometry_bytes,
                expected.statistics.ram_geometry_bytes
            );
            assert_eq!(stats.resident_pages, 4);
            assert_eq!(stats.missing_pages, 0);
            let d = view.residency_upload_diagnostics();
            assert_eq!(
                d.host_bytes,
                stats.streamed_geometry_bytes + stats.cache_upload_bytes + d.origin_bytes
            );
            if step == 2 {
                assert_eq!(stats.streamed_geometry_bytes, 0, "yaw {yaw}");
            }
        }
    }
    // Zoom onto a former overflow page. Its front-facing records are still
    // in the stream cache. The reverse side must work after that cache has
    // been dropped because the new selection fits the resident arenas.
    camera.camera_target = Some([-46., 0.5, 0.5]);
    camera.camera_zoom = Some(20.);
    for yaw in [45., 225., 45.] {
        camera.yaw = yaw;
        let expected = reference.render_frame(&camera).unwrap();
        let actual = view.render_frame(&camera).unwrap();
        assert_eq!(actual.rgba, expected.rgba, "promoted page, yaw {yaw}");
        assert_eq!(actual.statistics.missing_pages, 0);
        assert!(actual.statistics.visible_quads > 0);
        assert_eq!(actual.statistics.streamed_geometry_bytes, 0);
        if yaw == 45. {
            assert_eq!(actual.statistics.cache_upload_bytes, 0);
        } else {
            assert!(actual.statistics.cache_upload_bytes > 0);
        }
    }
}
