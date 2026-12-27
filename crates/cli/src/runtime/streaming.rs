//! Stream owned pages to a fallible renderer without building a full mesh.
use crate::CliError;
use blockscope_material::{MaterialSnapshot, TextureSet};
use blockscope_mesh::{
    BlockCatalog, ColorBlockCatalog, MeshBuildOptions, MeshError, MeshLimits, MeshPage,
    MeshStatistics, NO_TEXTURE, PageProgress, try_stream_mesh,
};
#[cfg(feature = "gpu")]
use blockscope_render::GpuRenderSession;
use blockscope_render::{
    RenderBackend, RenderError, RenderOptions, RenderOutput, StreamingRenderer, uses_portal_effect,
};
use blockscope_scene::Scene;
use std::ops::ControlFlow;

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

/// Build a streaming mesh whose chunks are handed to `sink` by value.
pub(crate) fn build_scene_mesh_streaming_owned<F>(
    scene: &Scene,
    snapshot: Option<&MaterialSnapshot>,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
    progress: Option<PageProgress<'_>>,
    mut sink: F,
) -> Result<MeshStatistics, CliError>
where
    F: FnMut(Vec<MeshPage>),
{
    try_scene_stream(
        scene,
        snapshot,
        limits,
        threads,
        options,
        progress,
        |pages| {
            sink(pages);
            Ok(())
        },
    )
}

pub(crate) fn try_scene_stream(
    scene: &Scene,
    snapshot: Option<&MaterialSnapshot>,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
    progress: Option<PageProgress<'_>>,
    mut consume: impl FnMut(Vec<MeshPage>) -> Result<(), CliError>,
) -> Result<MeshStatistics, CliError> {
    let sink = |pages| match consume(pages) {
        Ok(()) => ControlFlow::Continue(()),
        Err(e) => ControlFlow::Break(e),
    };
    let flow = match snapshot {
        Some(snapshot) => {
            try_stream_mesh(scene, snapshot, limits, threads, options, progress, sink)
                .map_err(CliError::from)
        }
        None => {
            let catalog = ColorBlockCatalog::new().map_err(CliError::internal)?;
            let states = scene
                .regions
                .iter()
                .flat_map(|region| region.palette.iter().cloned());
            let snapshot = catalog.snapshot(states);
            try_stream_mesh(scene, &snapshot, limits, threads, options, progress, sink)
                .map_err(CliError::from)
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

impl StreamTarget<'_> {
    pub(crate) fn is_cpu(&self) -> bool {
        matches!(self, Self::Cpu(_))
    }

    pub(crate) fn render_pages(&mut self, pages: &[MeshPage]) -> Result<(), RenderError> {
        match self {
            Self::Cpu(renderer) => renderer.render_pages(pages),
            #[cfg(feature = "gpu")]
            Self::Gpu(renderer) => renderer.render_pages(pages),
        }
    }

    pub(crate) fn finish(self) -> Result<RenderOutput, RenderError> {
        match self {
            Self::Cpu(renderer) => (*renderer).finish(),
            #[cfg(feature = "gpu")]
            Self::Gpu(renderer) => (*renderer).finish(),
        }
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
