//! Stream owned pages to a fallible renderer without building a full mesh.
use crate::CliError;
use blockscope_material::{MaterialSnapshot, TextureSet};
use blockscope_mesh::{
    BlockCatalog, ColorBlockCatalog, MeshBuildOptions, MeshError, MeshLimits, MeshPage,
    MeshStatistics, NO_TEXTURE, PageProgress, SurfaceCatalog, region_palette_id, try_stream_mesh,
};
#[cfg(feature = "gpu")]
use blockscope_render::GpuRenderSession;
use blockscope_render::{
    RenderBackend, RenderError, RenderOptions, RenderOutput, StreamingRenderer,
};
use blockscope_scene::Scene;

/// Decide before drawing any chunk, using only effects on emitted block faces.
pub(crate) fn stream_requires_portal_cpu(
    scene: &Scene,
    snapshot: Option<&MaterialSnapshot>,
) -> Result<bool, MeshError> {
    if cfg!(feature = "gpu") {
        return Ok(false);
    }
    let Some(snapshot) = snapshot.filter(|snapshot| snapshot.textures().has_effects()) else {
        return Ok(false);
    };
    let textures = snapshot.textures();
    let is_projected = |id| id != NO_TEXTURE && textures.portal_effect(id).is_some();
    let mut surfaces = None;

    for (region_index, region) in scene.regions.iter().enumerate().rev() {
        let mut projected = Vec::new();
        projected
            .try_reserve_exact(region.palette.len())
            .map_err(|_| MeshError::limit("projected palette allocation failed"))?;
        projected.extend(region.palette.iter().map(|state| {
            snapshot
                .resolve(state)
                .model
                .quads
                .iter()
                .any(|quad| is_projected(quad.texture))
        }));
        if !projected.contains(&true) {
            continue;
        }
        let [width, _, depth] = region.size.map(u64::from);
        for (index, id) in (0..).zip(region.states.iter()) {
            if projected.get(id as usize) != Some(&true) {
                continue;
            }
            let local = [index % width, index / width / depth, index / width % depth];
            let position = std::array::from_fn(|axis| region.origin[axis] + local[axis] as i64);
            // Any valid later cell wins, including air.
            if scene.regions[region_index + 1..]
                .iter()
                .any(|later| region_palette_id(later, position).is_some())
            {
                continue;
            }

            let (catalog, scratch) = match &mut surfaces {
                Some(surfaces) => surfaces,
                None => {
                    let (catalog, _) = SurfaceCatalog::try_new(scene, snapshot, |_| Ok(()))?;
                    let scratch = catalog.scratch()?;
                    surfaces.insert((catalog, scratch))
                }
            };
            // Query one cell with the mesher's face culling (including gateway
            // coverage). Only textures matter, so use cell-relative offsets.
            let mut faces = scratch.faces(catalog, [0; 3], |offset| {
                let world = std::array::from_fn(|axis| position[axis] + i64::from(offset[axis]));
                scene.regions.iter().enumerate().rev().find_map(|(i, r)| {
                    region_palette_id(r, world).map(|palette| [i as u32, palette])
                })
            });
            if faces.any(|(quad, _, _)| is_projected(quad.texture)) {
                return Ok(true);
            }
        }
    }
    Ok(false)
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
    use std::ops::ControlFlow;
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
