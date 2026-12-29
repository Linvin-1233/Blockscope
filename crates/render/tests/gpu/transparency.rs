use super::*;

#[test]
fn gpu_interactive_wboit_reports_its_translucent_bytes() {
    // Translucent quads are resident either as 32-byte compact records in
    // per-region arenas or as 92-byte fallback records. That allocation must
    // be reported separately so an apples-to-apples comparison against the
    // sorted path does not have to subtract opaque bytes from a mixed total.
    // `stone_scene`'s water is a fluid surface off the 1/16 grid, so it is
    // the fallback case; the ice scene below is the compact case.
    let scene = stone_scene();
    let mesh = build(&scene);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let wboit = match GpuFrameSession::new_interactive_wboit(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU WBOIT bytes test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };

    let translucent_quads = mesh.statistics.translucent_quads;
    assert!(translucent_quads > 0);
    // Every translucent quad is resident as either a 32-byte compact record
    // or a 92-byte fallback record, and the bytes are the sum of the two.
    assert_eq!(
        wboit.translucent_quads() + wboit.translucent_fallback_quads(),
        translucent_quads
    );
    assert_eq!(
        wboit.translucent_bytes(),
        wboit.translucent_quads() * 32 + wboit.translucent_fallback_quads() * 92
    );
    // Opaque/cutout bytes are the compact arena; the mixed total is the sum.
    assert_eq!(
        wboit.resident_bytes(),
        wboit.resident_quads() * 32 + wboit.translucent_bytes()
    );
}

fn ice_scene() -> Scene {
    // Ice is a translucent full cube on the 1/16 grid, so every translucent
    // quad qualifies for the compact record. Water does not: its surface is
    // at 8/9 of a block and flowing water has float-corner slopes, so the
    // `stone_scene` water exercises the fallback instead.
    scene(vec![region(
        "main",
        [0, 0, 0],
        [2, 2, 2],
        &["minecraft:air", "minecraft:stone", "minecraft:ice"],
        &[1, 2, 1, 2, 1, 2, 1, 2],
    )])
}

#[test]
fn gpu_interactive_wboit_encodes_grid_aligned_translucent_as_compact_records() {
    let scene = ice_scene();
    let mesh = build(&scene);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let wboit = match GpuFrameSession::new_interactive_wboit(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU compact translucent bytes test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };

    let translucent_quads = mesh.statistics.translucent_quads;
    assert!(translucent_quads > 0);
    assert_eq!(wboit.translucent_quads(), translucent_quads);
    assert_eq!(wboit.translucent_fallback_quads(), 0);
    assert_eq!(
        wboit.translucent_bytes(),
        translucent_quads * std::mem::size_of::<u8>() as u64 * 32
    );
}

#[test]
fn gpu_interactive_wboit_compact_translucent_matches_the_cpu_projected_path() {
    // Ice exercises the per-region compact WBOIT pipelines at three cameras.
    // The reference projects on the CPU and also blends with WBOIT on a
    // WBOIT-capable adapter. On Metal, FP16 attachment rounding can shift an
    // RGB byte by one even with a single translucent layer.
    let scene = ice_scene();
    let mesh = build(&scene);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let mut projected = match GpuFrameSession::new_interactive(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU compact WBOIT parity test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let mut wboit = GpuFrameSession::new_interactive_wboit(&scene, &mesh, &options, None).unwrap();
    assert_eq!(wboit.translucent_fallback_quads(), 0);
    let backend = wboit.adapter_backend();

    for camera in [
        options.clone(),
        RenderOptions {
            yaw: 133.0,
            elevation: 20.0,
            ..options.clone()
        },
        RenderOptions {
            yaw: 250.0,
            elevation: -35.0,
            ..options.clone()
        },
    ] {
        let expected = projected.render_frame(&camera).unwrap();
        let actual = wboit.render_frame(&camera).unwrap();
        assert!(actual.statistics.gpu.wboit_used);
        assert!(actual.statistics.translucent_triangles > 0);
        let pixels = u64::from(camera.width) * u64::from(camera.height);
        assert!(pixels > 0, "compact WBOIT parity requires a nonempty image");
        for frame in [&expected, &actual] {
            assert_eq!((frame.width, frame.height), (camera.width, camera.height));
            assert_eq!(frame.rgba.len() as u64, pixels * 4);
        }

        if actual.rgba != expected.rgba {
            explain_parity(&expected, &actual);
        }
        compare_gpu_visual(&expected, &actual);

        assert!(
            compact_wboit_pixels_match(
                backend,
                expected.rgba.as_chunks::<4>().0,
                actual.rgba.as_chunks::<4>().0,
            ),
            "compact WBOIT pixel mismatch on {backend:?} at yaw {}",
            camera.yaw
        );
    }
}

fn compact_wboit_pixels_match(
    backend: wgpu::Backend,
    expected: &[[u8; 4]],
    actual: &[[u8; 4]],
) -> bool {
    if backend != wgpu::Backend::Metal {
        return actual == expected;
    }

    let mut differing = 0;
    for (expected, actual) in expected.iter().zip(actual) {
        if actual[3] != expected[3]
            || (0..3).any(|channel| actual[channel].abs_diff(expected[channel]) > 1)
        {
            return false;
        }
        differing += usize::from(actual != expected);
    }
    differing <= expected.len() / 1000
}

#[test]
fn compact_wboit_pixel_policy_requires_exact_bytes_on_non_metal() {
    let expected = [[64, 64, 64, 255]; 1000];
    let mut actual = expected;
    let backend = wgpu::Backend::Vulkan;
    assert!(compact_wboit_pixels_match(backend, &expected, &actual));
    actual[0][0] += 1;
    assert!(
        !compact_wboit_pixels_match(backend, &expected, &actual),
        "a one-level RGB difference must fail on non-Metal"
    );
}

#[test]
fn compact_wboit_pixel_policy_enforces_metal_thresholds() {
    let expected = [[64, 64, 64, 255]; 1000];
    let backend = wgpu::Backend::Metal;
    let mut actual = expected;
    actual[0][0] += 1;
    assert!(
        compact_wboit_pixels_match(backend, &expected, &actual),
        "an RGB delta of one at exactly 0.1% must pass on Metal"
    );
    actual[1][1] += 1;
    assert!(
        !compact_wboit_pixels_match(backend, &expected, &actual),
        "more than 0.1% differing pixels must fail on Metal"
    );
    actual = expected;
    actual[0][2] += 2;
    assert!(
        !compact_wboit_pixels_match(backend, &expected, &actual),
        "an RGB delta of two must fail on Metal"
    );
    actual = expected;
    actual[0][3] -= 1;
    assert!(
        !compact_wboit_pixels_match(backend, &expected, &actual),
        "an alpha change must fail on Metal even when coverage matches"
    );
}

#[test]
fn gpu_interactive_wboit_stays_visually_close() {
    let scene = stone_scene();
    let mesh = build(&scene);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let mut sorted = match GpuFrameSession::new_interactive(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU WBOIT test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let mut wboit = GpuFrameSession::new_interactive_wboit(&scene, &mesh, &options, None).unwrap();

    let expected = sorted.render_frame(&options).unwrap();
    let actual = wboit.render_frame(&options).unwrap();
    if actual.rgba != expected.rgba {
        explain_parity(&expected, &actual);
    }
    // WBOIT against the CPU sort is byte-identical on this scene: with one
    // translucent layer the composite lands on the same u8 as the sorted
    // blend. Assert the stronger property; `compare_gpu_visual` is the
    // documented tolerance should a driver's blend rounding differ.
    compare_gpu_visual(&expected, &actual);
    assert_eq!(
        actual.rgba, expected.rgba,
        "WBOIT must match the sorted path"
    );
    // A second camera proves the compact translucent records follow the
    // camera and the face-group culling does not drop a visible face.
    let mut rotated = options.clone();
    rotated.yaw = 133.0;
    rotated.elevation = 20.0;
    let expected_rotated = sorted.render_frame(&rotated).unwrap();
    let actual_rotated = wboit.render_frame(&rotated).unwrap();
    if actual_rotated.rgba != expected_rotated.rgba {
        explain_parity(&expected_rotated, &actual_rotated);
    }
    compare_gpu_visual(&expected_rotated, &actual_rotated);
    assert_eq!(
        actual_rotated.rgba, expected_rotated.rgba,
        "WBOIT must match the sorted path at a second camera"
    );
}

#[test]
fn gpu_interactive_wboit_zoom_culls_translucent_regions() {
    // Two regions of ice 400 blocks apart. A zoomed camera on the near
    // region must cull the far one from the translucent pass too: the
    // compact WBOIT path applies the same region and face-group culling as
    // the opaque pass, so visible quads drop below the resident count.
    let mut regions = Vec::new();
    for (name, base) in [("near", 0), ("far", 400)] {
        regions.push(region(
            name,
            [base, 0, 0],
            [1, 1, 1],
            &["minecraft:air", "minecraft:ice"],
            &[1],
        ));
    }
    let scene = scene(regions);
    let mesh = build(&scene);
    let mut options = options(RenderBackend::Gpu);
    options.yaw = 0.0;
    options.elevation = 0.0;
    options.camera_target = Some([0.5, 0.5, 0.5]);
    options.camera_zoom = Some(8.0);

    let mut session = match GpuFrameSession::new_interactive_wboit(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU WBOIT zoom culling test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let statistics = session.render_frame_no_readback(&options).unwrap();

    // The scene is all ice, so every region belongs to the translucent
    // arena: two resident, and the far one is outside the zoomed view.
    assert_eq!(statistics.total_regions, 2);
    assert_eq!(
        statistics.drawn_regions, 1,
        "zoom should cull the far translucent region"
    );
    // 12 translucent quads are resident (two blocks, six faces each). At
    // most half the faces of a block can front a camera, so the visible
    // count is culled below the resident count.
    let resident = session.translucent_quads() + session.translucent_fallback_quads();
    assert_eq!(resident, 12);
    assert!(statistics.visible_quads > 0);
    assert!(
        statistics.visible_quads < resident,
        "visible {} should be culled below resident {resident}",
        statistics.visible_quads
    );
}

#[test]
fn gpu_wboit_is_order_independent() {
    let scene = stone_scene();
    let mesh = build(&scene);
    let mut reversed = mesh.clone();
    for page in &mut reversed.pages {
        page.quads.reverse();
    }
    let options = options(RenderBackend::Gpu);

    let mut forward_session = match GpuRenderSession::new(&scene, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU WBOIT order test: {error}");
            return;
        }
        Err(error) => panic!("GPU session failed: {error}"),
    };
    forward_session.render_pages(&mesh.pages).unwrap();
    let forward = forward_session.finish().unwrap();
    if !forward.statistics.gpu.wboit_used {
        eprintln!("skipping WBOIT order test: adapter fell back to the old path");
        return;
    }

    let mut reverse_session = GpuRenderSession::new(&scene, &options, None).unwrap();
    reverse_session.render_pages(&reversed.pages).unwrap();
    let reverse = reverse_session.finish().unwrap();

    assert_eq!(forward.rgba, reverse.rgba);
}
