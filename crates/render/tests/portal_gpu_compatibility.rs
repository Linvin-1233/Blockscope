mod support;

use blockscope_material::TextureSet;
use blockscope_mesh::{ColorBlockCatalog, Mesh, MeshLimits, build_mesh};
use blockscope_render::{RenderBackend, RenderOptions, render_mesh_with_textures};
use blockscope_scene::Scene;
use support::{region, scene};

fn fixture() -> (Scene, Mesh, TextureSet, u16) {
    let scene = scene(vec![region(
        "main",
        [0, 0, 0],
        [1, 1, 1],
        &["minecraft:stone"],
        &[0],
    )]);
    let mut mesh = build_mesh(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
    )
    .unwrap();
    let mut textures = TextureSet::new();
    let sky = textures.insert_rgba(1, 1, vec![10, 20, 30, 255]).unwrap();
    let layers = textures.insert_rgba(1, 1, vec![50, 60, 70, 255]).unwrap();
    let portal = textures.insert_portal_effect(sky, layers, false).unwrap();
    for quad in &mut mesh.pages[0].quads {
        quad.texture = portal;
    }
    (scene, mesh, textures, sky)
}

fn options(backend: RenderBackend) -> RenderOptions {
    RenderOptions {
        width: 64,
        height: 64,
        threads: 1,
        backend,
        ..Default::default()
    }
}

#[test]
fn offline_portal_views_render_with_the_cpu_backend() {
    let (scene, mesh, textures, _) = fixture();
    for force_streaming in [false, true] {
        let mut opts = options(RenderBackend::Cpu);
        opts.force_streaming = force_streaming;
        let exact = render_mesh_with_textures(&scene, &mesh, &opts, &textures).unwrap();
        for backend in [RenderBackend::Gpu, RenderBackend::Auto] {
            opts.backend = backend;
            let output = render_mesh_with_textures(&scene, &mesh, &opts, &textures).unwrap();
            assert_eq!(output.statistics.backend_used, RenderBackend::Cpu);
            assert_eq!(output.rgba, exact.rgba);
        }
    }
}

#[cfg(feature = "gpu")]
#[test]
fn direct_frame_sessions_reject_the_portal_before_gpu_setup() {
    use blockscope_render::{GpuFrameSession, RenderErrorCode};

    let (scene, mesh, textures, _) = fixture();
    let opts = options(RenderBackend::Gpu);
    for session in [
        GpuFrameSession::new(&scene, &mesh, &opts, Some(&textures)),
        GpuFrameSession::new_interactive(&scene, &mesh, &opts, Some(&textures)),
    ] {
        let Err(error) = session else {
            panic!("GPU frame session accepted projected portal geometry");
        };
        assert_eq!(error.code, RenderErrorCode::BackendUnavailable);
        assert!(error.message.contains("projected end portal"));
    }
}

#[cfg(feature = "gpu")]
#[test]
fn streamed_gpu_views_reject_referenced_effects_and_keep_ordinary_textures() {
    use blockscope_render::{GpuRenderSession, RenderErrorCode};

    let (scene, mut mesh, textures, sky) = fixture();
    let first = options(RenderBackend::Gpu);
    let mut second = first.clone();
    second.yaw += 90.0;
    let views = [first.clone(), second];
    let mut session = match GpuRenderSession::new_views(&scene, &views, Some(&textures)) {
        Ok(session) => session,
        Err(error)
            if error.code == RenderErrorCode::BackendUnavailable
                && blockscope_render::gpu_adapter_info().is_none() =>
        {
            eprintln!("skipping streamed GPU submission: {error}");
            return;
        }
        Err(error) => panic!("{error}"),
    };

    let error = session.render_pages(&mesh.pages).unwrap_err();
    assert_eq!(error.code, RenderErrorCode::BackendUnavailable);
    assert!(error.message.contains("projected end portal"));

    for quad in &mut mesh.pages[0].quads {
        quad.texture = sky;
    }
    session.render_pages(&mesh.pages).unwrap();
    let outputs = session.finish_views().unwrap();
    assert_eq!(outputs.len(), 2);
    for output in outputs {
        assert_eq!(output.statistics.backend_used, RenderBackend::Gpu);
        assert!(output.statistics.textured_triangles > 0);
    }
    let output = render_mesh_with_textures(&scene, &mesh, &first, &textures).unwrap();
    assert_eq!(output.statistics.backend_used, RenderBackend::Gpu);
}
