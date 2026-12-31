use crate::camera::Camera;
use crate::{RenderBackend, RenderError, RenderOptions};
use blockscope_material::TextureSet;
use blockscope_mesh::{Mesh, MeshPage, NO_TEXTURE};
use blockscope_scene::Scene;
use serde::{Deserialize, Serialize};

mod bin;
mod downsample;
mod geometry;
mod gpu;
mod pixel_counters;
mod policy;
pub(crate) mod project;
mod spill;
mod stream;
mod tile;
#[cfg(test)]
pub(crate) mod trace;

/// Crate-internal wrapper for production `compact::qualify`, used by the
/// diagnostic's record-class audit.
#[cfg(all(feature = "gpu", feature = "diagnostics"))]
pub(crate) use gpu::compact_qualifies;
/// Production's face-group visibility rule, for the diagnostic's parity check.
#[cfg(all(feature = "gpu", feature = "diagnostics"))]
pub(crate) use gpu::production_face_visible;
/// Production's page cull, for the diagnostic's parity check.
#[cfg(all(feature = "gpu", feature = "diagnostics"))]
pub(crate) use gpu::production_page_cull;
/// The production page-graph census, for the diagnostic's `wallPages` check.
#[cfg(all(feature = "gpu", feature = "diagnostics"))]
pub(crate) use gpu::production_wall_summary;
#[cfg(feature = "gpu")]
pub use gpu::{
    GpuAdapterInfo, GpuFrameSession, GpuPresenter, GpuRenderSession, LayoutDecision,
    NavigationDetail, NavigationScene, NavigationSession, PageResidencySession,
    PresentationTimings, ResidencyLayerUpload, ResidencyUploadDiagnostics, StreamSegmentLayer,
    StreamSegments, host_cache_budget,
};
pub use policy::{
    BackendDecision, BackendPolicyInput, GpuAdapterKind, decide_backend, select_backend,
};

use bin::{bin_quads, bin_triangles, effective_tile_size, tile_jobs, worker_count};
pub(crate) use downsample::downsample;
pub(crate) use geometry::{on_open_edge, open_edges, quad_bounds, quad_misses_sample_grid};
use gpu::{GpuFailure, try_render as try_gpu_render};
use pixel_counters::PixelCounters;
use project::{QuadRender, QuadTable, Triangle, project_mesh_pages};
use stream::chunk_ranges;
pub use stream::{BandRenderer, BandResult, BatchedRenderer, StreamingRenderer};
use tile::{TileProgressSink, render_tile, render_tiles_parallel};
pub(crate) use tile::{blend, blend_additive};

/// Receives `(completed_tiles, total_tiles)` from the rasterizer.
pub type TileProgress<'a> = &'a (dyn Fn(u64, u64) + Sync);

/// 60 percent of adapter VRAM, or `None` when no hardware adapter is present.
/// The CLI uses it to batch multi-view GPU targets inside the same budget the
/// render session enforces.
#[cfg(feature = "gpu")]
pub fn gpu_working_set_bytes() -> Option<u64> {
    gpu::working_set_bytes()
}

/// Adapter name, detected VRAM, working-set budget, and probe source.
#[cfg(feature = "gpu")]
pub fn gpu_adapter_info() -> Option<GpuAdapterInfo> {
    gpu::adapter_info()
}

/// GPU stage timings in microseconds. All fields are zero on the CPU backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GpuStageTimings {
    pub setup_us: u64,
    pub atlas_us: u64,
    pub atlas_cache_hit: bool,
    pub wboit_used: bool,
    pub project_us: u64,
    pub encode_us: u64,
    pub upload_us: u64,
    pub draw_us: u64,
    pub translucent_us: u64,
    pub readback_us: u64,
    pub resolve_us: u64,
    pub total_us: u64,
    /// Opaque/cutout pass GPU time from timestamp queries. Zero when the
    /// adapter does not support them or the session is offline.
    #[serde(default)]
    pub gpu_opaque_us: u64,
    /// Translucent pass GPU time from timestamp queries.
    #[serde(default)]
    pub gpu_translucent_us: u64,
    /// Whole-frame GPU time from timestamp queries, from the first opaque
    /// pass start to the last translucent pass end.
    #[serde(default)]
    pub gpu_frame_us: u64,
    /// `"timestamp"` when the `gpu_*_us` fields come from timestamp queries,
    /// `"wall_clock"` when they are unavailable and the `*_us` fields are
    /// CPU wall-clock stage timings.
    #[serde(default = "default_gpu_time_source")]
    pub gpu_time_source: String,
}

fn default_gpu_time_source() -> String {
    "wall_clock".to_string()
}

impl Default for GpuStageTimings {
    fn default() -> Self {
        Self {
            setup_us: 0,
            atlas_us: 0,
            atlas_cache_hit: false,
            wboit_used: false,
            project_us: 0,
            encode_us: 0,
            upload_us: 0,
            draw_us: 0,
            translucent_us: 0,
            readback_us: 0,
            resolve_us: 0,
            total_us: 0,
            gpu_opaque_us: 0,
            gpu_translucent_us: 0,
            gpu_frame_us: 0,
            gpu_time_source: default_gpu_time_source(),
        }
    }
}

/// Render counters and effective output settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderStatistics {
    pub width: u32,
    pub height: u32,
    pub supersample: u32,
    pub internal_width: u32,
    pub internal_height: u32,
    pub tiles: u64,
    pub triangles: u64,
    pub culled_backfaces: u64,
    pub opaque_triangles: u64,
    pub cutout_triangles: u64,
    pub translucent_triangles: u64,
    pub textured_triangles: u64,
    pub pixels_tested: u64,
    pub pixels_written: u64,
    /// Visible opaque/cutout quads after interactive region/face culling.
    /// Zero for the offline renderers.
    #[serde(default)]
    pub visible_quads: u64,
    /// Regions submitted after frustum culling. Zero for the offline renderers.
    #[serde(default)]
    pub drawn_regions: u64,
    /// Regions in the interactive session before culling. Zero for offline.
    #[serde(default)]
    pub total_regions: u64,
    /// Pages currently resident in the page-cache session.
    #[serde(default)]
    pub resident_pages: u64,
    /// Pages built and uploaded since the session started.
    #[serde(default)]
    pub loaded_pages: u64,
    /// Pages evicted since the session started.
    #[serde(default)]
    pub evicted_pages: u64,
    /// Desired pages unavailable to draw in this frame. RAM streaming can
    /// satisfy a page without a persistent GPU allocation.
    #[serde(default)]
    pub missing_pages: u64,
    /// Pages uploaded from the host cache instead of meshed, since the
    /// session started. Zero for sessions without a host cache.
    #[serde(default)]
    pub host_cache_hits: u64,
    /// Page loads that found nothing in the host cache and meshed.
    #[serde(default)]
    pub host_cache_misses: u64,
    /// Record bytes the host cache holds right now.
    #[serde(default)]
    pub host_cache_bytes: u64,
    /// Encoded world pages available for drawing directly from RAM.
    #[serde(default)]
    pub ram_geometry_pages: u64,
    /// Charged host geometry storage, including the page index.
    #[serde(default)]
    pub ram_geometry_bytes: u64,
    /// Vertex bytes uploaded for visible geometry outside the GPU cache this frame.
    #[serde(default)]
    pub streamed_geometry_bytes: u64,
    /// Vertex bytes uploaded to persistent GPU cache allocations this frame.
    #[serde(default)]
    pub cache_upload_bytes: u64,
    /// Residency session CPU time for the last frame's page selection:
    /// the frustum test and occlusion search over every drawable page,
    /// and the distance sort of the wanted pages. Zero elsewhere.
    #[serde(default)]
    pub residency_select_us: u64,
    /// Residency session CPU time for the last frame's page meshing and
    /// encoding, summed over the pages loaded that frame.
    #[serde(default)]
    pub residency_mesh_us: u64,
    /// Residency session CPU time for the last frame's uploads and
    /// bookkeeping: arena allocation, `write_buffer`, uniform updates.
    #[serde(default)]
    pub residency_upload_us: u64,
    /// Frames since the residency session opened on which the page
    /// selection was recomputed: 1 after any number of still frames,
    /// one per frame while the camera moves. Zero elsewhere.
    #[serde(default)]
    pub selection_recomputes: u64,
    /// Occupied 16^3 pages in the interactive session's page graph. Zero
    /// for offline renderers and sessions without a page graph.
    #[serde(default)]
    pub pages_total: u64,
    /// Page-graph pages whose projected box overlaps the viewport.
    #[serde(default)]
    pub pages_frustum: u64,
    /// Frustum pages the occlusion search did not reach. Zero when the
    /// camera is auto-fitted, where occlusion is skipped.
    #[serde(default)]
    pub pages_occluded: u64,
    /// Frustum pages the occlusion search reached.
    #[serde(default)]
    pub pages_drawn: u64,
    /// Resident layout admission chose for an interactive session on a
    /// structured mesh: `"arena"` or `"state"`. Empty for offline renderers
    /// and unstructured meshes.
    #[serde(default)]
    pub resident_layout: String,
    /// Bytes the compact arena would upload. Zero when unknown.
    #[serde(default)]
    pub arena_candidate_bytes: u64,
    /// Bytes the state layout would upload. Zero when unknown.
    #[serde(default)]
    pub state_candidate_bytes: u64,
    /// Backend that produced the image. `Auto` resolves to `Cpu` or `Gpu`.
    #[serde(default)]
    pub backend_used: RenderBackend,
    /// GPU stage breakdown; all zero when the CPU backend produced the image.
    #[serde(default)]
    pub gpu: GpuStageTimings,
}

/// RGBA output plus render diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderOutput {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub statistics: RenderStatistics,
}

/// Render a color-only mesh with the selected camera and lighting profile.
pub fn render_mesh(
    scene: &Scene,
    mesh: &Mesh,
    options: &RenderOptions,
) -> Result<RenderOutput, RenderError> {
    render_mesh_internal(scene, mesh, options, None, None)
}

/// Render a color-only mesh and report rasterizer tile completion.
///
/// The callback is not invoked when [`will_stream`] is true.
pub fn render_mesh_with_progress(
    scene: &Scene,
    mesh: &Mesh,
    options: &RenderOptions,
    progress: TileProgress<'_>,
) -> Result<RenderOutput, RenderError> {
    render_mesh_internal(scene, mesh, options, None, Some(progress))
}

/// Render a mesh and sample its texture ids from `textures`.
pub fn render_mesh_with_textures(
    scene: &Scene,
    mesh: &Mesh,
    options: &RenderOptions,
    textures: &TextureSet,
) -> Result<RenderOutput, RenderError> {
    render_mesh_internal(scene, mesh, options, Some(textures), None)
}

/// Render a textured mesh and report rasterizer tile completion.
///
/// The callback is not invoked when [`will_stream`] is true.
pub fn render_mesh_with_textures_and_progress(
    scene: &Scene,
    mesh: &Mesh,
    options: &RenderOptions,
    textures: &TextureSet,
    progress: TileProgress<'_>,
) -> Result<RenderOutput, RenderError> {
    render_mesh_internal(scene, mesh, options, Some(textures), Some(progress))
}

/// Whether rendering this mesh will use the page-streaming rasterizer.
///
/// Streaming revisits tiles across page chunks, so callers should show
/// indeterminate progress instead of a tile percentage in that case.
pub fn will_stream(mesh: &Mesh, options: &RenderOptions) -> bool {
    options.force_streaming || table_bytes(mesh, options) > tile_buffer_bytes(options)
}

/// Whether any submitted quad references a projected portal effect. Texture
/// sets can retain effects from previous scenes that are absent from these pages.
pub fn uses_portal_effect(pages: &[MeshPage], textures: Option<&TextureSet>) -> bool {
    textures.is_some_and(|textures| {
        textures.has_effects()
            && pages.iter().any(|page| {
                page.quads.iter().any(|quad| {
                    quad.texture != NO_TEXTURE && textures.portal_effect(quad.texture).is_some()
                })
            })
    })
}

/// Whether a submitted quad needs fragment state currently implemented on the CPU.
pub fn uses_entity_texture_passes(pages: &[MeshPage], textures: Option<&TextureSet>) -> bool {
    textures.is_some_and(|textures| {
        textures.has_entity_texture_passes()
            && pages.iter().any(|page| {
                page.quads
                    .iter()
                    .any(|quad| textures.entity_texture_pass(quad.texture).is_some())
            })
    })
}

fn render_mesh_internal(
    scene: &Scene,
    mesh: &Mesh,
    options: &RenderOptions,
    textures: Option<&TextureSet>,
    progress: Option<TileProgress<'_>>,
) -> Result<RenderOutput, RenderError> {
    options.validate()?;
    let camera = Camera::new(&scene.bounds, options)?;

    // `auto` runs the measured policy; explicit `gpu` stays an override. A
    // streaming GPU request is handled by the CLI session because the library
    // entry point always receives a complete mesh.
    let backend = options.backend;
    if backend != RenderBackend::Cpu
        && !mesh.has_billboards()
        && !uses_entity_texture_passes(&mesh.pages, textures)
        && (cfg!(feature = "gpu") || !uses_portal_effect(&mesh.pages, textures))
    {
        if options.force_streaming {
            if backend == RenderBackend::Gpu {
                return Err(RenderError::invalid(
                    "the GPU backend does not support mesh streaming",
                ));
            }
        } else {
            let decision = select_backend(
                scene,
                options,
                mesh.statistics.quads,
                false,
                textures.map(TextureSet::bytes).unwrap_or(0),
                1,
            );
            if decision.backend == RenderBackend::Gpu {
                match try_gpu_render(scene, mesh, &camera, options, textures) {
                    Ok(output) => return Ok(output),
                    Err(GpuFailure::Unavailable(_)) if backend == RenderBackend::Auto => {}
                    Err(failure) => return Err(failure.into_error()),
                }
            }
        }
    }

    let streaming = will_stream(mesh, options);
    if streaming {
        let mut renderer = StreamingRenderer::with_camera(camera, options, textures);
        for range in chunk_ranges(&mesh.pages) {
            renderer.render_pages(&mesh.pages[range])?;
        }
        return renderer.finish();
    }

    let mut statistics = RenderStatistics {
        width: options.width,
        height: options.height,
        supersample: options.supersample,
        internal_width: options.internal_width(),
        internal_height: options.internal_height(),
        backend_used: RenderBackend::Cpu,
        ..Default::default()
    };
    let threads = worker_count(options.threads, mesh.pages.len());
    let (quads, translucent) =
        project_mesh_pages(mesh, &camera, options, textures, &mut statistics, threads);
    let mipmaps = MipmapCheck::new(textures);
    let rgba = rasterize(
        &camera,
        &quads,
        &translucent,
        options,
        &mut statistics,
        textures,
        progress,
    );
    mipmaps.check()?;
    Ok(RenderOutput {
        width: options.width,
        height: options.height,
        rgba,
        statistics,
    })
}

struct MipmapCheck<'a>(Option<&'a TextureSet>, u64);

impl<'a> MipmapCheck<'a> {
    fn new(textures: Option<&'a TextureSet>) -> Self {
        Self(textures, textures.map_or(0, TextureSet::mipmap_failures))
    }

    fn check(&self) -> Result<(), RenderError> {
        if self.0.is_some_and(|set| set.mipmap_failures() != self.1) {
            return Err(RenderError::too_large("mipmaps exceed texture budget"));
        }
        Ok(())
    }
}

fn rasterize(
    camera: &Camera,
    quads: &QuadTable,
    translucent: &[Triangle],
    options: &RenderOptions,
    statistics: &mut RenderStatistics,
    textures: Option<&TextureSet>,
    progress: Option<TileProgress<'_>>,
) -> Vec<u8> {
    let width = options.internal_width();
    let height = options.internal_height();
    let tile_size = effective_tile_size(width, height, options.tile_size);
    let tiles_x = width.div_ceil(tile_size);
    let tiles_y = height.div_ceil(tile_size);
    statistics.tiles = u64::from(tiles_x) * u64::from(tiles_y);

    let jobs = tile_jobs(width, height, tile_size);
    let quad_bins = bin_quads(quads, width, height, tile_size);
    let triangle_bins = bin_triangles(translucent, width, height, tile_size, camera);
    let threads = worker_count(options.threads, jobs.len());
    let total_tiles = jobs.len() as u64;
    let sink = progress.map(|callback| {
        callback(0, total_tiles);
        TileProgressSink::new(callback, total_tiles)
    });
    let tiles = if threads > 1 {
        render_tiles_parallel(
            camera,
            quads,
            translucent,
            options,
            &jobs,
            &quad_bins,
            &triangle_bins,
            threads,
            textures,
            sink.as_ref(),
        )
    } else {
        jobs.iter()
            .map(|job| {
                let tile = render_tile(
                    camera,
                    quads,
                    translucent,
                    options,
                    job,
                    &quad_bins,
                    &triangle_bins,
                    textures,
                );
                if let Some(sink) = &sink {
                    sink.advance();
                }
                tile
            })
            .collect()
    };

    let mut output = vec![0u8; (u64::from(width) * u64::from(height) * 4) as usize];
    let mut pixel_counters = PixelCounters::default();
    for tile in &tiles {
        pixel_counters.add(&tile.samples);
        statistics.pixels_tested += tile.pixels_tested;
        statistics.pixels_written += tile.pixels_written;

        let row_bytes = usize::try_from(tile.width).expect("tile width fits usize") * 4;
        for row in 0..tile.height {
            let source_start = row as usize * row_bytes;
            let target_start =
                ((u64::from(tile.y0 + row) * u64::from(width) + u64::from(tile.x0)) as usize) * 4;
            output[target_start..target_start + row_bytes]
                .copy_from_slice(&tile.rgba[source_start..source_start + row_bytes]);
        }
    }
    pixel_counters.print();

    if options.supersample > 1 {
        downsample(
            &output,
            width,
            height,
            options.width,
            options.height,
            options.supersample,
            threads,
        )
    } else {
        output
    }
}

fn table_bytes(mesh: &Mesh, options: &RenderOptions) -> u64 {
    let size = match options.precision {
        crate::RenderPrecision::Exact => std::mem::size_of::<QuadRender<[f64; 3]>>(),
        crate::RenderPrecision::Fast => std::mem::size_of::<QuadRender<[f32; 3]>>(),
    };
    mesh.statistics.quads.saturating_mul(size as u64)
}

fn tile_buffer_bytes(options: &RenderOptions) -> u64 {
    u64::from(options.internal_width()) * u64::from(options.internal_height()) * 24
}

#[cfg(test)]
mod tests {
    use super::effective_tile_size;

    #[test]
    fn tile_size_keeps_small_outputs_parallel() {
        assert_eq!(effective_tile_size(256, 256, 64), 8);
        assert_eq!(effective_tile_size(512, 512, 64), 16);
        assert_eq!(effective_tile_size(1024, 1024, 64), 32);
        assert_eq!(effective_tile_size(2048, 2048, 64), 64);
        assert_eq!(effective_tile_size(96, 96, 64), 8);
        assert_eq!(effective_tile_size(64, 64, 1), 1);
    }
}
