mod support;

use blockscope_material::{TextureFilter, TextureSet};
use blockscope_mesh::{
    BlockCatalog, FaceDirection, Mesh, MeshBuildOptions, ResolvedBlock, Rgba,
    build_mesh_with_options, full_cube_model,
};
use blockscope_render::{RenderBackend, RenderOptions, render_mesh_with_textures};
use blockscope_scene::{BlockStateKey, Scene};
use std::sync::Arc;
use support::{region, scene};

struct Surfaces {
    portal: u16,
    gateway: u16,
}

impl BlockCatalog for Surfaces {
    fn resolve(&self, state: &BlockStateKey) -> ResolvedBlock {
        let mut model = full_cube_model();
        let quads = &mut Arc::make_mut(&mut model).quads;
        quads.retain(|q| matches!(q.face, FaceDirection::South | FaceDirection::North));
        for quad in quads {
            quad.texture = if state.name == "test:portal" {
                self.portal
            } else {
                self.gateway
            };
            quad.tint = Rgba::new(18, 54, 90, 255);
            for v in &mut quad.vertices {
                v[2] = 4.0 + v[2] * 0.5;
            }
        }
        ResolvedBlock {
            model,
            color: Rgba::WHITE,
            layer: blockscope_mesh::RenderLayer::Opaque,
            known: true,
        }
    }
}

fn fixture() -> (Scene, Mesh, TextureSet, Surfaces) {
    let scene = scene(vec![region(
        "main",
        [0; 3],
        [2, 1, 1],
        &["test:portal", "test:gateway"],
        &[0, 1],
    )]);
    let mut source = TextureSet::new();
    let sky = (0..4).flat_map(|i| [200 * (i % 2), 200 * (i / 2), 32, 0]);
    let stars = (0..16).flat_map(|i| {
        let (x, y) = (i % 4, i / 4);
        [8 + x * 24, 6 + y * 24, 8 + (x ^ y) * 16, 0]
    });
    let sky = source.insert_rgba(2, 2, sky.collect()).unwrap();
    let stars = source.insert_rgba(4, 4, stars.collect()).unwrap();
    let portal = source.insert_portal_effect(sky, stars, false).unwrap();
    let gateway = source.insert_portal_effect(sky, stars, true).unwrap();
    // Move the inputs to different slots, in reverse order, next to an ordinary texture.
    let mut textures = TextureSet::new();
    textures.insert_rgba(1, 1, vec![255; 4]).unwrap();
    textures.append_texture(&source, stars).unwrap();
    let surfaces = Surfaces {
        portal: textures.append_texture(&source, portal).unwrap(),
        gateway: textures.append_texture(&source, gateway).unwrap(),
    };
    let mesh = build_mesh_with_options(
        &scene,
        &surfaces,
        &Default::default(),
        MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
    )
    .unwrap();
    (scene, mesh, textures, surfaces)
}

fn options(backend: RenderBackend) -> RenderOptions {
    RenderOptions {
        width: 32,
        height: 16,
        padding: 0.0,
        yaw: 0.0,
        elevation: 0.0,
        supersample: 2,
        texture_filter: TextureFilter::Nearest,
        threads: 1,
        backend,
        ..Default::default()
    }
}

#[test]
fn small_auto_views_and_builds_without_gpu_keep_the_cpu_result() {
    let (scene, mesh, textures, _) = fixture();
    for force_streaming in [false, true] {
        let mut opts = options(RenderBackend::Cpu);
        opts.force_streaming = force_streaming;
        let exact = render_mesh_with_textures(&scene, &mesh, &opts, &textures).unwrap();
        let mut check_cpu = |backend| {
            opts.backend = backend;
            let output = render_mesh_with_textures(&scene, &mesh, &opts, &textures).unwrap();
            assert_eq!(output.statistics.backend_used, RenderBackend::Cpu);
            assert_eq!(output.rgba, exact.rgba);
        };
        check_cpu(RenderBackend::Auto);
        #[cfg(not(feature = "gpu"))]
        check_cpu(RenderBackend::Gpu);
    }
}

#[cfg(feature = "gpu")]
fn hardware() -> bool {
    let adapter = blockscope_render::gpu_adapter_info();
    eprintln!("portal GPU adapter: {adapter:?}");
    adapter.is_some_and(|adapter| !adapter.software)
}

#[cfg(feature = "gpu")]
fn views() -> [RenderOptions; 2] {
    let first = options(RenderBackend::Gpu);
    let mut second = first.clone();
    second.yaw = 180.0;
    second.texture_filter = TextureFilter::Linear;
    [first, second]
}

#[cfg(feature = "gpu")]
fn check_pixels(
    scene: &Scene,
    mesh: &Mesh,
    textures: &TextureSet,
    view: &RenderOptions,
    output: &blockscope_render::RenderOutput,
) {
    assert_eq!(output.statistics.backend_used, RenderBackend::Gpu);
    let mut cpu = view.clone();
    cpu.backend = RenderBackend::Cpu;
    let exact = render_mesh_with_textures(scene, mesh, &cpu, textures).unwrap();
    assert_eq!(output.rgba.len(), exact.rgba.len());
    // The GPU resolves from an RGBA8 target; the CPU rounds after downsampling.
    for (i, (&a, &b)) in output.rgba.iter().zip(&exact.rgba).enumerate() {
        if i % 4 == 3 {
            assert_eq!(a, 255, "alpha at pixel {}", i / 4);
        } else {
            assert!(a.abs_diff(b) <= 1, "byte {i}: GPU {a}, CPU {b}");
        }
    }
}

#[cfg(feature = "gpu")]
#[test]
fn offline_portals_write_opaque_depth_against_crossing_geometry() {
    use blockscope_mesh::{NO_TEXTURE, Quad, RenderLayer, Vertex};

    let (scene, mut mesh, textures, _) = fixture();
    let page = &mut mesh.pages[0];
    for quad in &mut page.quads {
        quad.ao = [0, 1, 2, 3];
        quad.color = [0; 4];
    }
    let corners = [[0., 0., 0.5], [2., 0., 1.], [2., 1., 1.], [0., 1., 0.5]];
    page.quads.push(Quad::new(
        corners.map(|position| Vertex {
            position,
            uv: [0; 2],
        }),
        [0., 0., 1.],
        [255, 0, 0, 255],
        [3; 4],
        NO_TEXTURE,
        RenderLayer::Opaque,
        true,
        &mut page.float_positions,
        &mut page.float_normals,
    ));
    let opts = options(RenderBackend::Gpu);
    let result = render_mesh_with_textures(&scene, &mesh, &opts, &textures);
    if !hardware() {
        assert_eq!(
            result.unwrap_err().code,
            blockscope_render::RenderErrorCode::BackendUnavailable
        );
        return;
    }
    let output = result.unwrap();
    check_pixels(&scene, &mesh, &textures, &opts, &output);
    assert!(output.rgba[1] > 0);
    assert_eq!(&output.rgba[4 * 24 + 1..4 * 24 + 4], &[0, 0, 255]);
}

#[cfg(feature = "gpu")]
#[test]
fn direct_frame_sessions_project_both_effects_in_each_resident_layout() {
    use blockscope_render::GpuFrameSession;

    if !hardware() {
        return;
    }
    let (scene, mesh, textures, _) = fixture();
    let views = views();
    for (layout, session) in [
        (
            "",
            GpuFrameSession::new(&scene, &mesh, &views[0], Some(&textures)),
        ),
        (
            "arena",
            GpuFrameSession::new_interactive(&scene, &mesh, &views[0], Some(&textures)),
        ),
        (
            "state",
            GpuFrameSession::new_interactive_state(&scene, &mesh, &views[0], Some(&textures)),
        ),
    ] {
        let mut session = session.unwrap();
        if !layout.is_empty() {
            assert!(session.compact_quads() > 0);
        }
        for view in &views {
            let output = session.render_frame(view).unwrap();
            assert_eq!(output.statistics.resident_layout, layout);
            check_pixels(&scene, &mesh, &textures, view, &output);
        }
    }
}

#[cfg(feature = "gpu")]
#[test]
fn streamed_gpu_views_project_remapped_effects_and_keep_ordinary_textures() {
    use blockscope_render::GpuRenderSession;

    if !hardware() {
        return;
    }
    let (scene, mut mesh, textures, _) = fixture();
    let views = views();
    for ordinary in [false, true] {
        if ordinary {
            for quad in &mut mesh.pages[0].quads {
                quad.texture = 0;
            }
        }
        let mut session = GpuRenderSession::new_views(&scene, &views, Some(&textures)).unwrap();
        session.render_pages(&mesh.pages).unwrap();
        let outputs = session.finish_views().unwrap();
        assert_eq!(outputs.len(), 2);
        for (view, output) in views.iter().zip(outputs) {
            assert!(output.statistics.textured_triangles > 0);
            check_pixels(&scene, &mesh, &textures, view, &output);
        }
    }
    let output = render_mesh_with_textures(&scene, &mesh, &views[0], &textures).unwrap();
    assert_eq!(output.statistics.backend_used, RenderBackend::Gpu);
}

#[cfg(feature = "gpu")]
#[test]
fn resident_pages_project_the_same_material_after_a_camera_change() {
    use blockscope_mesh::PageMesher;
    use blockscope_render::PageResidencySession;

    if !hardware() {
        return;
    }
    let (scene, mesh, textures, surfaces) = fixture();
    let views = views();
    let mesher =
        PageMesher::new(&scene, &surfaces, &Default::default(), Default::default()).unwrap();
    let mut session = PageResidencySession::new(
        mesher,
        &scene,
        &views[0],
        Some(&textures),
        1,
        PageResidencySession::slot_bytes(),
        1,
    )
    .unwrap();
    for view in &views {
        let output = session.render_frame(view).unwrap();
        assert_eq!(output.statistics.resident_pages, 1);
        assert_eq!(output.statistics.missing_pages, 0);
        check_pixels(&scene, &mesh, &textures, view, &output);
    }
}
