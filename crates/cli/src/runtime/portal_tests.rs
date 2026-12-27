use super::{render_views_with, resolve_view_backends};
use blockscope_material::TextureSet;
use blockscope_mesh::{ColorBlockCatalog, MeshLimits, build_mesh};
use blockscope_render::{RenderBackend, RenderOptions};
use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};

#[test]
fn projected_view_batches_use_the_compiled_backend_and_keep_ordinary_gpu_requests() {
    let scene = Scene::new(
        SceneMetadata::default(),
        vec![Region {
            name: "main".to_string(),
            origin: [0; 3],
            size: [1; 3],
            data_version: 3700,
            palette: vec![BlockStateKey::simple("minecraft:stone")],
            states: PackedIndices::from_values(2, &[0]).unwrap(),
            block_entities: Vec::new(),
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        Vec::new(),
    )
    .unwrap();
    let mut mesh = build_mesh(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
    )
    .unwrap();
    let mut textures = TextureSet::new();
    let sky = textures.insert_rgba(1, 1, vec![10, 20, 30, 255]).unwrap();
    let layers = textures.insert_rgba(1, 1, vec![50, 60, 70, 255]).unwrap();
    let portal = textures.insert_portal_effect(sky, layers, true).unwrap();
    for quad in &mut mesh.pages[0].quads {
        quad.texture = portal;
    }

    let first = RenderOptions {
        backend: RenderBackend::Gpu,
        width: 64,
        height: 64,
        ..Default::default()
    };
    let mut second = first.clone();
    second.yaw += 90.0;
    let views = [first, second];
    let mut backends = Vec::new();
    let result = render_views_with(
        &scene,
        &mesh,
        Some(&textures),
        &views,
        2,
        None,
        |output, _, _| {
            assert!(output.statistics.textured_triangles > 0);
            assert!(output.rgba.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
            backends.push(output.statistics.backend_used);
            Ok(())
        },
    );
    #[cfg(feature = "gpu")]
    if blockscope_render::gpu_adapter_info().is_none_or(|info| info.software) {
        assert!(result.unwrap_err().is_backend_unavailable());
    } else {
        result.unwrap();
        assert_eq!(backends, [RenderBackend::Gpu; 2]);
    }
    #[cfg(not(feature = "gpu"))]
    {
        result.unwrap();
        assert_eq!(backends, [RenderBackend::Cpu; 2]);
    }

    for quad in &mut mesh.pages[0].quads {
        quad.texture = sky;
    }
    let resolved = resolve_view_backends(&scene, &mesh, Some(&textures), &views);
    assert_eq!(
        resolved.iter().map(|view| view.backend).collect::<Vec<_>>(),
        [RenderBackend::Gpu; 2]
    );
}
