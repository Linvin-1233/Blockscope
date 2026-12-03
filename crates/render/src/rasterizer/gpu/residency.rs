use super::super::RenderStatistics;
use super::super::bin::worker_count;
use super::compact::COMPACT_FACE_GROUPS;
use super::cull::{self, PageCull, PageGraph};
use super::residency_alloc::{
    ARENA_INCREMENT_BYTES, Allocation, ByteArena, MAX_CLASS_BYTES, MIN_CLASS_BYTES, class_histogram,
};
use super::residency_cache::{HostCache, default_host_cache_budget};
use super::residency_encode::{
    COMPACT_QUAD_BYTES, PageRecords, SLOT_QUADS, encode_page, page_visible,
};
use super::residency_fallback::{FallbackAllocation, FallbackArena};
use super::{GpuFailure, atlas, backend, compact, frame, instance, resolve, targets};
use crate::{Camera, RenderError, RenderOptions, RenderOutput};
use blockscope_material::TextureSet;
use blockscope_mesh::PageMesher;
use blockscope_scene::{Bounds, Scene};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;

/// Bytes one compact record.
const COMPACT_STRIDE: u64 = COMPACT_QUAD_BYTES as u64;
/// Bytes one fallback record.
const FALLBACK_STRIDE: u64 = std::mem::size_of::<instance::GpuQuad>() as u64;
/// The fallback arena opens at this and grows by it. Smaller than the
/// compact arena's 64 MB because a scene with no fallback never touches
/// it; `000001`'s fallback is 2.4 MB per page so 16 MB holds six pages
/// before the first growth.
const FALLBACK_ARENA_INCREMENT: u64 = 16 * 1024 * 1024;
/// Region uniform slots the uniform buffer grows by; 16 B each padded to
/// the device alignment, so a thousand pages cost well under a megabyte.
const UNIFORM_INCREMENT: usize = 1024;

/// One resident page. Its qualifying quads live in the compact arena in
/// one size-class allocation; its non-qualifying quads (off-grid model
/// vertices, billboards) live in the fallback arena in one contiguous
/// range. Ranges are relative to the allocation so they stay valid when it
/// is reused. `uniform` is the page's slot in the region uniform buffer,
/// independent of any arena offset.
struct CachedPage {
    /// Compact arena allocation, or `None` when no quad qualified.
    compact: Option<Allocation>,
    /// Region uniform slot: carries this page's origin to the shader.
    uniform: usize,
    /// Fallback arena range, or `None` when every quad qualified.
    fallback: Option<FallbackAllocation>,
    /// The encoded records: the face-group ranges the draw loop reads and
    /// the bytes the host cache keeps on eviction. Shared, never mutated
    /// after encode.
    records: Arc<PageRecords>,
}

impl CachedPage {
    /// Bytes this page is charged against the budget: its compact class
    /// plus its aligned fallback range.
    fn bytes(&self) -> u64 {
        self.compact.map_or(0, |allocation| allocation.class)
            + self.fallback.map_or(0, |allocation| allocation.len)
    }

    /// Exact bytes the page's records occupy, before class rounding.
    fn record_bytes(&self) -> u64 {
        self.records.record_bytes()
    }

    /// Compact quad count when the page has a compact allocation.
    fn compact_len(&self) -> Option<usize> {
        self.compact?;
        Some(
            self.records
                .compact_ranges
                .iter()
                .map(|(_, count)| *count as usize)
                .sum(),
        )
    }

    /// Fallback record count.
    fn fallback_len(&self) -> usize {
        self.records
            .fallback_ranges
            .iter()
            .map(|(_, count)| *count as usize)
            .sum()
    }
}
/// A bounded page-cache session. It builds and uploads only the 16x16x16 pages
/// requested by the current camera, instead of retaining the whole scene mesh.
///
/// Resident pages share two arena buffers, one per record kind, each
/// growing in 64 MB increments as pages arrive. A page is charged the
/// size class its records round up to. Every frame binds each buffer once
/// and issues one draw per (visible page, visible face group) with the
/// page origin supplied through a dynamic uniform offset, so the frame
/// never rebinds a vertex buffer.
pub struct PageResidencySession<'a> {
    context: Arc<backend::GpuContext>,
    atlas: atlas::CachedAtlas,
    mesher: PageMesher<'a>,
    bounds: Bounds,
    base_options: RenderOptions,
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
    all_pages: Vec<[i32; 3]>,
    /// Drawable pages as a set, the universe `page_cull` reports over.
    drawable: BTreeSet<[i32; 3]>,
    /// Occlusion graph over the scene, so a page hidden behind opaque
    /// geometry is never requested. Same graph the frame session uses.
    page_graph: PageGraph,
    /// The most recent frame's page cull, for the statistics.
    page_cull: Option<PageCull>,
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
        let fixed_bytes =
            super::budget::estimate_session_bytes(width, height, 1, false, 0, 0, atlas.bytes);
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

        let all_pages: Vec<[i32; 3]> = mesher.page_origins().collect();
        // Mesh page origins are block coordinates; the graph is keyed by
        // page index, so the drawable universe is converted once here.
        let drawable: BTreeSet<[i32; 3]> = all_pages
            .iter()
            .map(|origin| cull::page_of(origin.map(i64::from)))
            .collect();
        let page_graph = PageGraph::new(scene, cull::opaque_full_cube_predicate());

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
            atlas,
            mesher,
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
            free_uniforms,
            region_origins,
            region_uniforms,
            pages: BTreeMap::new(),
            all_pages,
            drawable,
            page_graph,
            page_cull: None,
            host_cache: HostCache::new(default_host_cache_budget()),
            select_us: 0,
            mesh_us: 0,
            upload_us: 0,
            max_pages,
            max_bytes: effective_budget,
            requested_bytes: max_bytes,
            pages_per_frame,
            bytes: 0,
            fallback_bytes: 0,
            loaded_pages: 0,
            evicted_pages: 0,
            vertex_buffer_binds: 0,
        })
    }

    pub const fn size(&self) -> (u32, u32) {
        (self.width, self.height)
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
            .filter(|page| page.compact.is_some())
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
        1 + usize::from(self.fallback_records() > 0)
    }

    /// Resident pages with at least one quad in the fallback arena.
    pub fn fallback_pages(&self) -> usize {
        self.pages
            .values()
            .filter(|page| page.fallback.is_some())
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
        class_histogram(self.pages.values().filter_map(|page| page.compact))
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
    }

    /// Bytes the fallback arena buffer holds right now.
    pub fn fallback_arena_bytes(&self) -> u64 {
        self.fallback_arena.capacity()
    }

    /// Growths both arenas have done, for the bench.
    pub const fn arena_growths(&self) -> u64 {
        self.compact_arena.growths + self.fallback_arena.growths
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

    fn draw_frame(&mut self, options: &RenderOptions) -> Result<RenderStatistics, RenderError> {
        options.validate()?;
        if options.internal_width() != self.width || options.internal_height() != self.height {
            return Err(RenderError::invalid(
                "frame size must match the page session",
            ));
        }
        if options.supersample != self.base_options.supersample {
            return Err(RenderError::invalid(
                "frame supersample must match the page session",
            ));
        }
        // Records are encoded under the lighting profile in effect when
        // the page loaded, and the host cache is keyed by origin alone.
        // A frame under another profile could be served records whose AO
        // bytes belong to the old one.
        if options.lighting != self.base_options.lighting {
            return Err(RenderError::invalid(
                "frame lighting must match the page session",
            ));
        }

        let camera = Camera::new(&self.bounds, options)?;
        let (desired_pages, missing_pages) = self.prepare_pages(&camera, options)?;
        let gpu_camera =
            super::camera_uniform_for_bounds_with_origin(&self.bounds, &camera, self.frame_origin)?;
        self.context
            .queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&gpu_camera));

        let device = &self.context.device;
        let queue = &self.context.queue;
        backend::clear_targets(
            device,
            queue,
            &self.targets.color_view,
            &self.targets.depth_view,
            options.background,
        );

        let forward = camera.forward();
        let mut visible_quads = 0u64;
        let mut drawn_pages = 0u64;
        // Visible compact pages as (uniform slot, face-group ranges with
        // instance indices absolute in the arena).
        type PageDraw = (usize, Vec<backend::CompactRange>);
        let mut draws: Vec<PageDraw> = Vec::new();
        // Fallback ranges of every visible page, absolute in the fallback
        // arena. A page's records may span allocations, so a face-group
        // range is split at allocation boundaries.
        let mut fallback_ranges: Vec<(u32, u32)> = Vec::new();

        for (origin, page) in &self.pages {
            if !page_visible(*origin, &camera, self.width, self.height) {
                continue;
            }
            let mut page_ranges = Vec::with_capacity(COMPACT_FACE_GROUPS);
            let mut drew_arena = false;
            if let Some(allocation) = page.compact {
                // The allocation offset is a multiple of the record stride,
                // so the first instance index is exact.
                let base = (allocation.offset / COMPACT_STRIDE) as u32;
                for (group, &(first, count)) in page.records.compact_ranges.iter().enumerate() {
                    if count == 0 || !instance::face_visible(group, forward) {
                        continue;
                    }
                    page_ranges.push(backend::CompactRange {
                        first: base + first,
                        count,
                        group,
                    });
                    visible_quads = visible_quads.saturating_add(u64::from(count));
                }
                drew_arena = !page_ranges.is_empty();
                if drew_arena {
                    draws.push((page.uniform, page_ranges));
                }
            }
            // Full records keep the instance pipeline's seven face groups.
            // A page's fallback is one range, so the range offset is the
            // base and every group is relative to it.
            let mut drew_fallback = false;
            if let Some(allocation) = page.fallback {
                let base = (allocation.offset / FALLBACK_STRIDE) as u32;
                for (group, &(first, count)) in page.records.fallback_ranges.iter().enumerate() {
                    if count == 0 || !instance::face_visible(group, forward) {
                        continue;
                    }
                    fallback_ranges.push((base + first, count));
                    visible_quads = visible_quads.saturating_add(u64::from(count));
                    drew_fallback = true;
                }
            }
            if drew_arena || drew_fallback {
                drawn_pages += 1;
            }
        }

        // One bind for each arena that has something to draw.
        self.vertex_buffer_binds =
            u64::from(!draws.is_empty()) + u64::from(!fallback_ranges.is_empty());
        if !draws.is_empty() {
            backend::draw_compact_pages(
                device,
                queue,
                &self.targets.color_view,
                &self.targets.depth_view,
                self.atlas.bind_group(options.texture_filter),
                &self.camera_bind_group,
                &self.region_uniforms,
                &self.face_shade_bind_group,
                self.compact_arena.buffer(),
                &draws,
                self.context.compact_pipelines.as_ref(),
            );
        }
        if !fallback_ranges.is_empty() {
            backend::draw_instance_batches(
                device,
                queue,
                &self.targets.color_view,
                &self.targets.depth_view,
                &self.context.instance_pipeline,
                self.atlas.bind_group(options.texture_filter),
                &self.camera_bind_group,
                &[backend::InstanceBatch {
                    buffer: self.fallback_arena.buffer(),
                    ranges: &fallback_ranges,
                }],
            );
        }
        if let Some(message) = backend::take_error(&self.context.errors) {
            atlas::clear_cache();
            return Err(RenderError::gpu(format!("GPU page draw failed: {message}")));
        }

        Ok(RenderStatistics {
            width: options.width,
            height: options.height,
            supersample: options.supersample,
            internal_width: self.width,
            internal_height: self.height,
            triangles: visible_quads.saturating_mul(2),
            opaque_triangles: visible_quads.saturating_mul(2),
            visible_quads,
            drawn_regions: drawn_pages,
            total_regions: desired_pages as u64,
            resident_pages: self.pages.len() as u64,
            loaded_pages: self.loaded_pages,
            evicted_pages: self.evicted_pages,
            missing_pages,
            host_cache_hits: self.host_cache.hits(),
            host_cache_misses: self.host_cache.misses(),
            host_cache_bytes: self.host_cache.bytes(),
            residency_select_us: self.select_us,
            residency_mesh_us: self.mesh_us,
            residency_upload_us: self.upload_us,
            pages_total: self.page_cull.as_ref().map_or(0, |cull| cull.total),
            pages_frustum: self
                .page_cull
                .as_ref()
                .map_or(0, |cull| cull.frustum.len() as u64),
            pages_occluded: self
                .page_cull
                .as_ref()
                .map_or(0, |cull| (cull.frustum.len() - cull.visible.len()) as u64),
            pages_drawn: drawn_pages,
            backend_used: crate::RenderBackend::Gpu,
            ..Default::default()
        })
    }

    fn prepare_pages(
        &mut self,
        camera: &Camera,
        options: &RenderOptions,
    ) -> Result<(usize, u64), RenderError> {
        let frame_started = Instant::now();
        let (desired, cull) = self.desired_pages(camera, options);
        self.page_cull = Some(cull);
        let desired_set: std::collections::BTreeSet<[i32; 3]> = desired.iter().copied().collect();
        let stale: Vec<[i32; 3]> = self
            .pages
            .keys()
            .filter(|origin| !desired_set.contains(*origin))
            .copied()
            .collect();
        let mut origins_dirty = !stale.is_empty();
        for origin in stale {
            self.evict_page(origin);
        }
        self.select_us = elapsed_us(frame_started);
        let mut mesh_us = 0u64;
        let mut upload_us = 0u64;

        let mut loaded_this_frame = 0;
        for origin in &desired {
            if self.pages.contains_key(origin) {
                continue;
            }
            if loaded_this_frame >= self.pages_per_frame || self.pages.len() >= self.max_pages {
                break;
            }
            // The budget is checked against the encoded size below, but once
            // it is full no later page fits either, so stop instead of
            // meshing every remaining page only to discard it.
            if self.bytes >= self.max_bytes {
                break;
            }
            // A page the camera has seen before comes from the host cache
            // as an upload; a new one is meshed and encoded on a worker
            // thread so the frame thread only uploads. The mesher borrows
            // the scene for `'a`, which a scoped thread can hold for the
            // duration of the build.
            let mesh_started = Instant::now();
            let records: Arc<PageRecords> = match self.host_cache.take(*origin) {
                Some(records) => records,
                None => {
                    let frame_origin = self.frame_origin;
                    let records = std::thread::scope(|scope| {
                        let mesher = &mut self.mesher;
                        scope
                            .spawn(move || -> Result<PageRecords, RenderError> {
                                let page = mesher.build_page(*origin).map_err(|error| {
                                    RenderError::invalid(format!("page mesh failed: {error}"))
                                })?;
                                Ok(encode_page(&page, options, frame_origin, SLOT_QUADS))
                            })
                            .join()
                    })
                    .map_err(|_| RenderError::gpu("page build worker panicked"))??;
                    Arc::new(records)
                }
            };
            mesh_us += elapsed_us(mesh_started);
            let upload_started = Instant::now();

            // Qualifying quads take one size-class allocation in the
            // compact arena; the rest take one or more in the fallback
            // arena. Both are written once here and never rebuilt.
            let compact_bytes = records.compact.len() as u64 * COMPACT_STRIDE;
            let charged_before = self.bytes;

            let compact = if records.compact.is_empty() {
                None
            } else {
                // A class with no stock is not the end while the arena can
                // grow: grow once and retry, then give up on this page.
                // `grow` only runs when the class is out, because `&&`
                // short-circuits.
                if !self.compact_arena.can_alloc(compact_bytes)
                    && (!self.can_grow_arenas()
                        || !self.compact_arena.grow(
                            compact_bytes,
                            &self.context.device,
                            &self.context.queue,
                        )?)
                {
                    break;
                }
                let Some(allocation) = self.compact_arena.alloc(compact_bytes) else {
                    break;
                };
                if self.bytes.saturating_add(allocation.class) > self.max_bytes {
                    self.compact_arena.free(allocation);
                    break;
                }
                self.context.queue.write_buffer(
                    self.compact_arena.buffer(),
                    allocation.offset,
                    bytemuck::cast_slice(&records.compact),
                );
                self.bytes += allocation.class;
                Some(allocation)
            };

            // Fallback records: one contiguous range sized to the records,
            // rounded up to the 92 B stride. No class rounding, because
            // the sizes do not cluster and a class would waste up to
            // half the page on this path. Grow when no free range fits.
            let fallback = if records.fallback.is_empty() {
                None
            } else {
                let want = records.fallback.len() as u64 * FALLBACK_STRIDE;
                if self.fallback_arena.largest_free() < want
                    && (!self.can_grow_arenas()
                        || !self.fallback_arena.grow(
                            FALLBACK_ARENA_INCREMENT,
                            want,
                            FALLBACK_STRIDE,
                            &self.context.device,
                            &self.context.queue,
                        )?)
                {
                    if let Some(allocation) = compact {
                        self.compact_arena.free(allocation);
                    }
                    self.bytes = charged_before;
                    break;
                }
                let Some(allocation) = self.fallback_arena.alloc(want, FALLBACK_STRIDE) else {
                    if let Some(allocation) = compact {
                        self.compact_arena.free(allocation);
                    }
                    self.bytes = charged_before;
                    break;
                };
                if self.bytes.saturating_add(allocation.len) > self.max_bytes {
                    self.fallback_arena.free(allocation);
                    if let Some(allocation) = compact {
                        self.compact_arena.free(allocation);
                    }
                    self.bytes = charged_before;
                    break;
                }
                self.context.queue.write_buffer(
                    self.fallback_arena.buffer(),
                    allocation.offset,
                    bytemuck::cast_slice(&records.fallback),
                );
                self.bytes += allocation.len;
                self.fallback_bytes += allocation.len;
                Some(allocation)
            };

            // Every resident page takes a uniform slot for its origin,
            // whatever its records took. Grow the slot list when empty.
            if self.free_uniforms.is_empty() {
                self.grow_uniforms()?;
            }
            let uniform = self.free_uniforms.pop().expect("free_uniforms non-empty");
            self.region_origins[uniform] = [
                (origin[0] - self.frame_origin[0]) as f32,
                (origin[1] - self.frame_origin[1]) as f32,
                (origin[2] - self.frame_origin[2]) as f32,
                0.0,
            ];
            origins_dirty = true;

            let page = CachedPage {
                compact,
                uniform,
                fallback,
                records,
            };
            self.pages.insert(*origin, page);
            self.loaded_pages += 1;
            loaded_this_frame += 1;
            upload_us += elapsed_us(upload_started);
        }
        self.mesh_us = mesh_us;
        self.upload_us = upload_us;

        if origins_dirty {
            self.region_uniforms = frame::build_region_uniforms(
                &self.context.device,
                &self.context,
                &self.region_origins,
                "blockscope page origins",
            );
        }

        let missing = desired
            .iter()
            .filter(|origin| !self.pages.contains_key(*origin))
            .count() as u64;
        Ok((desired.len(), missing))
    }

    /// Pages the camera wants, nearest to the target first, with the frame's
    /// page cull. A page the occlusion search rejected is dropped here so it
    /// is never meshed, uploaded, or charged against the budget. Pages the
    /// graph does not know stay desired.
    fn desired_pages(&self, camera: &Camera, options: &RenderOptions) -> (Vec<[i32; 3]>, PageCull) {
        let target = options.camera_target.unwrap_or([
            (self.bounds.min[0] as f64 + self.bounds.max_exclusive[0] as f64) * 0.5,
            (self.bounds.min[1] as f64 + self.bounds.max_exclusive[1] as f64) * 0.5,
            (self.bounds.min[2] as f64 + self.bounds.max_exclusive[2] as f64) * 0.5,
        ]);
        // An intersects-viewport test on the page box with a margin for
        // overhanging geometry, keyed by page index like the graph. The
        // margin only widens the test, which is what the search needs: it
        // must see every page a visible ray passes through, air included.
        let intersects_viewport =
            |page: [i32; 3]| page_visible(cull::page_origin(page), camera, self.width, self.height);
        let auto_fit = options.camera_target.is_none() && options.camera_zoom.is_none();
        let cull = cull::page_cull(
            &self.page_graph,
            camera,
            target,
            &self.bounds,
            auto_fit,
            &self.drawable,
            &intersects_viewport,
        );
        let mut candidates: Vec<([i32; 3], f64)> = self
            .all_pages
            .iter()
            .copied()
            .filter(|origin| {
                let page = cull::page_of(origin.map(i64::from));
                intersects_viewport(page) && !cull.is_occluded(page)
            })
            .map(|origin| {
                let center = [
                    origin[0] as f64 + 8.0,
                    origin[1] as f64 + 8.0,
                    origin[2] as f64 + 8.0,
                ];
                let dx = center[0] - target[0];
                let dy = center[1] - target[1];
                let dz = center[2] - target[2];
                (origin, dx * dx + dy * dy + dz * dz)
            })
            .collect();
        candidates.sort_by(|left, right| {
            left.1
                .total_cmp(&right.1)
                .then_with(|| left.0.cmp(&right.0))
        });
        (
            candidates.into_iter().map(|(origin, _)| origin).collect(),
            cull,
        )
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
            // Keep the free list highest-first so `pop` hands out the lowest.
            let index = self
                .free_uniforms
                .partition_point(|free| *free > page.uniform);
            self.free_uniforms.insert(index, page.uniform);
            // The records outlive the eviction in host memory so a revisit
            // uploads them instead of meshing. The `Arc` moves; nothing is
            // copied. A zero-byte cache drops them here, as before.
            self.host_cache.insert(origin, page.records);
            self.evicted_pages += 1;
        }
    }

    /// Whether either arena may grow by one more increment. The arenas'
    /// capacity is what the card holds; the charged bytes are what pages
    /// pay. Capacity runs ahead of charge because a class is larger than
    /// its records and an increment is minted whole, so the budget must
    /// bound capacity too or a budget near the cap overflows the card. The
    /// opening capacity is a fixed cost like the atlas and is allowed on
    /// top of the budget, so a budget smaller than the opening arenas
    /// still loads pages into them.
    fn can_grow_arenas(&self) -> bool {
        let capacity = self.compact_arena.capacity() + self.fallback_arena.capacity();
        let ceiling = self.max_bytes.saturating_add(self.opening_capacity);
        capacity.saturating_add(ARENA_INCREMENT_BYTES) <= ceiling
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

    fn readback_inner(&self, options: &RenderOptions) -> Result<(Vec<u8>, u64, u64), RenderError> {
        let device = &self.context.device;
        let queue = &self.context.queue;
        let readback_started = Instant::now();
        let mut resolve_us = 0;
        let rgba = backend::read_back(
            device,
            queue,
            &self.targets.color,
            &self.readback_buffer,
            self.width,
            self.height,
            self.row_stride,
            |readback| {
                let resolve_started = Instant::now();
                let rgba = resolve::resolve(
                    readback,
                    self.row_stride as usize,
                    self.width,
                    options.width,
                    options.height,
                    options.supersample,
                    worker_count(options.threads, options.height as usize),
                );
                resolve_us = elapsed_us(resolve_started);
                rgba
            },
        )
        .map_err(GpuFailure::into_error)?;
        let readback_us = elapsed_us(readback_started).saturating_sub(resolve_us);
        Ok((rgba, readback_us, resolve_us))
    }
}

fn build_face_shade_bind_group(
    device: &wgpu::Device,
    context: &backend::GpuContext,
    lighting: crate::LightingProfile,
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let shades = compact::FaceShades::new(lighting);
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("blockscope gpu page face shades"),
        contents: bytemuck::bytes_of(&shades),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("blockscope gpu page face shade bind group"),
        layout: &context.face_shade_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    });
    (buffer, bind_group)
}

fn elapsed_us(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX)
}

/// Driver headroom as a fraction of the working set. `estimate_session_bytes`
/// counts targets, readback, staging, and the atlas; the D3D12 driver and
/// wgpu's internal staging are not in that number. On the 4 GB reference
/// card 1024 MB of pages plus a 256 MB atlas runs and 1536 MB fails against
/// a 2.36 GB working set, so the usable steady-state range is 55 to 75
/// percent of it.
///
/// The headroom was raised from 25 to 40 when the fallback buffer was
/// rebuilt on every load (it existed twice for one submit), with the
/// expectation that it could drop once that duplicate was gone. It could
/// not: with the fallback on its own arena, 32 and 25 percent both fail
/// on `000001` at a 2048 MB budget. The arenas' capacity, not a
/// duplicate, is what the headroom covers: arena capacity runs ahead of
/// the charged bytes because the compact classes round up and the
/// fallback's first-fit holes cannot always be reused, so at a 1,403 MB
/// charge the arenas hold about 1.4 GB and the atlas another 256 MB.
/// Forty percent keeps that inside the working set. This is a single-host
/// measurement; the constant is named so a second card can turn it into a
/// range, and it can drop when the arenas' capacity tracks their charge
/// more closely.
const DRIVER_HEADROOM_PERCENT: u64 = 40;

/// Bytes the card can hold for page geometry: the working set minus the
/// session's fixed allocations minus driver headroom. Never negative; a
/// card too small for its own fixed allocations yields zero and `new`
/// refuses with one slot's byte count.
pub(super) fn page_geometry_cap(working_set_bytes: u64, fixed_bytes: u64) -> u64 {
    let headroom = working_set_bytes.saturating_mul(DRIVER_HEADROOM_PERCENT) / 100;
    working_set_bytes
        .saturating_sub(fixed_bytes)
        .saturating_sub(headroom)
}

#[cfg(test)]
mod tests {
    use super::page_geometry_cap;

    const MB: u64 = 1024 * 1024;

    #[test]
    fn cap_subtracts_fixed_bytes_and_headroom_from_the_working_set() {
        // 2 GB working set, 300 MB fixed, 40 percent headroom.
        let headroom = 2048 * MB * 40 / 100;
        assert_eq!(
            page_geometry_cap(2048 * MB, 300 * MB),
            2048 * MB - 300 * MB - headroom
        );
    }

    #[test]
    fn cap_is_zero_when_fixed_bytes_exceed_the_working_set() {
        assert_eq!(page_geometry_cap(1024 * MB, 2048 * MB), 0);
        assert_eq!(page_geometry_cap(0, 0), 0);
    }

    #[test]
    fn cap_is_an_upper_bound_not_a_pre_allocation() {
        // The cap only clamps a caller's budget; a smaller budget is the
        // caller's and is left alone. This is pinned by the clamp in `new`,
        // and here by the cap never being below what one increment needs
        // on a card that can hold it.
        let cap = page_geometry_cap(4 * 1024 * MB, 256 * MB);
        assert!(
            cap > 1024 * MB,
            "a 4 GB working set must hold more than 1 GB of pages"
        );
        assert!(cap < 3 * 1024 * MB, "and must leave the headroom out");
    }
}
