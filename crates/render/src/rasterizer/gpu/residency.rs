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
    COMPACT_STRIDE, CachedPage, LayerAllocation, LayerArenas, charged_bytes, free_layer,
    require_wboit, upload_layer,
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

#[path = "residency_bundle.rs"]
mod bundle;
#[path = "residency_depth.rs"]
mod depth;
pub(super) use depth::{DepthTiles, Footprint};
#[path = "residency_frame.rs"]
mod drawing;
#[path = "residency_ram.rs"]
mod ram;
#[path = "residency_refine.rs"]
mod refine;
#[path = "residency_stream.rs"]
mod stream;
#[path = "residency_worker.rs"]
mod worker;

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
/// allocations under one budget. Every frame binds each drawn arena once
/// and issues one draw per (visible page, visible face group) with the
/// page origin supplied through a dynamic uniform offset, so the frame
/// never rebinds a vertex buffer.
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
    page_graph: PageGraph,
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
    cache_upload_bytes: u64,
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
    opaque_bundle: bundle::CompactBundle,
    direct_geometry_upload: bool,
}

impl<'a> PageResidencySession<'a> {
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
        let readback_buffer = backend::create_readback_buffer(device, readback_bytes);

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
        let targets = targets::create(&context, width, height, options.background)
            .map_err(GpuFailure::into_error)?;

        // What the card can hold for page geometry: the working set minus
        // this session's fixed allocations (targets, readback, atlas) minus
        // driver headroom. `estimate_session_bytes` counts the readback
        // buffer and the targets for one view; the residency session has no
        // staging ring. The caller's budget is clamped to the cap, so a
        // budget above the card loads until the card is full instead of
        // failing before the first frame. One smallest class is the least
        // the session can do.
        let fixed_bytes = super::budget::estimate_session_bytes(
            width,
            height,
            1,
            context.wboit_supported,
            0,
            0,
            atlas.bytes,
        );
        let effective_budget =
            max_bytes.min(page_geometry_cap(context.working_set_bytes, fixed_bytes));
        if effective_budget < MIN_CLASS_BYTES {
            return Err(RenderError::unavailable(format!(
                "page geometry cap is {effective_budget} bytes after {fixed_bytes} fixed bytes, one class needs {MIN_CLASS_BYTES}"
            )));
        }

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
            .page_origins()
            .map(|origin| cull::page_of(origin.map(i64::from)))
            .collect();
        let page_graph = PageGraph::from_drawable(scene, &drawable);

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
            context,
            mesher: GpuPageMesher {
                mesher,
                portal_effect_ids: Arc::clone(&atlas.portal_effect_ids),
            },
            atlas,
            bounds: scene.bounds,
            base_options: options.clone(),
            width,
            height,
            row_stride: row_stride as u32,
            readback_buffer,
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
            page_graph,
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
            cache_upload_bytes: 0,
            bytes: 0,
            fallback_bytes: 0,
            loaded_pages: 0,
            evicted_pages: 0,
            vertex_buffer_binds: 0,
            timer: None,
            draw_bundles_enabled: true,
            opaque_bundle: bundle::CompactBundle::default(),
            direct_geometry_upload: true,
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
        self.timer = (enabled && self.context.timestamp_supported).then(|| {
            backend::FrameTimer::new(&self.context.device, self.context.timestamp_period_ns)
        });
        self.timer.is_some()
    }

    /// Reuse compact opaque draw commands when their resources and visible
    /// ranges match. Enabled by default; disable for diagnostic comparisons.
    pub fn set_draw_bundles_enabled(&mut self, enabled: bool) {
        self.draw_bundles_enabled = enabled;
        self.opaque_bundle.clear();
    }

    /// Assemble streamed geometry directly in wgpu staging memory, avoiding
    /// an intermediate batch copy. Enabled by default; disable for profiling.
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

    /// Bytes pages hold in the fallback arena.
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

    /// Bytes the fallback arena buffer holds right now.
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
        self.page_graph.wall_summary()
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
            .map(|_| ())
            .map_err(|error| RenderError::gpu(format!("GPU wait failed: {error}")))
    }

    /// The previous frame's sampled streaming segments, when
    /// `BLOCKSCOPE_RESIDENCY_SEGMENTS` enabled them. Reading blocks until the
    /// resolve has landed, so call it outside the frame being measured.
    pub fn read_stream_segments(&self) -> Option<super::StreamSegments> {
        self.stream.as_ref()?.segments()?.read(&self.context.device)
    }

    fn prepare_pages(
        &mut self,
        camera: &Camera,
        options: &RenderOptions,
    ) -> Result<(usize, u64), RenderError> {
        let frame_started = Instant::now();
        self.cache_upload_bytes = 0;
        let auto_fit = options.camera_target.is_none() && options.camera_zoom.is_none();
        let previous = self.selection.recomputes();
        let selection = self.selection.select(
            camera,
            auto_fit,
            &SelectionInputs {
                page_graph: &self.page_graph,
                drawable: &self.drawable,
                bounds: &self.bounds,
                width: self.width,
                height: self.height,
            },
        );
        self.page_cull = Some(selection.cull.clone());
        let desired = &selection.desired;
        let desired_set = &selection.desired_set;
        let stamp = self.selection.recomputes();
        let mut stale = Vec::new();
        let mut resident_desired = 0;
        for (origin, page) in &mut self.pages {
            if previous != stamp && desired_set.contains(origin) {
                page.last_wanted = stamp;
            }
            resident_desired += u64::from(page.last_wanted == stamp);
            if page.last_wanted != stamp
                || self
                    .ram
                    .as_ref()
                    .is_some_and(|ram| ram.cold.contains(origin))
            {
                stale.push((page.last_wanted, *origin));
            }
        }
        stale.sort_unstable_by(|a, b| b.cmp(a));
        let mut origins_dirty = false;
        self.select_us = elapsed_us(frame_started);
        let missing = desired.len() as u64 - resident_desired;
        if missing == 0 || self.blocked_at == Some(stamp) {
            self.mesh_us = 0;
            self.upload_us = 0;
            return Ok((desired.len(), missing));
        }
        let mut mesh_us = 0u64;
        let mut upload_us = 0u64;

        let mut loaded_this_frame = 0u64;
        let batch_started = Instant::now();
        'load: for origin in desired.iter() {
            if self.pages.contains_key(origin)
                || self
                    .ram
                    .as_ref()
                    .is_some_and(|ram| ram.cold.contains(origin))
            {
                continue;
            }
            if loaded_this_frame >= self.pages_per_frame as u64
                || (loaded_this_frame > 0
                    && self
                        .load_time
                        .is_some_and(|limit| batch_started.elapsed() >= limit))
            {
                break;
            }
            if stale.is_empty()
                && (self.bytes >= self.max_bytes || self.pages.len() >= self.max_pages)
            {
                break;
            }
            let mesh_started = Instant::now();
            let records = if let Some(ram) = &self.ram {
                let Some(records) = ram.get(origin) else {
                    continue;
                };
                Arc::clone(&records.records)
            } else if let Some(records) = self.host_cache.take(*origin) {
                records
            } else {
                let page = self.mesher.build_page(*origin)?;
                let records = Arc::new(encode_page(&page, options, self.frame_origin, SLOT_QUADS));
                mesh_us += elapsed_us(mesh_started);
                records
            };
            let upload_started = Instant::now();

            let has_translucent = records.translucent.record_bytes() > 0;
            if has_translucent && !self.context.wboit_supported {
                let adapter = super::adapter_info()
                    .map_or_else(|| "unknown adapter".to_string(), |info| info.name);
                require_wboit(has_translucent, self.context.wboit_supported, &adapter)?;
            }
            let Some(charge) = charged_bytes(&records.opaque)
                .zip(charged_bytes(&records.translucent))
                .map(|(opaque, translucent)| opaque + translucent)
            else {
                break;
            };
            if charge > self.max_bytes {
                break;
            }
            while self.pages.len() >= self.max_pages || charge > self.max_bytes - self.bytes {
                let Some((_, victim)) = stale.pop() else {
                    break;
                };
                self.evict_page(victim);
            }
            if self.pages.len() >= self.max_pages || charge > self.max_bytes - self.bytes {
                break;
            }
            if has_translucent && self.translucent_arenas.is_none() {
                let arenas = LayerArenas::new(&self.context)?;
                self.opening_capacity += arenas.capacity();
                self.translucent_arenas = Some(arenas);
            }
            let (opaque, translucent) = loop {
                if let Some(layers) = self.try_upload(&records)? {
                    break layers;
                }
                // A free byte count alone does not guarantee a contiguous
                // fallback range or an available compact size class.
                let Some((_, victim)) = stale.pop() else {
                    break 'load;
                };
                self.evict_page(victim);
            };
            self.bytes += opaque.bytes() + translucent.bytes();
            self.fallback_bytes += opaque.fallback.map_or(0, |a| a.len);
            let LayerAllocation { compact, fallback } = opaque;

            // Every resident page takes a uniform slot for its origin,
            // whatever its records took. Grow the slot list when empty.
            if self.free_uniforms.is_empty() {
                self.grow_uniforms()?;
            }
            let uniform = self.free_uniforms.pop().expect("free_uniforms non-empty");
            let [x, y, z] = super::instance::page_offset(*origin, self.frame_origin);
            self.region_origins[uniform] = [x, y, z, 0.0];
            origins_dirty = true;

            let page = CachedPage {
                last_wanted: stamp,
                compact,
                uniform,
                fallback,
                translucent,
                records,
            };
            self.pages.insert(*origin, page);
            self.loaded_pages += 1;
            loaded_this_frame += 1;
            upload_us += elapsed_us(upload_started);
        }
        self.mesh_us = mesh_us;
        self.upload_us = upload_us;
        if loaded_this_frame == 0 {
            self.blocked_at = Some(stamp);
        }

        if origins_dirty {
            self.region_uniforms = frame::build_region_uniforms(
                &self.context.device,
                &self.context,
                &self.region_origins,
                "blockscope page origins",
            );
        }

        // RAM-backed cache admissions can evict a wanted but hidden page.
        let missing = if self.ram.is_some() {
            desired.len() as u64
                - self
                    .pages
                    .values()
                    .filter(|page| page.last_wanted == stamp)
                    .count() as u64
        } else {
            (desired.len() as u64)
                .saturating_sub(resident_desired)
                .saturating_sub(loaded_this_frame)
        };
        Ok((desired.len(), missing))
    }

    fn evict_page(&mut self, origin: [i32; 3]) {
        if let Some(page) = self.pages.remove(&origin) {
            self.bytes = self.bytes.saturating_sub(page.bytes());
            if let Some(allocation) = page.compact {
                self.compact_arena.free(allocation);
            }
            if let Some(allocation) = page.fallback {
                self.fallback_bytes = self.fallback_bytes.saturating_sub(allocation.len);
                self.fallback_arena.free(allocation);
            }
            if let Some(arenas) = &mut self.translucent_arenas {
                arenas.free(page.translucent);
            }
            // Keep the free list highest-first so `pop` hands out the lowest.
            let index = self
                .free_uniforms
                .partition_point(|free| *free > page.uniform);
            self.free_uniforms.insert(index, page.uniform);
            // The records outlive the eviction in host memory so a revisit
            // uploads them instead of meshing. The `Arc` moves; nothing is
            // copied. A zero-byte cache drops them here, as before.
            if self.ram.is_none() {
                self.host_cache.insert(origin, page.records);
            }
            self.evicted_pages += 1;
        }
    }

    /// Add `UNIFORM_INCREMENT` region uniform slots and rebuild the uniform
    /// buffer. Called when every slot is held by a resident page.
    fn grow_uniforms(&mut self) -> Result<(), RenderError> {
        let new_count = self.region_origins.len() + UNIFORM_INCREMENT;
        self.region_origins.resize(new_count, [0.0; 4]);
        self.free_uniforms
            .extend((new_count - UNIFORM_INCREMENT..new_count).rev());
        self.region_uniforms = frame::build_region_uniforms(
            &self.context.device,
            &self.context,
            &self.region_origins,
            "blockscope page origins",
        );
        Ok(())
    }
}

fn elapsed_us(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX)
}
