//! Stream owned pages to a fallible renderer without building a full mesh.
use crate::CliError;
use blockscope_material::{MaterialSnapshot, TextureSet};
use blockscope_mesh::{
    BlockCatalog, ColorBlockCatalog, MeshBuildOptions, MeshError, MeshLimits, MeshPage,
    MeshStatistics, MeshStream, ModelQuad, NO_TEXTURE, PageProgress, try_stream_mesh,
};
#[cfg(feature = "gpu")]
use blockscope_render::GpuRenderSession;
use blockscope_render::{
    RenderBackend, RenderError, RenderOptions, RenderOutput, StreamingRenderer, uses_portal_effect,
};
use blockscope_scene::Scene;
use std::ops::ControlFlow;
use std::time::{Duration, Instant};

/// Check an explicit GPU request before allocating a renderer on a no-GPU build.
pub(crate) fn stream_requires_portal_cpu(
    scene: &Scene,
    snapshot: Option<&MaterialSnapshot>,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
) -> Result<bool, MeshError> {
    if cfg!(feature = "gpu") {
        return Ok(false);
    }
    let Some(snapshot) = snapshot.filter(|snapshot| snapshot.textures().has_effects()) else {
        return Ok(false);
    };
    let textures = snapshot.textures();
    // A cached texture or a state overwritten by a later region needn't draw
    // the effect. Use the raw counts only to rule out a probe.
    if !scene.statistics.blocks.keys().any(|state| {
        snapshot.resolve(state).model.quads.iter().any(|quad| {
            quad.texture != NO_TEXTURE && textures.portal_effect(quad.texture).is_some()
        })
    }) {
        return Ok(false);
    }

    let flow = try_stream_mesh(scene, snapshot, limits, threads, options, None, |pages| {
        if uses_portal_effect(&pages, Some(textures)) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })?;
    Ok(flow.is_break())
}

pub(crate) fn try_scene_stream(
    scene: &Scene,
    snapshot: Option<&MaterialSnapshot>,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
    progress: Option<PageProgress<'_>>,
    consume: impl FnMut(Vec<MeshPage>) -> Result<(), CliError>,
) -> Result<MeshStatistics, CliError> {
    stream_pages(
        MeshStream {
            scene,
            limits,
            threads,
            options,
            progress,
        },
        snapshot,
        None,
        consume,
    )
}

fn stream_pages(
    stream: MeshStream<'_>,
    snapshot: Option<&MaterialSnapshot>,
    keep: Option<&dyn Fn(&ModelQuad) -> bool>,
    mut consume: impl FnMut(Vec<MeshPage>) -> Result<(), CliError>,
) -> Result<MeshStatistics, CliError> {
    let sink = |pages| match consume(pages) {
        Ok(()) => ControlFlow::Continue(()),
        Err(e) => ControlFlow::Break(e),
    };
    let flow = match snapshot {
        Some(snapshot) => stream.try_for_each(snapshot, keep, sink),
        None => {
            let catalog = ColorBlockCatalog::new().map_err(CliError::internal)?;
            let states = stream
                .scene
                .regions
                .iter()
                .flat_map(|region| region.palette.iter().cloned());
            let snapshot = catalog.snapshot(states);
            stream.try_for_each(&snapshot, keep, sink)
        }
    }?;
    match flow {
        ControlFlow::Continue(stats) => Ok(stats),
        ControlFlow::Break(e) => Err(e),
    }
}

/// Streaming renderer selected for a single view.
pub(crate) enum StreamTarget<'a> {
    Cpu(Box<StreamingRenderer<'a>>),
    #[cfg(feature = "gpu")]
    Gpu(Box<GpuRenderSession>),
}

pub(crate) struct DrawnStream<'a> {
    renderer: StreamTarget<'a>,
    culled: u64,
    pub(crate) chunk_ms: f64,
}

impl<'a> StreamTarget<'a> {
    pub(crate) fn draw(
        mut self,
        stream: MeshStream<'_>,
        snapshot: Option<&MaterialSnapshot>,
    ) -> Result<DrawnStream<'a>, CliError> {
        let mut elapsed = Duration::ZERO;
        let culled = match &mut self {
            Self::Cpu(renderer) => {
                let filter = renderer.model_face_filter();
                let mut pending = Vec::new();
                let mut count = 0;
                let mut submitted = 0;
                let mut draw = |pages: &[MeshPage]| -> Result<(), RenderError> {
                    let start = Instant::now();
                    renderer.render_pages(pages)?;
                    elapsed += start.elapsed();
                    Ok(())
                };
                let stats = stream_pages(stream, snapshot, Some(&filter), |pages| {
                    for page in pages {
                        count += page.quads.len();
                        pending.push(page);
                    }
                    if count >= super::STREAM_RENDER_QUADS {
                        draw(&pending)?;
                        submitted += count as u64;
                        pending.clear();
                        count = 0;
                    }
                    Ok(())
                })?;
                if !pending.is_empty() {
                    draw(&pending)?;
                    submitted += count as u64;
                }
                stats.quads - submitted
            }
            #[cfg(feature = "gpu")]
            Self::Gpu(renderer) => {
                stream_pages(stream, snapshot, None, |pages| {
                    let start = Instant::now();
                    renderer.render_pages(&pages)?;
                    elapsed += start.elapsed();
                    Ok(())
                })?;
                0
            }
        };
        Ok(DrawnStream {
            renderer: self,
            culled,
            chunk_ms: elapsed.as_secs_f64() * 1000.,
        })
    }
}

impl DrawnStream<'_> {
    pub(crate) fn finish(self) -> Result<RenderOutput, RenderError> {
        let mut output = match self.renderer {
            StreamTarget::Cpu(renderer) => (*renderer).finish(),
            #[cfg(feature = "gpu")]
            StreamTarget::Gpu(renderer) => (*renderer).finish(),
        }?;
        output.statistics.culled_backfaces += self.culled;
        Ok(output)
    }
}

pub(crate) fn stream_target<'a>(
    backend: RenderBackend,
    scene: &Scene,
    options: &'a RenderOptions,
    textures: Option<&'a TextureSet>,
) -> Result<StreamTarget<'a>, CliError> {
    match backend {
        RenderBackend::Cpu => Ok(StreamTarget::Cpu(Box::new(StreamingRenderer::new(
            scene, options, textures,
        )?))),
        #[cfg(feature = "gpu")]
        RenderBackend::Gpu => Ok(StreamTarget::Gpu(Box::new(GpuRenderSession::new(
            scene, options, textures,
        )?))),
        #[cfg(not(feature = "gpu"))]
        RenderBackend::Gpu => Err(CliError::input(
            "BACKEND_UNAVAILABLE: the GPU backend is not enabled in this build",
        )),
        RenderBackend::Auto => Err(CliError::input(
            "INVALID_RENDER_OPTIONS: auto streaming is not supported",
        )),
    }
}
