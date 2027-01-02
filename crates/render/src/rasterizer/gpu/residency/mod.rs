use super::super::RenderStatistics;
use super::super::bin::worker_count;
use super::compact::COMPACT_FACE_GROUPS;
use super::cull::{self, PageCull, PageGraph};
use super::residency_alloc::{ByteArena, MAX_CLASS_BYTES, MIN_CLASS_BYTES, class_histogram};
use super::residency_cache::{HostCache, default_host_cache_budget};
use super::residency_encode::{COMPACT_QUAD_BYTES, PageRecords, SLOT_QUADS, encode_page};
use super::residency_fallback::FallbackArena;
use super::residency_segments::Segments;
use super::residency_select::{SelectionCache, SelectionInputs};
use super::residency_setup::{GpuPageMesher, build_face_shade_bind_group, page_geometry_cap};
use super::residency_storage::{
    COMPACT_STRIDE, CachedPage, LayerAllocation, LayerArenas, allocate_layer, charged_bytes,
    free_layer, require_wboit,
};
use super::{GpuFailure, atlas, backend, frame, resolve, targets};
use crate::{Camera, RenderError, RenderOptions, RenderOutput};
use blockscope_material::TextureSet;
use blockscope_mesh::PageMesher;
use blockscope_scene::{Bounds, Scene};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;

mod bundle;
mod cells;
pub(super) mod clusters;
mod depth;
mod distance;
pub(super) use depth::{DepthTiles, Footprint};
mod drag;
pub(super) use drag::NavigationPipeline;

pub(super) struct FocusedGrid<'a> {
    scene: &'a Scene,
    lighting: crate::LightingProfile,
    grid: drag::UploadedGrid,
}

mod drawing;
mod grid;
mod indirect;
pub(super) use indirect::ResidentPipelines;
mod load;
mod overview;
mod promote;
mod ram;
mod refine;
mod reuse;
mod rows;
mod stream;
mod tiles;
mod uniform_tiles;
mod upload_diag;
mod visibility;
mod worker;
use upload_diag::UploadDiagnostics;
pub use upload_diag::{ResidencyLayerUpload, ResidencyUploadDiagnostics};

/// The fallback arena opens at this and grows by it. Smaller than the
/// compact arena's 64 MB because a scene with no fallback never touches
/// it; `000001`'s fallback is 2.4 MB per page so 16 MB holds six pages
/// before the first growth.
const FALLBACK_ARENA_INCREMENT: u64 = 16 * 1024 * 1024;
/// Region uniform slots the uniform buffer grows by; 16 B each padded to
/// the device alignment, so a thousand pages cost well under a megabyte.
const UNIFORM_INCREMENT: usize = 1024;

/// A bounded GPU page cache with on-demand meshing by default. RAM-backed
/// mode keeps encoded geometry across cameras and streams visible cache misses.
///
/// Resident pages share compact and fallback arenas for each render layer.
/// Translucent arenas are created on demand. A page is charged both layers'
/// allocations under one budget. Complete selections can reuse ordered
/// batches of draws across camera changes. Streaming frames may retain
/// immutable face ranges in spare budget, without changing page or face order.
pub struct PageResidencySession<'a> {
    pub(super) context: Arc<backend::GpuContext>,
    atlas: atlas::CachedAtlas,
    mesher: GpuPageMesher<'a>,
    bounds: Bounds,
    pub(super) base_options: RenderOptions,
    width: u32,
    height: u32,
    row_stride: u32,
    readback_buffer: wgpu::Buffer,
    depth_reducer: std::sync::OnceLock<Option<tiles::Reducer>>,
    visibility: Option<visibility::Visibility>,
    drag: Option<drag::Preview>,
    overview: Option<drag::Preview>,
    frame_origin: [i32; 3],
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    /// Kept alive so the bind group's backing resource outlives the session.
    _face_shade_buffer: wgpu::Buffer,
    face_shade_bind_group: wgpu::BindGroup,
    targets: targets::RenderTargets,
    /// Compact records (`CompactQuad`, 32 B) in size-class allocations.
    compact_arena: ByteArena,
    /// Fallback records (`GpuQuad`, 92 B) in size-class allocations. Each
    /// page's records are written once at load; nothing is rebuilt when
    /// the resident set changes.
    fallback_arena: FallbackArena,
    // Created only when a loaded page contains translucent geometry.
    translucent_arenas: Option<LayerArenas>,
    /// Region uniform slots not held by a resident page. Grown by
    /// `UNIFORM_INCREMENT` when empty; a slot is independent of any arena
    /// offset.
    free_uniforms: Vec<usize>,
    /// Page origin per uniform slot relative to `frame_origin`, re-uploaded
    /// whenever a page takes or leaves a slot. Slot `s` reads offset
    /// `s * stride`.
    region_origins: Vec<[f32; 4]>,
    region_uniforms: frame::RegionUniforms,
    pages: BTreeMap<[i32; 3], CachedPage>,
    /// Drawable pages as a set, the universe `page_cull` reports over.
    drawable: BTreeSet<[i32; 3]>,
    /// Occlusion graph over the scene, so a page hidden behind opaque
    /// geometry is never requested. Same graph the frame session uses.
    page_graph: std::sync::OnceLock<PageGraph>,
    scene: &'a Scene,
    /// The most recent frame's page cull, for the statistics. A second
    /// handle to data the selection cache holds; `draw_frame` reads the
    /// page counters from it while the cache is not borrowed.
    page_cull: Option<Arc<PageCull>>,
    /// The last selection and the camera it was computed for.
    selection: SelectionCache,
    blocked_at: Option<u64>,
    /// Evicted pages' records in host memory, so a revisit uploads
    /// instead of meshing. Bounded by a fraction of host RAM.
    host_cache: HostCache,
    /// Last frame's CPU time split: page selection, meshing, upload.
    select_us: u64,
    mesh_us: u64,
    upload_us: u64,
    max_pages: usize,
    /// Byte budget after the working-set clamp: `min(max_bytes, cap)`.
    /// Compared against the charged class sizes: a resident page is
    /// charged the power-of-two class its records round up to.
    max_bytes: u64,
    /// The caller's budget before the clamp, for diagnostics.
    requested_bytes: u64,
    pages_per_frame: usize,
    load_time: Option<std::time::Duration>,
    refinement: Option<refine::Refinement>,
    ram: Option<ram::RamGeometry>,
    stream: Option<stream::StreamBuffer>,
    retained: Option<reuse::Ranges>,
    reuse_unavailable: bool,
    stream_demand: u64,
    quad_indices: wgpu::Buffer,
    cache_upload_bytes: u64,
    upload_diagnostics: Option<UploadDiagnostics>,
    /// Charged class bytes in both arenas so far.
    bytes: u64,
    /// The two arenas' capacity at `new`: a fixed cost the growth ceiling
    /// allows on top of the budget.
    opening_capacity: u64,
    /// Fallback class bytes charged so far.
    fallback_bytes: u64,
    loaded_pages: u64,
    evicted_pages: u64,
    vertex_buffer_binds: u64,
    timer: Option<backend::FrameTimer>,
    draw_bundles_enabled: bool,
    draw_plan: Option<drawing::DrawPlan>,
    opaque_bundle: bundle::CompactBundle,
    direct_geometry_upload: bool,
}

impl<'a> PageResidencySession<'a> {
    fn geometry_budget(
        context: &backend::GpuContext,
        requested: u64,
        width: u32,
        height: u32,
        wboit: bool,
        atlas_bytes: u64,
    ) -> Result<u64, RenderError> {
        let fixed_bytes =
            super::budget::estimate_session_bytes(width, height, 1, wboit, 0, 0, atlas_bytes);
        let cap = requested.min(page_geometry_cap(context.working_set_bytes, fixed_bytes));
        if cap < MIN_CLASS_BYTES {
            return Err(RenderError::unavailable(format!(
                "page geometry cap is {cap} bytes after {fixed_bytes} fixed bytes, one class needs {MIN_CLASS_BYTES}"
            )));
        }
        Ok(cap)
    }

    fn frame_readback(
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> Result<(u32, wgpu::Buffer), RenderError> {
        let limits = device.limits();
        if width > limits.max_texture_dimension_2d || height > limits.max_texture_dimension_2d {
            return Err(RenderError::unavailable(format!(
                "output {width}x{height} exceeds the GPU texture limit {}",
                limits.max_texture_dimension_2d
            )));
        }
        let row_stride = backend::align_to(
            width as usize * 4,
            wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize,
        );
        let readback_bytes = row_stride as u64 * u64::from(height);
        if readback_bytes > limits.max_buffer_size {
            return Err(RenderError::unavailable(format!(
                "readback needs {readback_bytes} bytes, GPU buffer limit is {}",
                limits.max_buffer_size
            )));
        }
        Ok((
            row_stride as u32,
            backend::create_readback_buffer(device, readback_bytes),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        mesher: PageMesher<'a>,
        scene: &'a Scene,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
        max_pages: usize,
        max_bytes: u64,
        pages_per_frame: usize,
    ) -> Result<Self, RenderError> {
        Self::allocate(
            Some(mesher),
            scene,
            options,
            textures,
            max_pages,
            max_bytes,
            pages_per_frame,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn allocate(
        mesher: Option<PageMesher<'a>>,
        scene: &'a Scene,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
        max_pages: usize,
        max_bytes: u64,
        pages_per_frame: usize,
        draw_pages: bool,
    ) -> Result<Self, RenderError> {
        options.validate()?;
        if max_pages == 0 || max_bytes == 0 || pages_per_frame == 0 {
            return Err(RenderError::invalid("page cache limits must be positive"));
        }

        let camera = Camera::new(&scene.bounds, options)?;
        let context = backend::shared_context().map_err(GpuFailure::into_error)?;
        let device = &context.device;
        let queue = &context.queue;
        let _ = backend::take_error(&context.errors);

        let width = options.internal_width();
        let height = options.internal_height();
        let limits = device.limits();
        let (row_stride, readback_buffer) = Self::frame_readback(device, width, height)?;

        let (gpu_camera, frame_origin) = super::camera_uniform(scene, &camera)?;
        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope page camera"),
            contents: bytemuck::bytes_of(&gpu_camera),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blockscope page camera bind group"),
            layout: &context.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });
        let (face_shade_buffer, face_shade_bind_group) =
            build_face_shade_bind_group(device, &context, options.lighting);

        let atlas_budget = super::budget::atlas_cache_budget(context.working_set_bytes);
        let atlas = atlas::get_or_build(
            device,
            queue,
            &context.bind_group_layout,
            textures,
            limits.max_texture_dimension_2d,
            atlas_budget,
        )?;
        let targets = targets::create_with_storage(
            &context,
            width,
            height,
            options.background,
            context.navigation_compute,
            draw_pages && context.wboit_supported,
        )
        .map_err(GpuFailure::into_error)?;

        // What the card can hold for page geometry: the working set minus
        // this session's fixed allocations (targets, readback, atlas) minus
        // driver headroom. `estimate_session_bytes` counts the readback
        // buffer and the targets for one view; the residency session has no
        // staging ring. The caller's budget is clamped to the cap, so a
        // budget above the card loads until the card is full instead of
        // failing before the first frame. One smallest class is the least
        // the session can do.
        let effective_budget = Self::geometry_budget(
            &context,
            max_bytes,
            width,
            height,
            targets.wboit.is_some(),
            atlas.bytes,
        )?;

        // Each arena opens at one 64 MB increment and grows by copy as
        // pages arrive, up to the effective budget. Reserving the whole
        // budget up front is what made a 1536 MB budget fail on a 4 GB
        // card while a 1024 MB one used a third of its arena.
        let compact_arena = ByteArena::new(
            device,
            COMPACT_STRIDE,
            "blockscope compact arena",
            limits.max_buffer_size,
        )?;
        let fallback_arena = FallbackArena::new(
            device,
            "blockscope fallback arena",
            FALLBACK_ARENA_INCREMENT,
            limits.max_buffer_size,
        )?;

        // Mesh page origins are block coordinates; the graph is keyed by
        // page index, so the drawable universe is converted once here.
        let drawable: BTreeSet<[i32; 3]> = mesher
            .iter()
            .flat_map(PageMesher::page_origins)
            .map(|origin| cull::page_of(origin.map(i64::from)))
            .collect();

        // Region uniform slots are independent of arena offsets: a page
        // takes one when it loads, whatever class its records took.
        let free_uniforms: Vec<usize> = (0..UNIFORM_INCREMENT).rev().collect();
        let region_origins: Vec<[f32; 4]> = vec![[0.0; 4]; UNIFORM_INCREMENT];
        let region_uniforms = frame::build_region_uniforms(
            device,
            &context,
            &region_origins,
            "blockscope page origins",
        );

        Ok(Self {
            mesher: GpuPageMesher(mesher),
            atlas,
            bounds: scene.bounds,
            base_options: options.clone(),
            width,
            height,
            row_stride,
            readback_buffer,
            depth_reducer: std::sync::OnceLock::new(),
            visibility: None,
            drag: None,
            overview: None,
            frame_origin,
            camera_buffer,
            camera_bind_group,
            _face_shade_buffer: face_shade_buffer,
            face_shade_bind_group,
            targets,
            opening_capacity: compact_arena.capacity() + fallback_arena.capacity(),
            compact_arena,
            fallback_arena,
            translucent_arenas: None,
            free_uniforms,
            region_origins,
            region_uniforms,
            pages: BTreeMap::new(),
            drawable,
            page_graph: std::sync::OnceLock::new(),
            scene,
            page_cull: None,
            selection: SelectionCache::new(),
            blocked_at: None,
            host_cache: HostCache::new(default_host_cache_budget()),
            select_us: 0,
            mesh_us: 0,
            upload_us: 0,
            max_pages,
            max_bytes: effective_budget,
            requested_bytes: max_bytes,
            pages_per_frame,
            load_time: None,
            refinement: None,
            ram: None,
            stream: None,
            retained: None,
            reuse_unavailable: false,
            stream_demand: 0,
            // Both vertex decoders map index 5 to corner 3. Reuse 0 and 2
            // across the diagonal without changing winding or triangle order.
            quad_indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("page quad corners"),
                contents: bytemuck::cast_slice(&[0u16, 1, 2, 0, 2, 5]),
                usage: wgpu::BufferUsages::INDEX,
            }),
            cache_upload_bytes: 0,
            upload_diagnostics: None,
            bytes: 0,
            fallback_bytes: 0,
            loaded_pages: 0,
            evicted_pages: 0,
            vertex_buffer_binds: 0,
            timer: None,
            draw_bundles_enabled: true,
            draw_plan: None,
            opaque_bundle: bundle::CompactBundle::default(),
            direct_geometry_upload: true,
            context,
        })
    }

    pub const fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Enable diagnostic GPU queue intervals on supported adapters.
    ///
    /// Disabled by default. Timing waits for each frame's query resolve; use it
    /// for profiling, not asynchronous presentation. The opaque/translucent
    /// intervals include queue starvation and overflow synchronization between
    /// draws, rather than measuring only active shader execution. CPU `draw_us`
    /// measures resident opaque submission; `upload_us` measures opaque overflow
    /// work (including depth probes/waits), and `translucent_us` the full WBOIT
    /// submission. Unsupported adapters retain these CPU intervals. Returns
    /// whether GPU query timing is enabled on this adapter.
    pub fn set_gpu_timing_enabled(&mut self, enabled: bool) -> bool {
        self.timer = (enabled && self.context.timestamp_supported)
            .then(|| backend::FrameTimer::new(&self.context));
        self.timer.is_some()
    }

    /// Reuse resident draw commands when their resources and visible ranges
    /// match. Enabled by default; disable for direct-draw comparisons.
    pub fn set_draw_bundles_enabled(&mut self, enabled: bool) {
        self.draw_bundles_enabled = enabled;
        self.draw_plan = None;
        self.opaque_bundle.clear();
    }

    /// Assemble streamed geometry directly in staging memory and retain
    /// reusable face ranges in spare GPU space. Disable for buffered profiling.
    pub fn set_direct_geometry_upload_enabled(&mut self, enabled: bool) {
        self.direct_geometry_upload = enabled;
    }

    /// Yield to input between page builds after this much time in a load batch.
    /// One page may take longer, and always gets to finish.
    pub fn with_page_load_time(mut self, duration: std::time::Duration) -> Self {
        self.load_time = Some(duration);
        self
    }

    pub fn frame_texture(&self) -> &wgpu::Texture {
        &self.targets.color
    }

    pub fn frame_view(&self) -> &wgpu::TextureView {
        &self.targets.color_view
    }

    pub fn resident_pages(&self) -> usize {
        self.pages.len()
    }

    /// Resident pages whose qualifying quads are in the arena.
    pub fn arena_pages(&self) -> usize {
        self.pages
            .values()
            .filter(|page| page.compact.is_some() || page.translucent.compact.is_some())
            .count()
    }

    /// Full records in the fallback arena across all resident pages.
    pub fn fallback_records(&self) -> usize {
        self.pages.values().map(CachedPage::fallback_len).sum()
    }

    /// Number of vertex buffers holding resident page geometry: the compact
    /// arena plus the fallback arena when any page has a non-qualifying
    /// quad.
    pub fn arena_buffers(&self) -> usize {
        1 + usize::from(self.pages.values().any(|p| p.fallback.is_some()))
            + usize::from(self.pages.values().any(|p| p.translucent.compact.is_some()))
            + usize::from(
                self.pages
                    .values()
                    .any(|p| p.translucent.fallback.is_some()),
            )
    }

    /// Resident pages with at least one quad in the fallback arena.
    pub fn fallback_pages(&self) -> usize {
        self.pages
            .values()
            .filter(|page| page.fallback.is_some() || page.translucent.fallback.is_some())
            .count()
    }

    /// `set_vertex_buffer` calls recorded by the most recent frame.
    pub const fn vertex_buffer_binds_per_frame(&self) -> u64 {
        self.vertex_buffer_binds
    }

    /// Bytes pages are charged right now: compact and fallback class sizes.
    pub const fn resident_bytes(&self) -> u64 {
        self.bytes
    }

    /// Bytes the resident records actually occupy, before class rounding.
    /// The difference from `resident_bytes` is the arenas' internal
    /// fragmentation.
    pub fn record_bytes(&self) -> u64 {
        self.pages.values().map(CachedPage::record_bytes).sum()
    }

    /// Charged compact classes of the resident pages: class size to count.
    pub fn compact_classes(&self) -> BTreeMap<u64, usize> {
        class_histogram(
            self.pages
                .values()
                .flat_map(|page| [page.compact, page.translucent.compact])
                .flatten(),
        )
    }

    /// Largest free range in the fallback arena. Below the largest page's
    /// fallback it means the arena is fragmented and will grow even though
    /// `fallback_arena_bytes - fallback_bytes` could cover the page.
    pub fn fallback_largest_free(&self) -> u64 {
        self.fallback_arena.largest_free()
    }

    /// Logical bytes charged to pages in the fallback arena.
    pub fn fallback_allocated_bytes(&self) -> u64 {
        self.fallback_arena.allocated_bytes()
            + self
                .translucent_arenas
                .as_ref()
                .map_or(0, |a| a.fallback.allocated_bytes())
    }

    /// The byte budget in effect: the caller's `max_bytes` clamped to what
    /// the card can hold for page geometry. Equal to the request when the
    /// request is below the cap.
    pub const fn effective_budget_bytes(&self) -> u64 {
        self.max_bytes
    }

    /// The caller's `max_bytes` before the working-set clamp.
    pub const fn requested_budget_bytes(&self) -> u64 {
        self.requested_bytes
    }

    /// Bytes the compact arena buffer holds right now, in 64 MB increments.
    pub fn arena_bytes(&self) -> u64 {
        self.compact_arena.capacity()
            + self
                .translucent_arenas
                .as_ref()
                .map_or(0, |a| a.compact.capacity())
    }

    /// Logical capacity of the fallback arenas. When all pages fit the
    /// dictionary, the physical buffers can be smaller than this charge.
    pub fn fallback_arena_bytes(&self) -> u64 {
        self.fallback_arena.capacity()
            + self
                .translucent_arenas
                .as_ref()
                .map_or(0, |a| a.fallback.capacity())
    }

    /// Growths both arenas have done, for the bench.
    pub const fn arena_growths(&self) -> u64 {
        self.compact_arena.growths
            + self.fallback_arena.growths
            + match &self.translucent_arenas {
                Some(a) => a.compact.growths + a.fallback.growths,
                None => 0,
            }
    }

    /// Largest size class. Kept under the old name so tests and the bench
    /// that reason about "one slot" keep compiling; a page is no longer
    /// charged this, only a page whose records round up to it.
    pub const fn slot_bytes() -> u64 {
        MAX_CLASS_BYTES
    }

    /// Records the largest class holds. Same compatibility note as
    /// `slot_bytes`.
    pub const fn slot_quads() -> usize {
        MAX_CLASS_BYTES as usize / COMPACT_QUAD_BYTES
    }

    /// Smallest size class: the least any page is charged.
    pub const fn min_class_bytes() -> u64 {
        MIN_CLASS_BYTES
    }

    /// `(occupied pages, wall pages)`: how many pages the occlusion graph
    /// knows, and how many of those are opaque full cubes on all six faces.
    /// A low wall count means page-level occlusion cannot hide much in this
    /// scene, whatever the camera.
    pub fn occlusion_walls(&self) -> (usize, usize) {
        self.page_graph
            .get_or_init(|| PageGraph::from_drawable(self.scene, &self.drawable))
            .wall_summary()
    }

    /// Set the host cache budget in bytes; zero disables the cache.
    ///
    /// The default is ten percent of an assumed 8 GiB of RAM. A caller
    /// that knows the host's memory passes `host_cache_budget(total_ram)`
    /// here. Entries leave, least recently used first, if the new budget
    /// is below what the cache holds.
    pub fn with_host_cache_bytes(mut self, bytes: u64) -> Self {
        self.host_cache.set_max_bytes(bytes);
        self
    }

    /// The host cache budget in effect.
    pub fn host_cache_budget_bytes(&self) -> u64 {
        self.host_cache.max_bytes()
    }

    /// Compact quad count of every resident page that has an arena slot,
    /// unsorted. The distribution across pages is what slot size classes
    /// must be chosen from: a page is charged a whole slot whatever its
    /// count.
    pub fn resident_compact_quads(&self) -> Vec<usize> {
        self.pages
            .values()
            .filter_map(|page| page.compact_len())
            .collect()
    }

    /// Draw one frame without reading it back.
    pub fn render_frame_no_readback(
        &mut self,
        options: &RenderOptions,
    ) -> Result<RenderStatistics, RenderError> {
        if let Some(preview) = &self.drag {
            let loading = preview.loading && {
                let (ready, total) = self.prepared_ram_pages();
                ready < total
            };
            if preview.active || loading {
                let stats = self.draw_preview(options)?;
                if loading {
                    // Overlap ready-page encoding with GPU traversal. Keep
                    // showing the complete preview until the mesh is ready.
                    let ready = self.prepare_ram_geometry(std::time::Duration::from_micros(350))?;
                    self.drag.as_mut().unwrap().loading = !ready;
                }
                return Ok(stats);
            }
        }
        self.draw_frame(options)
    }

    /// Read back the most recent frame using the session's base options.
    pub fn readback_frame(&self) -> Result<RenderOutput, RenderError> {
        let (rgba, _, _) = self.readback_inner(&self.base_options)?;
        Ok(RenderOutput {
            width: self.base_options.width,
            height: self.base_options.height,
            rgba,
            statistics: RenderStatistics {
                width: self.base_options.width,
                height: self.base_options.height,
                supersample: self.base_options.supersample,
                internal_width: self.width,
                internal_height: self.height,
                resident_pages: self.pages.len() as u64,
                ..Default::default()
            },
        })
    }

    pub fn render_frame(&mut self, options: &RenderOptions) -> Result<RenderOutput, RenderError> {
        let statistics = self.draw_frame(options)?;
        let (rgba, readback_us, resolve_us) = self.readback_inner(options)?;
        let mut statistics = statistics;
        statistics.gpu.readback_us = readback_us;
        statistics.gpu.resolve_us = resolve_us;
        Ok(RenderOutput {
            width: options.width,
            height: options.height,
            rgba,
            statistics,
        })
    }

    pub fn wait_for_gpu(&self) -> Result<(), RenderError> {
        self.context
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| RenderError::gpu(format!("GPU wait failed: {error}")))?;
        if let Some(message) = backend::take_error(&self.context.errors) {
            return Err(RenderError::gpu(message));
        }
        Ok(())
    }

    /// The previous frame's sampled streaming segments, when
    /// `BLOCKSCOPE_RESIDENCY_SEGMENTS` enabled them. Reading blocks until the
    /// resolve has landed, so call it outside the frame being measured.
    pub fn read_stream_segments(&self) -> Option<super::StreamSegments> {
        self.stream.as_ref()?.segments()?.read(&self.context.device)
    }
}

fn elapsed_us(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX)
}
