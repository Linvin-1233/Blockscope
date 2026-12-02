use super::super::RenderStatistics;
use super::super::bin::worker_count;
use super::compact::COMPACT_FACE_GROUPS;
use super::cull::{self, PageCull, PageGraph};
use super::residency_encode::{
    COMPACT_QUAD_BYTES, PageRecords, SLOT_QUADS, encode_page, page_visible, slot_bytes,
};
use super::{GpuFailure, atlas, backend, compact, frame, instance, resolve, targets};
use crate::{Camera, RenderError, RenderOptions, RenderOutput};
use blockscope_material::TextureSet;
use blockscope_mesh::PageMesher;
use blockscope_scene::{Bounds, Scene};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;

/// One resident page. Qualifying quads live in the shared arena at
/// `slot * SLOT_QUADS` with ranges relative to the slot, so they stay valid
/// when the slot is reused. Quads that did not qualify (off-grid model
/// vertices, billboards) keep the full record in one shared fallback buffer;
/// `fallback` is the page's slice of it and `fallback_ranges` are relative
/// to that slice.
struct CachedPage {
    /// Arena slot, or `None` when no quad qualified and the page is drawn
    /// entirely from the fallback buffer.
    slot: Option<usize>,
    ranges: [(u32, u32); COMPACT_FACE_GROUPS],
    fallback: Vec<instance::GpuQuad>,
    fallback_ranges: [(u32, u32); instance::FACE_GROUP_COUNT],
}

impl CachedPage {
    /// Bytes this page is charged against the budget.
    fn bytes(&self) -> u64 {
        self.slot.map_or(0, |_| slot_bytes())
            + self.fallback.len() as u64 * std::mem::size_of::<instance::GpuQuad>() as u64
    }

    fn fallback_bytes(&self) -> u64 {
        self.fallback.len() as u64 * std::mem::size_of::<instance::GpuQuad>() as u64
    }

    /// Compact quad count when the page has an arena slot.
    fn compact_len(&self) -> Option<usize> {
        self.slot?;
        Some(self.ranges.iter().map(|(_, count)| *count as usize).sum())
    }
}

/// Slots the arena grows by, and the most it holds on `new`. One increment
/// is 64 x 1,179,648 bytes, about 72 MB. Small enough that a small scene
/// does not pay for the whole budget up front; large enough that a big
/// scene copies the arena a handful of times during load, not per frame.
pub const ARENA_INCREMENT_SLOTS: usize = 64;

/// A bounded page-cache session. It builds and uploads only the 16x16x16 pages
/// requested by the current camera, instead of retaining the whole scene mesh.
///
/// Resident pages share one arena buffer of fixed-size slots that grows in
/// `ARENA_INCREMENT_SLOTS` steps as pages arrive. Every frame binds that
/// buffer once and issues one draw per (visible page, visible face group)
/// with the page origin supplied through a dynamic uniform offset, so the
/// frame never rebinds a vertex buffer.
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
    /// One buffer of `arena_slots * SLOT_QUADS * 32` bytes, grown by copy.
    arena: wgpu::Buffer,
    /// Slots the arena holds right now. Slots are dense: `0..arena_slots`.
    arena_slots: usize,
    /// Slots the effective budget allows; growth stops here.
    budget_slots: usize,
    /// Every resident page's non-qualifying quads as full records, in page
    /// order. Rebuilt whenever the resident set changes; the byte count is
    /// small because block quads almost always qualify.
    fallback_buffer: Option<wgpu::Buffer>,
    /// Slots not held by a resident page, lowest first. Only slots that
    /// exist: `grow_arena` mints more.
    free_slots: Vec<usize>,
    /// Page origin per slot relative to `frame_origin`, re-uploaded whenever
    /// the resident set changes. Slot `s` reads offset `s * stride`.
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
    max_pages: usize,
    /// Byte budget after the working-set clamp: `min(max_bytes, cap)`.
    /// Compared against slot counts: a resident page is charged one full
    /// slot (`SLOT_QUADS * 32` bytes) regardless of fill, which is what the
    /// arena actually reserves.
    max_bytes: u64,
    /// The caller's budget before the clamp, for diagnostics.
    requested_bytes: u64,
    pages_per_frame: usize,
    /// Slot bytes plus fallback record bytes charged to the budget.
    bytes: u64,
    /// Fallback record bytes resident so far, bounded by `fallback_limit`
    /// because they share one buffer.
    fallback_bytes: u64,
    /// The device's single-buffer limit; the fallback buffer may not exceed it.
    fallback_limit: u64,
    loaded_pages: u64,
    evicted_pages: u64,
    vertex_buffer_binds: u64,
}

impl<'a> PageResidencySession<'a> {
    /// Slots the arena grows by, and the most it holds on `new`.
    pub const ARENA_INCREMENT_SLOTS: usize = ARENA_INCREMENT_SLOTS;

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
        // failing before the first frame.
        let fixed_bytes =
            super::budget::estimate_session_bytes(width, height, 1, false, 0, 0, atlas.bytes);
        let effective_budget =
            max_bytes.min(page_geometry_cap(context.working_set_bytes, fixed_bytes));
        if effective_budget < slot_bytes() {
            return Err(RenderError::unavailable(format!(
                "page geometry cap is {effective_budget} bytes after {fixed_bytes} fixed bytes, one slot needs {}",
                slot_bytes()
            )));
        }

        // The arena opens at one increment and grows by copy as pages
        // arrive, up to the effective budget. Reserving the whole budget
        // up front is what made a 1536 MB budget fail on a 4 GB card
        // while a 1024 MB one used a third of its arena.
        let slot_bytes = slot_bytes();
        let budget_slots = u64::try_from(max_pages)
            .unwrap_or(u64::MAX)
            .min(effective_budget.div_ceil(slot_bytes));
        let Some(budget_slots) = usize::try_from(budget_slots.max(1)).ok() else {
            return Err(RenderError::invalid("page cache slot count overflow"));
        };
        let slot_count = budget_slots.min(ARENA_INCREMENT_SLOTS);
        let arena_bytes = slot_bytes.saturating_mul(slot_count as u64);
        if arena_bytes > limits.max_buffer_size {
            return Err(RenderError::unavailable(format!(
                "page arena needs {arena_bytes} bytes, GPU buffer limit is {}",
                limits.max_buffer_size
            )));
        }
        let arena = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blockscope page arena"),
            size: arena_bytes,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let free_slots: Vec<usize> = (0..slot_count).rev().collect();

        let all_pages: Vec<[i32; 3]> = mesher.page_origins().collect();
        // Mesh page origins are block coordinates; the graph is keyed by
        // page index, so the drawable universe is converted once here.
        let drawable: BTreeSet<[i32; 3]> = all_pages
            .iter()
            .map(|origin| cull::page_of(origin.map(i64::from)))
            .collect();
        let page_graph = PageGraph::new(scene, cull::opaque_full_cube_predicate());

        // One origin slot per arena slot so a page's slot index is also its
        // dynamic offset index.
        let region_origins: Vec<[f32; 4]> = vec![[0.0; 4]; slot_count];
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
            arena,
            arena_slots: slot_count,
            budget_slots,
            fallback_buffer: None,
            free_slots,
            region_origins,
            region_uniforms,
            pages: BTreeMap::new(),
            all_pages,
            drawable,
            page_graph,
            page_cull: None,
            max_pages,
            max_bytes: effective_budget,
            requested_bytes: max_bytes,
            pages_per_frame,
            bytes: 0,
            fallback_bytes: 0,
            fallback_limit: limits.max_buffer_size,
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
            .filter(|page| page.slot.is_some())
            .count()
    }

    /// Full records in the shared fallback buffer across all resident pages.
    pub fn fallback_records(&self) -> usize {
        self.pages.values().map(|page| page.fallback.len()).sum()
    }

    /// Number of vertex buffers holding resident page geometry: the arena,
    /// plus the shared fallback buffer when any page has a non-qualifying
    /// quad.
    pub fn arena_buffers(&self) -> usize {
        1 + usize::from(self.fallback_buffer.is_some())
    }

    /// Resident pages with at least one quad in the fallback buffer.
    pub fn fallback_pages(&self) -> usize {
        self.pages
            .values()
            .filter(|page| !page.fallback.is_empty())
            .count()
    }

    /// `set_vertex_buffer` calls recorded by the most recent frame.
    pub const fn vertex_buffer_binds_per_frame(&self) -> u64 {
        self.vertex_buffer_binds
    }

    pub const fn resident_bytes(&self) -> u64 {
        self.bytes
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

    /// Slots the arena holds right now. Opens at one increment and grows
    /// in increments up to the budget.
    pub const fn arena_slots(&self) -> usize {
        self.arena_slots
    }

    /// Bytes the arena buffer holds right now: `arena_slots * slot_bytes`.
    pub fn arena_bytes(&self) -> u64 {
        self.arena_slots as u64 * slot_bytes()
    }

    /// Slots the effective budget allows; growth stops here.
    pub const fn budget_slots(&self) -> usize {
        self.budget_slots
    }

    /// Bytes one resident page is charged against `max_bytes`. A page takes
    /// one arena slot regardless of how full it is, so the budget is in
    /// slots: `max_bytes / slot_bytes()` pages fit at most.
    pub const fn slot_bytes() -> u64 {
        slot_bytes()
    }

    /// Quads one arena slot holds. Pages with more quads, or any quad that
    /// does not qualify for the compact record, use a private buffer.
    pub const fn slot_quads() -> usize {
        SLOT_QUADS
    }

    /// `(occupied pages, wall pages)`: how many pages the occlusion graph
    /// knows, and how many of those are opaque full cubes on all six faces.
    /// A low wall count means page-level occlusion cannot hide much in this
    /// scene, whatever the camera.
    pub fn occlusion_walls(&self) -> (usize, usize) {
        self.page_graph.wall_summary()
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
        // Visible arena pages as (slot, face-group ranges relative to slot).
        type PageDraw = (usize, Vec<backend::CompactRange>);
        let mut draws: Vec<PageDraw> = Vec::new();
        // Fallback ranges of every visible page, absolute in the shared
        // fallback buffer. Pages are visited in map order, the same order
        // the buffer was built in, so the running total is the page's base.
        let mut fallback_base = 0usize;
        let mut fallback_ranges: Vec<(u32, u32)> = Vec::new();

        for (origin, page) in &self.pages {
            if !page_visible(*origin, &camera, self.width, self.height) {
                fallback_base += page.fallback.len();
                continue;
            }
            let mut page_ranges = Vec::with_capacity(COMPACT_FACE_GROUPS);
            let mut drew_arena = false;
            if let Some(slot) = page.slot {
                for (group, &(first, count)) in page.ranges.iter().enumerate() {
                    if count == 0 || !instance::face_visible(group, forward) {
                        continue;
                    }
                    page_ranges.push(backend::CompactRange {
                        first: (slot * SLOT_QUADS) as u32 + first,
                        count,
                        group,
                    });
                    visible_quads = visible_quads.saturating_add(u64::from(count));
                }
                drew_arena = !page_ranges.is_empty();
                if drew_arena {
                    draws.push((slot, page_ranges));
                }
            }
            // Full records keep the instance pipeline's seven face groups.
            let mut drew_fallback = false;
            for (group, &(first, count)) in page.fallback_ranges.iter().enumerate() {
                if count == 0 || !instance::face_visible(group, forward) {
                    continue;
                }
                fallback_ranges.push((fallback_base as u32 + first, count));
                visible_quads = visible_quads.saturating_add(u64::from(count));
                drew_fallback = true;
            }
            if drew_arena || drew_fallback {
                drawn_pages += 1;
            }
            fallback_base += page.fallback.len();
        }

        // One bind for the arena and one for the shared fallback buffer.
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
                &self.arena,
                &draws,
                self.context.compact_pipelines.as_ref(),
            );
        }
        if let Some(buffer) = &self.fallback_buffer
            && !fallback_ranges.is_empty()
        {
            backend::draw_instance_batches(
                device,
                queue,
                &self.targets.color_view,
                &self.targets.depth_view,
                &self.context.instance_pipeline,
                self.atlas.bind_group(options.texture_filter),
                &self.camera_bind_group,
                &[backend::InstanceBatch {
                    buffer,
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
        let mut fallback_dirty = !stale.is_empty();
        for origin in stale {
            self.evict_page(origin);
        }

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
            // No free slot is not the end while the arena can grow: grow
            // once here, before meshing, so the page below has a slot.
            if self.free_slots.is_empty() {
                if self.arena_slots >= self.budget_slots {
                    break;
                }
                self.grow_arena(self.fallback_limit)?;
            }
            // Build and encode on a worker thread so the frame thread only
            // uploads. The mesher borrows the scene for `'a`, which a scoped
            // thread can hold for the duration of the build.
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

            // Qualifying quads go to an arena slot; the rest stay on the
            // page and are uploaded to the shared fallback buffer below.
            // A page with no qualifying quads needs no slot.
            let fallback_bytes =
                records.fallback.len() as u64 * std::mem::size_of::<instance::GpuQuad>() as u64;
            if self.bytes.saturating_add(fallback_bytes) > self.max_bytes {
                break;
            }
            // The fallback is one buffer, so its combined size is also
            // bounded by the device's single-buffer limit, which can be
            // below `max_bytes` on a textured catalog with many off-grid
            // quads. Refuse the page rather than fail at upload.
            if self.fallback_bytes.saturating_add(fallback_bytes) > self.fallback_limit {
                break;
            }
            let slot = if records.compact.is_empty() {
                self.bytes += fallback_bytes;
                self.fallback_bytes += fallback_bytes;
                None
            } else {
                debug_assert!(records.compact.len() <= SLOT_QUADS);
                let Some(slot) = self.free_slots.pop() else {
                    // No slot left: leave the page missing rather than
                    // evicting a page the camera still wants.
                    break;
                };
                let slot_bytes = slot_bytes();
                if self.bytes.saturating_add(slot_bytes + fallback_bytes) > self.max_bytes {
                    self.free_slots.push(slot);
                    break;
                }
                let first = slot * SLOT_QUADS * COMPACT_QUAD_BYTES;
                self.context.queue.write_buffer(
                    &self.arena,
                    first as u64,
                    bytemuck::cast_slice(&records.compact),
                );
                self.bytes += slot_bytes + fallback_bytes;
                self.fallback_bytes += fallback_bytes;
                self.region_origins[slot] = [
                    (origin[0] - self.frame_origin[0]) as f32,
                    (origin[1] - self.frame_origin[1]) as f32,
                    (origin[2] - self.frame_origin[2]) as f32,
                    0.0,
                ];
                origins_dirty = true;
                Some(slot)
            };
            if !records.fallback.is_empty() {
                fallback_dirty = true;
            }
            let page = CachedPage {
                slot,
                ranges: records.compact_ranges,
                fallback: records.fallback,
                fallback_ranges: records.fallback_ranges,
            };
            self.pages.insert(*origin, page);
            self.loaded_pages += 1;
            loaded_this_frame += 1;
        }

        if origins_dirty {
            self.region_uniforms = frame::build_region_uniforms(
                &self.context.device,
                &self.context,
                &self.region_origins,
                "blockscope page origins",
            );
        }
        if fallback_dirty {
            self.rebuild_fallback();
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
            self.fallback_bytes = self.fallback_bytes.saturating_sub(page.fallback_bytes());
            if let Some(slot) = page.slot {
                // Keep the free list lowest-first so slots pack.
                let index = self.free_slots.partition_point(|free| *free < slot);
                self.free_slots.insert(index, slot);
            }
            self.evicted_pages += 1;
        }
    }

    /// Grow the arena by one increment, up to the budget and the device's
    /// buffer limit.
    ///
    /// wgpu cannot resize a buffer, so this creates the larger one and
    /// copies the old one into it on the GPU. The CPU keeps no copy of
    /// resident compact records, so a GPU-side copy is the only way to
    /// grow without adding host memory. The copy and the frame's draws go
    /// through the same queue, and wgpu preserves submission order, so a
    /// draw after this reads the new buffer. The old buffer is dropped
    /// here; wgpu keeps it alive until the copy completes.
    fn grow_arena(&mut self, max_buffer_size: u64) -> Result<(), RenderError> {
        let new_slots = self
            .arena_slots
            .saturating_add(ARENA_INCREMENT_SLOTS)
            .min(self.budget_slots);
        if new_slots <= self.arena_slots {
            return Ok(());
        }
        let new_bytes = new_slots as u64 * slot_bytes();
        if new_bytes > max_buffer_size {
            // Cannot grow: the budget is effectively what the device allows
            // for one buffer.
            self.budget_slots = self.arena_slots;
            return Ok(());
        }
        let device = &self.context.device;
        let new_arena = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blockscope page arena"),
            size: new_bytes,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("blockscope page arena grow"),
        });
        encoder.copy_buffer_to_buffer(&self.arena, 0, &new_arena, 0, self.arena_bytes());
        self.context.queue.submit(Some(encoder.finish()));
        self.arena = new_arena;

        // Mint the new slots, highest first so `pop` hands out the lowest,
        // and keep the free list sorted overall.
        let new_free: Vec<usize> = (self.arena_slots..new_slots).rev().collect();
        for slot in new_free {
            let index = self.free_slots.partition_point(|free| *free < slot);
            self.free_slots.insert(index, slot);
        }
        self.arena_slots = new_slots;
        self.region_origins.resize(new_slots, [0.0; 4]);
        // The region uniform buffer is sized from `region_origins`; it must
        // be rebuilt before the frame binds the new slots.
        self.region_uniforms = frame::build_region_uniforms(
            device,
            &self.context,
            &self.region_origins,
            "blockscope page origins",
        );
        Ok(())
    }

    /// Re-upload every resident page's non-qualifying quads into one buffer.
    /// Records carry their page offset, so pages are appended in map order
    /// and the draw loop recomputes the same running base. Called only when
    /// the resident set changes; the byte count is a small fraction of the
    /// arena because block quads almost always qualify.
    fn rebuild_fallback(&mut self) {
        let total: usize = self.pages.values().map(|page| page.fallback.len()).sum();
        if total == 0 {
            self.fallback_buffer = None;
            return;
        }
        let mut records = Vec::with_capacity(total);
        for page in self.pages.values() {
            records.extend_from_slice(&page.fallback);
        }
        // Allocate and write rather than `mapped_at_creation`: wgpu stages a
        // mapped buffer through a size-capped staging copy that fails well
        // below `max_buffer_size` on large fallbacks. The arena is written
        // the same way and handles hundreds of megabytes.
        let bytes: &[u8] = bytemuck::cast_slice(&records);
        let buffer = self.context.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blockscope page fallback instances"),
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.context.queue.write_buffer(&buffer, 0, bytes);
        self.fallback_buffer = Some(buffer);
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
/// The cap must also cover the load-time peak, not only the steady state:
/// `rebuild_fallback` creates the new fallback buffer before the old one is
/// dropped, so for one submit the fallback exists twice. On `000001`
/// textured that peak is what failed at 1,723 MB resident with a 25
/// percent headroom. Forty percent keeps the steady state near 60 percent
/// of the working set and leaves room for the duplicate. This is a
/// single-host measurement; the constant is named so a second card can
/// turn it into a range, and it can drop once the fallback uploads
/// incrementally.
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
