//! Stream prepared scene pages to a fallible renderer without building a full mesh.
use super::preparation::Stage;
use crate::CliError;
use blockscope_entity_mesh::PreparedSceneStream;
#[cfg(feature = "gpu")]
use blockscope_mesh::estimate_mesh_quads;
#[cfg(not(feature = "gpu"))]
use blockscope_mesh::{BlockCatalog, NO_TEXTURE};
use blockscope_mesh::{MeshBuildOptions, MeshLimits, MeshPage, ModelQuad, PageProgress};
#[cfg(feature = "gpu")]
use blockscope_render::GpuRenderSession;
#[cfg(not(feature = "gpu"))]
use blockscope_render::uses_portal_effect;
use blockscope_render::{
    RenderBackend, RenderError, RenderOptions, RenderOutput, StreamingRenderer,
};
use blockscope_scene::Scene;
use std::ops::ControlFlow;
use std::time::{Duration, Instant};

/// Amortize CPU projection and tile barriers without retaining the full mesh.
const STREAM_RENDER_QUADS: usize = 150_000;

/// Check an explicit GPU request before allocating a renderer on a no-GPU build.
#[cfg(not(feature = "gpu"))]
fn stream_requires_portal_cpu(
    scene: &Scene,
    prepared: &PreparedSceneStream<'_>,
) -> Result<bool, CliError> {
    let textures = &prepared.textures;
    if !textures.has_effects() {
        return Ok(false);
    }
    // A cached texture or a state overwritten by a later region needn't draw
    // the effect. Use the raw counts only to rule out a probe.
    if !prepared.uses_supplemental_portal
        && !scene.statistics.blocks.keys().any(|state| {
            prepared
                .snapshot
                .resolve(state)
                .model
                .quads
                .iter()
                .any(|quad| {
                    quad.texture != NO_TEXTURE && textures.portal_effect(quad.texture).is_some()
                })
        })
    {
        return Ok(false);
    }

    let flow = prepared
        .try_stream_pages(None, |pages| {
            if uses_portal_effect(&pages, Some(textures)) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .map_err(|error| CliError::input(error.to_string()))?;
    Ok(flow.is_break())
}

/// Deliver pages in scene order and stop meshing on the first renderer error.
pub(crate) fn render_stream_pages(
    prepared: &PreparedSceneStream<'_>,
    progress: Option<PageProgress<'_>>,
    mut render: impl FnMut(&[MeshPage]) -> Result<(), RenderError>,
) -> Result<(f64, f64), CliError> {
    let (mesh_ms, render_ms, _) = draw_stream(prepared, progress, false, None, &mut render)?;
    Ok((mesh_ms, render_ms))
}

fn draw_stream(
    prepared: &PreparedSceneStream<'_>,
    progress: Option<PageProgress<'_>>,
    batch: bool,
    keep: Option<&dyn Fn(&ModelQuad) -> bool>,
    mut render: impl FnMut(&[MeshPage]) -> Result<(), RenderError>,
) -> Result<(f64, f64, u64), CliError> {
    let started = Instant::now();
    let mut render_time = Duration::ZERO;
    let mut draw = |pages: &[MeshPage]| {
        let start = Instant::now();
        let result = render(pages);
        render_time += start.elapsed();
        result
    };
    let mut pending = Vec::new();
    let mut pending_quads = 0;
    let mut submitted = 0;
    let mut feed = |pages: Vec<MeshPage>| -> Result<(), RenderError> {
        submitted += pages
            .iter()
            .map(|page| page.quads.len() as u64)
            .sum::<u64>();
        if !batch {
            return draw(&pages);
        }
        // Fill the remaining space with complete, ordered fragments. A single
        // oversized page still draws alone.
        for page in pages {
            let quads = page.quads.len();
            if !pending.is_empty() && pending_quads + quads > STREAM_RENDER_QUADS {
                draw(&pending)?;
                pending.clear();
                pending_quads = 0;
            }
            pending_quads += quads;
            pending.push(page);
            if pending_quads >= STREAM_RENDER_QUADS {
                draw(&pending)?;
                pending.clear();
                pending_quads = 0;
            }
        }
        Ok(())
    };
    let flow = prepared
        .try_stream_pages_with_filter(progress, keep, |pages| match feed(pages) {
            Ok(()) => ControlFlow::Continue(()),
            Err(error) => ControlFlow::Break(error),
        })
        .map_err(|error| CliError::input(error.to_string()))?;
    let stats = match flow {
        ControlFlow::Continue(stats) => stats,
        ControlFlow::Break(error) => return Err(error.into()),
    };
    if !pending.is_empty() {
        draw(&pending)?;
    }
    Ok((
        started.elapsed().saturating_sub(render_time).as_secs_f64() * 1000.,
        render_time.as_secs_f64() * 1000.,
        stats.quads - submitted,
    ))
}

enum StreamTarget<'a> {
    Cpu(Box<StreamingRenderer<'a>>),
    #[cfg(feature = "gpu")]
    Gpu(Box<GpuRenderSession>),
}

impl StreamTarget<'_> {
    fn finish(self) -> Result<RenderOutput, RenderError> {
        match self {
            Self::Cpu(renderer) => renderer.finish(),
            #[cfg(feature = "gpu")]
            Self::Gpu(renderer) => renderer.finish(),
        }
    }
}

/// Resolve a stream's backend once, before allocating a renderer for any view.
pub(crate) fn stream_backend(
    scene: &Scene,
    prepared: &PreparedSceneStream<'_>,
    options: &RenderOptions,
    view_count: usize,
    limits: &MeshLimits,
    mesh_options: MeshBuildOptions,
) -> Result<RenderBackend, CliError> {
    let mut backend = options.backend;
    if prepared.requires_cpu {
        backend = RenderBackend::Cpu;
    }
    #[cfg(not(feature = "gpu"))]
    {
        let _ = (view_count, limits, mesh_options);
        if backend == RenderBackend::Auto
            || (backend == RenderBackend::Gpu && stream_requires_portal_cpu(scene, prepared)?)
        {
            backend = RenderBackend::Cpu;
        }
    }
    #[cfg(feature = "gpu")]
    if backend == RenderBackend::Auto {
        // Sample a bounded number of pages before allocating a GPU session.
        const POLICY_SAMPLE_PAGES: usize = 32;
        let estimate = estimate_mesh_quads(
            scene,
            &prepared.snapshot,
            limits,
            POLICY_SAMPLE_PAGES,
            options.threads,
            mesh_options,
        )?
        .saturating_add(prepared.report.entities.quads);
        backend = crate::backend_decision(
            scene,
            options,
            estimate,
            true,
            Some(&prepared.textures),
            view_count,
        )
        .backend;
    }
    Ok(backend)
}

/// Render one view from reusable preparation. The caller sets the camera bounds.
/// Returns the output and the mesh and render times, in milliseconds.
pub(crate) fn stream_view(
    scene: &Scene,
    prepared: &PreparedSceneStream<'_>,
    options: &RenderOptions,
    backend: RenderBackend,
    progress: Option<PageProgress<'_>>,
    preparation_timing: bool,
) -> Result<(RenderOutput, f64, f64), CliError> {
    let setup_started = Instant::now();
    let setup_timing = Stage::new(preparation_timing, "renderer_init");
    let textures = Some(&prepared.textures);
    let cpu = || StreamingRenderer::new(scene, options, textures);
    let mut renderer = if backend == RenderBackend::Gpu {
        #[cfg(feature = "gpu")]
        let gpu = GpuRenderSession::new(scene, options, textures)
            .map(|renderer| StreamTarget::Gpu(Box::new(renderer)))
            .map_err(CliError::from);
        #[cfg(not(feature = "gpu"))]
        let gpu = Err(CliError::input(
            "BACKEND_UNAVAILABLE: the GPU backend is not enabled in this build",
        ));
        match gpu {
            Ok(renderer) => renderer,
            Err(error)
                if options.backend == RenderBackend::Auto && error.is_backend_unavailable() =>
            {
                crate::ui::errln!(
                    "{}warning:{:#} GPU setup failed, falling back to CPU streaming: {}",
                    crate::ui::WARNING,
                    crate::ui::WARNING,
                    error.message
                );
                StreamTarget::Cpu(Box::new(cpu()?))
            }
            Err(error) => return Err(error),
        }
    } else {
        StreamTarget::Cpu(Box::new(cpu()?))
    };
    drop(setup_timing);
    let setup_ms = setup_started.elapsed().as_secs_f64() * 1000.;
    let (mesh_ms, draw_ms, culled) = match &mut renderer {
        StreamTarget::Cpu(renderer) => {
            let keep = renderer.model_face_filter();
            draw_stream(prepared, progress, true, Some(&keep), |pages| {
                renderer.render_pages(pages)
            })?
        }
        #[cfg(feature = "gpu")]
        StreamTarget::Gpu(renderer) => draw_stream(prepared, progress, false, None, |pages| {
            renderer.render_pages(pages)
        })?,
    };
    let finish_started = Instant::now();
    let mut output = renderer.finish()?;
    output.statistics.culled_backfaces += culled;
    let finish_ms = finish_started.elapsed().as_secs_f64() * 1000.;
    Ok((output, mesh_ms, setup_ms + draw_ms + finish_ms))
}

#[test]
fn cpu_draws_keep_each_mesh_batch_intact_across_page_fragments() {
    use blockscope_entity_mesh::{ScenePreparationOptions, prepare_scene_stream};
    use blockscope_scene::{BlockStateKey, PackedIndices, Region};

    // Two six-page batches. The solid layers cull enough glass to leave
    // room for only part of the next batch's first page in the first draw.
    let cells = (0..12 * 4096)
        .map(|i| {
            if i / 256 < 12 {
                0
            } else {
                (i + i / 16 + i / 256) % 2
            }
        })
        .collect::<Vec<_>>();
    let region = Region {
        name: "glass".into(),
        origin: [0; 3],
        size: [16, 12 * 16, 16],
        data_version: 3700,
        palette: vec![
            BlockStateKey::simple("minecraft:red_stained_glass"),
            BlockStateKey::simple("minecraft:blue_stained_glass"),
        ],
        states: PackedIndices::from_values(1, &cells).unwrap(),
        block_entities: vec![],
        entities: vec![],
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    let scene = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    let options = ScenePreparationOptions {
        threads: 8,
        ..Default::default()
    };
    let prepared = prepare_scene_stream(&scene, None, &MeshLimits::default(), options).unwrap();
    let mut draws = Vec::new();
    draw_stream(&prepared, None, true, Some(&|_| true), |pages| {
        draws.push((pages[0].origin[1], pages.last().unwrap().origin[1]));
        Ok(())
    })
    .unwrap();
    assert_eq!(draws, [(0, 80), (96, 176)]);
}
