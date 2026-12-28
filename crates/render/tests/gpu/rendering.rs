use super::*;

#[test]
fn gpu_adapter_info_reports_a_budget_source() {
    let Some(info) = blockscope_render::gpu_adapter_info() else {
        eprintln!("skipping adapter info test: no hardware adapter");
        return;
    };

    eprintln!("adapter: {info:?}");
    assert!(!info.name.is_empty());
    assert!(info.vram_bytes > 0);
    assert!(info.working_set_bytes > 0);
    assert!(["override", "linux-sysfs", "windows-dxgi", "floor"].contains(&info.vram_source));
    if info.device_type == "DiscreteGpu" && info.vram_source == "windows-dxgi" {
        assert!(
            info.vram_bytes >= 2 * 1024 * 1024 * 1024,
            "a discrete DXGI adapter should report at least 2 GiB: {info:?}"
        );
    }
}

#[test]
fn gpu_matches_cpu_for_opaque_cutout_and_translucent_geometry() {
    let scene = stone_scene();
    let mesh = build(&scene);
    let cpu = render_mesh(&scene, &mesh, &options(RenderBackend::Cpu)).unwrap();
    let gpu = match render_mesh(&scene, &mesh, &options(RenderBackend::Gpu)) {
        Ok(output) => output,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU parity test: {error}");
            return;
        }
        Err(error) => panic!("GPU render failed: {error}"),
    };

    assert_eq!(gpu.statistics.backend_used, RenderBackend::Gpu);
    compare_gpu_visual(&cpu, &gpu);
}

#[test]
fn gpu_opaque_cutout_parity_is_recorded() {
    let scene = scene(vec![region(
        "main",
        [0, 0, 0],
        [2, 2, 2],
        &["minecraft:air", "minecraft:stone", "minecraft:oak_leaves"],
        &[1, 2, 1, 2, 1, 2, 1, 2],
    )]);
    let mesh = build(&scene);
    let cpu = render_mesh(&scene, &mesh, &options(RenderBackend::Cpu)).unwrap();
    let gpu = match render_mesh(&scene, &mesh, &options(RenderBackend::Gpu)) {
        Ok(output) => output,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU opaque/cutout parity test: {error}");
            return;
        }
        Err(error) => panic!("GPU opaque/cutout render failed: {error}"),
    };

    assert_eq!(gpu.statistics.backend_used, RenderBackend::Gpu);
    compare_gpu_visual(&cpu, &gpu);
}

#[test]
fn explicit_gpu_rejects_an_unsafe_camera_span() {
    let far = 16_777_218i64;
    let scene = scene(vec![
        region("west", [-far, 0, 0], [1, 1, 1], &["minecraft:stone"], &[0]),
        region("east", [far, 0, 0], [1, 1, 1], &["minecraft:stone"], &[0]),
    ]);
    let mesh = build(&scene);

    let error = render_mesh(&scene, &mesh, &options(RenderBackend::Gpu)).unwrap_err();

    assert_eq!(error.code, RenderErrorCode::BackendUnavailable);
    assert!(error.message.contains("f32-safe"), "{error}");
}

#[test]
fn gpu_reports_stage_timings() {
    let scene = stone_scene();
    let mesh = build(&scene);
    let gpu = match render_mesh(&scene, &mesh, &options(RenderBackend::Gpu)) {
        Ok(output) => output,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU timing test: {error}");
            return;
        }
        Err(error) => panic!("GPU render failed: {error}"),
    };

    let timings = &gpu.statistics.gpu;
    assert!(timings.total_us > 0, "GPU total time must be recorded");
    assert!(
        timings.readback_us > 0,
        "GPU readback time must be recorded"
    );
    assert!(timings.resolve_us > 0, "GPU resolve time must be recorded");
    assert!(
        timings.total_us >= timings.readback_us,
        "stage time exceeds total"
    );
}

#[test]
fn gpu_streaming_session_matches_full_mesh() {
    let scene = stone_scene();
    let mesh = build(&scene);
    let options = options(RenderBackend::Gpu);
    let full = match render_mesh(&scene, &mesh, &options) {
        Ok(output) => output,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU streaming test: {error}");
            return;
        }
        Err(error) => panic!("GPU full-mesh render failed: {error}"),
    };

    let mut session = GpuRenderSession::new(&scene, &options, None).unwrap();
    for page in &mesh.pages {
        session.render_pages(std::slice::from_ref(page)).unwrap();
    }
    let streamed = session.finish().unwrap();

    assert_eq!(streamed.rgba, full.rgba);
    assert_eq!(streamed.statistics.triangles, full.statistics.triangles);
    assert_eq!(
        streamed.statistics.opaque_triangles,
        full.statistics.opaque_triangles
    );
    assert_eq!(
        streamed.statistics.cutout_triangles,
        full.statistics.cutout_triangles
    );
    assert_eq!(
        streamed.statistics.translucent_triangles,
        full.statistics.translucent_triangles
    );
}

#[test]
fn gpu_multiview_matches_single_views() {
    let scene = stone_scene();
    let mesh = build(&scene);
    let mut first = options(RenderBackend::Gpu);
    first.yaw = 45.0;
    let mut second = first.clone();
    second.yaw = 225.0;

    let first_output = match render_mesh(&scene, &mesh, &first) {
        Ok(output) => output,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU multi-view test: {error}");
            return;
        }
        Err(error) => panic!("single-view GPU render failed: {error}"),
    };
    let second_output = render_mesh(&scene, &mesh, &second).unwrap();

    let mut session = GpuRenderSession::new_views(&scene, &[first, second.clone()], None).unwrap();
    session.render_pages(&mesh.pages).unwrap();
    let outputs = session.finish_views().unwrap();

    assert_eq!(outputs.len(), 2);
    assert_eq!(outputs[0].rgba, first_output.rgba);
    assert_eq!(outputs[1].rgba, second_output.rgba);
    assert_eq!(
        outputs[0].statistics.triangles,
        first_output.statistics.triangles
    );
    assert_eq!(
        outputs[1].statistics.triangles,
        second_output.statistics.triangles
    );
}

#[test]
fn gpu_frame_session_no_readback_matches_readback() {
    let scene = stone_scene();
    let mesh = build(&scene);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let mut session = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU no-readback test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };

    let expected = session.render_frame(&options).unwrap();
    let statistics = session.render_frame_no_readback(&options).unwrap();
    let actual = session.readback_frame().unwrap();

    assert_eq!(actual.width, expected.width);
    assert_eq!(actual.height, expected.height);
    assert_eq!(actual.rgba, expected.rgba);
    assert!(statistics.triangles > 0);
    assert_eq!(session.size(), (options.width, options.height));
    assert_eq!(session.frame_texture().width(), options.width);
    assert_eq!(session.frame_view().texture().width(), options.width);
    session.wait_for_gpu().unwrap();
}

#[test]
fn gpu_frame_session_reuses_resident_mesh_across_cameras() {
    let scene = stone_scene();
    let mesh = build(&scene);
    let mut first = options(RenderBackend::Gpu);
    first.yaw = 45.0;
    first.sphere_fit = true;
    let mut second = first.clone();
    second.yaw = 225.0;

    let mut session = match GpuFrameSession::new(&scene, &mesh, &first, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU frame session test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let resident_bytes = session.resident_bytes();
    assert!(resident_bytes > 0);
    assert!(session.resident_quads() > 0);

    let first_output = session.render_frame(&first).unwrap();
    let second_output = session.render_frame(&second).unwrap();
    assert_eq!(session.resident_bytes(), resident_bytes);
    assert_ne!(first_output.rgba, second_output.rgba);

    let expected_first = render_mesh(&scene, &mesh, &first).unwrap();
    let expected_second = render_mesh(&scene, &mesh, &second).unwrap();
    compare_gpu_visual(&expected_first, &first_output);
    compare_gpu_visual(&expected_second, &second_output);

    let mut seen = Vec::new();
    session
        .render_frames(&[first, second], |index, output| {
            seen.push((index, output.rgba));
            Ok(())
        })
        .unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].0, 0);
    assert_eq!(seen[1].0, 1);
    assert_eq!(seen[0].1, first_output.rgba);
    assert_eq!(seen[1].1, second_output.rgba);
}

#[test]
fn gpu_textured_matches_cpu() {
    let pack = tempfile::tempdir().unwrap();
    support::pack(pack.path());
    let scene = scene(vec![region(
        "main",
        [0, 0, 0],
        [1, 1, 1],
        &["minecraft:stone"],
        &[0],
    )]);
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let mesh = build_mesh(&scene, &materials, &MeshLimits::default()).unwrap();
    let textures = materials.textures();
    let mut cache_hits = 0u32;

    for filter in [TextureFilter::Nearest, TextureFilter::Linear] {
        let mut cpu_options = options(RenderBackend::Cpu);
        cpu_options.texture_filter = filter;
        let mut gpu_options = cpu_options.clone();
        gpu_options.backend = RenderBackend::Gpu;
        let cpu = render_mesh_with_textures(&scene, &mesh, &cpu_options, &textures).unwrap();
        let gpu = match render_mesh_with_textures(&scene, &mesh, &gpu_options, &textures) {
            Ok(output) => output,
            Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
                eprintln!("skipping textured GPU parity test: {error}");
                return;
            }
            Err(error) => panic!("GPU textured render failed: {error}"),
        };
        assert_eq!(gpu.statistics.backend_used, RenderBackend::Gpu);
        if gpu.statistics.gpu.atlas_cache_hit {
            cache_hits += 1;
        }
        compare_gpu_visual(&cpu, &gpu);
    }

    assert!(
        cache_hits > 0,
        "the second view/filter must reuse the cached atlas"
    );
}

#[test]
fn gpu_compact_cutout_alpha_test_matches_cpu_on_every_face() {
    // The compact record packs the cutout flag in bit 3 and the shader
    // masks it; an opaque texture never exercises that, and every other
    // cutout test is untextured with alpha 255. A texture with
    // transparent texels makes the material catalog emit cutout quads,
    // so half of every face must be discarded on both paths.
    let pack = tempfile::tempdir().unwrap();
    support::cutout_pack(pack.path());
    let scene = scene(vec![region(
        "main",
        [0, 0, 0],
        [1, 1, 1],
        &["minecraft:stone"],
        &[0],
    )]);
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let mesh = build_mesh(&scene, &materials, &MeshLimits::default()).unwrap();
    let textures = materials.textures();
    assert!(
        mesh.statistics.cutout_quads > 0,
        "the transparent texture must produce cutout quads: {:?}",
        mesh.statistics
    );

    // Four yaws at two elevations expose all six faces of a lone block.
    for yaw in [0.0f32, 90.0, 180.0, 270.0] {
        for elevation in [30.0f32, -30.0] {
            let mut cpu_options = options(RenderBackend::Cpu);
            cpu_options.yaw = yaw;
            cpu_options.elevation = elevation;
            let mut gpu_options = cpu_options.clone();
            gpu_options.backend = RenderBackend::Gpu;
            let cpu = render_mesh_with_textures(&scene, &mesh, &cpu_options, &textures).unwrap();
            let mut session = match GpuFrameSession::new_interactive(
                &scene,
                &mesh,
                &gpu_options,
                Some(&textures),
            ) {
                Ok(session) => session,
                Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
                    eprintln!("skipping compact cutout parity test: {error}");
                    return;
                }
                Err(error) => panic!("interactive session failed: {error}"),
            };
            let gpu = session.render_frame(&gpu_options).unwrap();
            let stats = differences(&cpu, &gpu);
            assert_eq!(
                stats.gpu_only, 0,
                "yaw {yaw} elevation {elevation}: the compact path drew {} pixels the CPU discarded, so the cutout alpha test did not run on that face",
                stats.gpu_only
            );
            assert_eq!(
                stats.cpu_only, 0,
                "yaw {yaw} elevation {elevation}: the compact path dropped {} pixels the CPU kept",
                stats.cpu_only
            );
            // A UV rotation that keeps the coverage but moves the texture
            // shows up here and nowhere else.
            assert!(
                stats.max_delta <= 2,
                "yaw {yaw} elevation {elevation}: max channel delta {} over {} differing pixels",
                stats.max_delta,
                stats.differing
            );
        }
    }
}

#[test]
fn gpu_matches_cpu_over_solid_backgrounds() {
    let scene = stone_scene();
    let mesh = build(&scene);
    for color in [Rgba::new(10, 20, 30, 255), Rgba::new(10, 20, 30, 128)] {
        let mut cpu_options = options(RenderBackend::Cpu);
        cpu_options.background = Background::Solid(color);
        let mut gpu_options = cpu_options.clone();
        gpu_options.backend = RenderBackend::Gpu;
        let cpu = render_mesh(&scene, &mesh, &cpu_options).unwrap();
        let gpu = match render_mesh(&scene, &mesh, &gpu_options) {
            Ok(output) => output,
            Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
                eprintln!("skipping GPU background test: {error}");
                return;
            }
            Err(error) => panic!("GPU background render failed: {error}"),
        };
        compare_gpu_visual(&cpu, &gpu);
    }
}

#[test]
fn auto_keeps_small_meshes_on_the_cpu() {
    let scene = stone_scene();
    let mesh = build(&scene);
    let output = render_mesh(&scene, &mesh, &options(RenderBackend::Auto)).unwrap();
    assert_eq!(output.statistics.backend_used, RenderBackend::Cpu);
}

#[test]
fn explicit_gpu_rejects_streaming() {
    let scene = stone_scene();
    let mesh = build(&scene);
    let mut options = options(RenderBackend::Gpu);
    options.force_streaming = true;
    let error = render_mesh(&scene, &mesh, &options).unwrap_err();
    assert_eq!(error.code, RenderErrorCode::InvalidOptions);
}
