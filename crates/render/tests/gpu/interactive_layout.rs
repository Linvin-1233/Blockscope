use super::*;

#[test]
fn gpu_interactive_session_culls_without_changing_the_image() {
    let scene = stone_scene();
    let mesh = build(&scene);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU interactive culling test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let mut interactive = GpuFrameSession::new_interactive(&scene, &mesh, &options, None).unwrap();

    let expected = flat.render_frame(&options).unwrap();
    let statistics = interactive.render_frame_no_readback(&options).unwrap();
    let actual = interactive.readback_frame().unwrap();

    assert_eq!(actual.rgba, expected.rgba);
    assert!(statistics.total_regions > 0);
    assert!(statistics.drawn_regions > 0);
    assert!(statistics.visible_quads > 0);
    assert!(statistics.visible_quads <= interactive.resident_quads());
    // Block geometry is axis-aligned on the 1/16 grid, so every quad takes
    // the compact record and the fallback buffer stays empty.
    assert_eq!(interactive.compact_quads(), interactive.resident_quads());
    assert_eq!(interactive.fallback_quads(), 0);
    // 32 bytes per quad instead of 92.
    assert_eq!(
        interactive.resident_bytes(),
        interactive.resident_quads() * std::mem::size_of::<u8>() as u64 * 32
    );
    // The sorted translucent path keeps nothing on the GPU, so there is no
    // separate translucent allocation to report.
    assert_eq!(interactive.translucent_bytes(), 0);
}

#[test]
fn gpu_interactive_session_reports_gpu_time_with_a_source() {
    let scene = stone_scene();
    let mesh = build(&scene);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let mut interactive = match GpuFrameSession::new_interactive(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU timestamp test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };

    // The first frame resolves nothing because the queries are read on the
    // following wait; the second frame carries the first frame's timings.
    interactive.render_frame_no_readback(&options).unwrap();
    interactive.wait_for_gpu().unwrap();
    let statistics = interactive.render_frame_no_readback(&options).unwrap();
    interactive.wait_for_gpu().unwrap();

    let gpu = &statistics.gpu;
    match gpu.gpu_time_source.as_str() {
        "timestamp" => {
            assert!(gpu.gpu_frame_us > 0, "frame: {gpu:?}");
            assert!(gpu.gpu_opaque_us > 0, "opaque: {gpu:?}");
            // Translucent pass time is included in the frame total.
            assert!(gpu.gpu_translucent_us > 0, "translucent: {gpu:?}");
            assert!(
                gpu.gpu_opaque_us + gpu.gpu_translucent_us <= gpu.gpu_frame_us,
                "parts exceed frame: {gpu:?}"
            );
        }
        "wall_clock" => {
            assert_eq!(gpu.gpu_frame_us, 0);
            assert_eq!(gpu.gpu_opaque_us, 0);
            assert_eq!(gpu.gpu_translucent_us, 0);
        }
        other => panic!("unexpected gpu time source {other:?}"),
    }
    // Offline sessions never opt into timestamp queries.
    let mut flat = GpuFrameSession::new(&scene, &mesh, &options, None).unwrap();
    let offline = flat.render_frame(&options).unwrap();
    assert_eq!(offline.statistics.gpu.gpu_time_source, "wall_clock");
}
#[test]
fn gpu_interactive_session_rejects_billboards_with_a_diagnostic() {
    // The compact shader cannot orient billboards, so a scene containing
    // them must be refused with a count instead of rendering wrong.
    let scene = stone_scene();
    let mut mesh = build(&scene);
    let mut billboards = 0usize;
    for page in mesh.pages.iter_mut() {
        for quad in page.quads.iter_mut().take(2) {
            *quad = quad
                .clone()
                .with_billboard(blockscope_mesh::BillboardMode::Vertical);
            billboards += 1;
        }
    }
    assert!(billboards > 0);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    match GpuFrameSession::new_interactive(&scene, &mesh, &options, None) {
        Err(error) => {
            assert_eq!(error.code, RenderErrorCode::BillboardUnsupported);
            assert_eq!(error.code.as_str(), "BILLBOARD_UNSUPPORTED");
            assert!(
                error.message.contains(&billboards.to_string()),
                "message should carry the billboard count: {}",
                error.message
            );
        }
        Ok(_) => panic!("interactive session must reject billboards"),
    }
    // The flat offline path still renders them through the CPU projection.
    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU billboard offline check: {error}");
            return;
        }
        Err(error) => panic!("flat session must accept billboards: {error}"),
    };
    let output = flat.render_frame(&options).unwrap();
    assert!(output.statistics.triangles > 0);
}

#[test]
fn gpu_interactive_many_regions_respect_dynamic_offset_alignment() {
    // Regions are 256x64x256 blocks. Spacing 300 blocks apart puts every
    // single-block page in its own region, so the dynamic offsets reach
    // well past the 64-byte D3D12 alignment a 16-byte stride would violate.
    let mut regions = Vec::new();
    for index in 0..8 {
        let base = i64::from(index) * 300;
        regions.push(region(
            &format!("r{index}"),
            [base, 0, 0],
            [1, 1, 1],
            &["minecraft:air", "minecraft:stone"],
            &[1],
        ));
    }
    let scene = scene(regions);
    let mesh = build(&scene);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU many-region test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let mut interactive = GpuFrameSession::new_interactive(&scene, &mesh, &options, None)
        .expect("eight regions must upload with aligned dynamic offsets");

    let expected = flat.render_frame(&options).unwrap();
    interactive.render_frame_no_readback(&options).unwrap();
    let actual = interactive.readback_frame().unwrap();

    assert_eq!(actual.rgba, expected.rgba);
    assert_eq!(interactive.regions(), 8);
}

#[test]
fn gpu_interactive_reports_the_layout_choice_on_a_structured_mesh() {
    // Structured builds give admission both candidates. A floor of full
    // cubes has few exposed faces per block, so the arena must win; the
    // session still uploads the arena today and renders correctly.
    let scene = stone_scene();
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;
    let mesh = build_mesh_with_options(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        blockscope_mesh::MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!mesh.states.is_empty());

    let unstructured_mesh = build(&scene);
    let unstructured =
        match GpuFrameSession::new_interactive(&scene, &unstructured_mesh, &options, None) {
            Ok(session) => session,
            Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
                eprintln!("skipping GPU layout choice test: {error}");
                return;
            }
            Err(error) => panic!("GPU frame session failed: {error}"),
        };
    assert!(
        unstructured.layout_choice().is_none(),
        "unstructured mesh has no choice"
    );

    let mut structured = GpuFrameSession::new_interactive(&scene, &mesh, &options, None).unwrap();
    let choice = structured
        .layout_choice()
        .expect("structured mesh reports a choice");
    // With the (block, quad) expansion each quad costs 16 B of record plus
    // 2 B of side entry, against 32 B in the arena, and the shared table is
    // a fixed cost. stone_scene has 30 quads over 4 states; the table (24
    // model quads * 32) dominates and the arena wins on this tiny scene.
    assert!(
        !choice.state_smaller,
        "a tiny scene cannot amortise the shared table: {choice:?}"
    );
    assert!(choice.arena_bytes > 0);
    assert!(choice.state_bytes > 0);
    // Both layouts describe the same quads, so the arena candidate equals
    // the uploaded resident bytes (no translucent buffer on the sorted path).
    assert_eq!(choice.arena_bytes, structured.resident_bytes());

    // The image is unchanged: the arena path is what actually draws.
    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => return,
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let expected = flat.render_frame(&options).unwrap();
    let statistics = structured.render_frame_no_readback(&options).unwrap();
    let actual = structured.readback_frame().unwrap();
    assert_eq!(actual.rgba, expected.rgba);
    assert_eq!(statistics.resident_layout, "arena");
    assert_eq!(statistics.arena_candidate_bytes, choice.arena_bytes);
    assert_eq!(statistics.state_candidate_bytes, choice.state_bytes);
}

#[test]
fn gpu_interactive_solid_cube_reports_both_candidates_but_uses_the_arena() {
    // A solid 5x5x5 stone cube: 150 exposed faces over 1 state. The state
    // candidate is 2840 B against the arena's 4800 B, but the arena fits
    // the budget and is 9x faster per vertex, so admission picks the arena
    // and only reports the state candidate.
    let scene = scene(vec![region(
        "main",
        [0, 0, 0],
        [5, 5, 5],
        &["minecraft:air", "minecraft:stone"],
        &[1; 125],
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
    // 98 surface blocks got instances; the 27 interior blocks got none.
    let instances: usize = mesh.pages.iter().map(|page| page.instances.len()).sum();
    assert_eq!(instances, 98);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let structured = match GpuFrameSession::new_interactive(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU solid-cube layout test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let choice = structured
        .layout_choice()
        .expect("structured mesh reports a choice");
    // 150 visible-quad records * 16 B + 98 mask bytes + 150 AO bytes + 192 B
    // table = 2840 B against 150 * 32 B = 4800 B for the arena. Only visible
    // quads get a record, so the solid cube's interior faces cost nothing.
    // The bytes are reported for both, but the arena draws because it fits.
    assert!(
        !choice.state_smaller,
        "the arena wins whenever it fits: {choice:?}"
    );
    assert_eq!(choice.arena_bytes, 150 * 32);
    assert_eq!(choice.state_bytes, 150 * 16 + 98 + 150 + 6 * 32);
    let ratio = choice.arena_bytes as f64 / choice.state_bytes as f64;
    assert!(ratio < 1.8 && ratio > 1.6, "solid-cube byte ratio {ratio}");
}

#[test]
fn gpu_interactive_state_layout_matches_the_flat_path_byte_for_byte() {
    // The state layout draws every instanced block through the shared
    // geometry table and leaves arena_only quads on the fallback arena.
    // On a structured stone_scene every block is instanced, so this is a
    // pure test of the instanced shader against the flat offline path.
    let scene = stone_scene();
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;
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

    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU state layout parity test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let expected = flat.render_frame(&options).unwrap();

    let mut state = GpuFrameSession::new_interactive_state(&scene, &mesh, &options, None)
        .expect("state layout session opens");
    let statistics = state.render_frame_no_readback(&options).unwrap();
    let actual = state.readback_frame().unwrap();
    if actual.rgba != expected.rgba {
        explain_parity(&expected, &actual);
    }
    assert_eq!(
        actual.rgba, expected.rgba,
        "state layout must match the flat path"
    );
    // Forced state upload even though admission preferred the arena here.
    assert_eq!(statistics.resident_layout, "state");

    // A second camera proves the per-instance placement follows the camera.
    let mut rotated = options.clone();
    rotated.yaw = 133.0;
    rotated.elevation = 20.0;
    let expected_rotated = flat.render_frame(&rotated).unwrap();
    state.render_frame_no_readback(&rotated).unwrap();
    let actual_rotated = state.readback_frame().unwrap();
    assert_eq!(actual_rotated.rgba, expected_rotated.rgba);
}

#[test]
fn gpu_interactive_state_layout_keeps_arena_only_quads_on_the_fallback() {
    // Make stone arena_only by replacing its model with one off the grid.
    // The state session must then draw every stone quad through the
    // fallback arena and still match the flat path.
    let scene = stone_scene();
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;
    let mut mesh = build_mesh_with_options(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
    )
    .unwrap();
    let stone = mesh.state_id("minecraft:stone").unwrap() as usize;
    let mut off_grid = (*mesh.states[stone].model).clone();
    // 3.5/16 block is off the 1/16 grid, so the quad cannot qualify.
    off_grid.quads[0].vertices[0][0] = 3.5;
    mesh.states[stone].model = std::sync::Arc::new(off_grid);

    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU state fallback test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let expected = flat.render_frame(&options).unwrap();

    let mut state = GpuFrameSession::new_interactive_state(&scene, &mesh, &options, None)
        .expect("state layout session opens");
    state.render_frame_no_readback(&options).unwrap();
    let actual = state.readback_frame().unwrap();
    assert_eq!(
        actual.rgba, expected.rgba,
        "arena_only quads must still render"
    );
    assert!(
        state.fallback_quads() > 0,
        "stone quads are on the fallback arena"
    );
}

#[test]
fn gpu_interactive_fallback_buffer_matches_the_flat_path() {
    // A quad whose positions are not on the 1/16 grid cannot take the compact
    // record and must render through the fallback buffer with the same image.
    let scene = stone_scene();
    let mut mesh = build(&scene);
    // Rewrite the first quad's positions off-grid and move them to the float
    // table so the quad encodes as a full record.
    let positions = {
        let page = &mesh.pages[0];
        page.quad_positions(&page.quads[0])
    };
    let page = &mut mesh.pages[0];
    let index = u32::try_from(page.float_positions.len()).unwrap();
    page.float_positions
        .push(positions.map(|position| position.map(|value| value + 0.01)));
    page.quads[0].positions = blockscope_mesh::QuadPositions::Float(index);
    // Drop the other quads so the fallback buffer holds exactly one.
    page.quads.truncate(1);
    for other in mesh.pages.iter_mut().skip(1) {
        other.quads.clear();
    }

    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU fallback test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let mut interactive = GpuFrameSession::new_interactive(&scene, &mesh, &options, None).unwrap();

    let expected = flat.render_frame(&options).unwrap();
    interactive.render_frame_no_readback(&options).unwrap();
    let actual = interactive.readback_frame().unwrap();

    assert_eq!(actual.rgba, expected.rgba);
    assert_eq!(interactive.compact_quads(), 0);
    assert_eq!(interactive.fallback_quads(), 1);
}

#[test]
fn gpu_state_layout_single_block_matches_flat() {
    // Minimal state-layout parity: one stone block in isolation, six faces,
    // no culling, no AO variation. If this fails the shader or table is
    // wrong; if it passes the fault is in multi-block or multi-state paths.
    let scene = scene(vec![region(
        "main",
        [0, 0, 0],
        [1, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1],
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
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;
    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let expected = flat.render_frame(&options).unwrap();
    let mut state = GpuFrameSession::new_interactive_state(&scene, &mesh, &options, None).unwrap();
    state.render_frame_no_readback(&options).unwrap();
    let actual = state.readback_frame().unwrap();
    if actual.rgba != expected.rgba {
        explain_parity(&expected, &actual);
    }
    assert_eq!(actual.rgba, expected.rgba);
}
