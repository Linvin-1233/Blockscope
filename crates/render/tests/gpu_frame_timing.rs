#![cfg(feature = "gpu")]

mod support;

use blockscope_mesh::{ColorBlockCatalog, MeshBuildOptions, MeshLimits, build_mesh_with_options};
use blockscope_render::{
    Background, GpuFrameSession, RenderBackend, RenderErrorCode, RenderOptions,
};
use support::{region, scene};

fn check_empty_frame_timing(use_state_layout: bool) {
    let scene = scene(vec![region(
        "stone",
        [0; 3],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let mesh = build_mesh_with_options(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
    )
    .unwrap();
    let options = RenderOptions {
        width: 96,
        height: 96,
        backend: RenderBackend::Gpu,
        background: Background::Transparent,
        supersample: 1,
        yaw: 0.0,
        elevation: 0.0,
        camera_zoom: Some(8.0),
        camera_target: Some([0.5; 3]),
        ..Default::default()
    };
    let (expected_layout, session) = if use_state_layout {
        (
            "state",
            GpuFrameSession::new_interactive_state(&scene, &mesh, &options, None),
        )
    } else {
        (
            "arena",
            GpuFrameSession::new_interactive_arena(&scene, &mesh, &options, None),
        )
    };
    let mut session = match session {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU frame timing test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let visible = session.render_frame(&options).unwrap();
    assert_eq!(visible.statistics.resident_layout, expected_layout);
    assert!(visible.statistics.visible_quads > 0);
    assert!(
        visible
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] > 0)
    );

    let empty = session
        .render_frame(&RenderOptions {
            camera_target: Some([100.5, 0.5, 0.5]),
            ..options.clone()
        })
        .unwrap();
    assert_eq!(empty.statistics.visible_quads, 0);
    assert!(
        empty
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 0)
    );

    // Timestamp statistics describe the preceding frame, even when its
    // opaque draw was culled. The third frame makes that report observable.
    let restored = session.render_frame(&options).unwrap();
    assert_eq!(restored.rgba, visible.rgba);
    if session.timestamp_period_ns().is_some() {
        let previous_visible = empty.statistics.gpu;
        let previous_empty = restored.statistics.gpu;
        assert_eq!(previous_empty.gpu_time_source, "timestamp");
        assert!(previous_visible.gpu_opaque_us > 0, "{previous_visible:?}");
        assert_eq!(
            previous_empty.gpu_opaque_us, 0,
            "{expected_layout} layout: {previous_empty:?}"
        );
        assert_eq!(
            previous_empty.gpu_frame_us,
            previous_empty.gpu_translucent_us
        );
    }
}

#[test]
fn compact_frame_timing_excludes_culled_opaque_geometry() {
    check_empty_frame_timing(false);
}

#[test]
fn state_frame_timing_excludes_culled_opaque_geometry() {
    check_empty_frame_timing(true);
}
