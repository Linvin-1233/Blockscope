use super::super::RenderStatistics;
use super::super::bin::worker_count;
use super::compact::COMPACT_FACE_GROUPS;
use super::{GpuFailure, atlas, backend, compact, frame, instance, resolve, targets};
use crate::{Camera, RenderError, RenderOptions, RenderOutput};
use blockscope_material::TextureSet;
use blockscope_mesh::{MeshPage, PageMesher, RenderLayer};
use blockscope_scene::{Bounds, Scene};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;

const PAGE_MARGIN: i32 = 3;

/// Maximum quads one page may hold in the arena. A 16^3 page of full cubes
/// exposes at most 3 * 16^3 faces (a checkerboard: every block shows three
/// faces to its three air neighbours), which is the ceiling for any page of
/// cubes; greedy meshing only reduces it. Pages above the cap use a
/// per-page fallback buffer so the image never depends on the cap.
pub(super) const SLOT_QUADS: usize = 3 * 16 * 16 * 16;
const COMPACT_QUAD_BYTES: usize = std::mem::size_of::<compact::CompactQuad>();

/// Where a cached page's geometry lives.
enum CachedPage {
    /// Compact records in the shared arena at `slot * SLOT_QUADS`. Ranges
    /// are relative to the slot so they stay valid when slots are reused.
    Arena {
        slot: usize,
        ranges: [(u32, u32); COMPACT_FACE_GROUPS],
    },
    /// Full records in a buffer of their own: the page did not fit the slot
    /// or a quad did not qualify for the compact record.
    Fallback {
        buffer: wgpu::Buffer,
        ranges: [(u32, u32); instance::FACE_GROUP_COUNT],
        bytes: u64,
    },
}

impl CachedPage {
    fn is_fallback(&self) -> bool {
        matches!(self, CachedPage::Fallback { .. })
    }
}

/// One page's encoded geometry, before it is placed in the arena.
struct PageRecords {
    compact: Vec<compact::CompactQuad>,
    compact_ranges: [(u32, u32); COMPACT_FACE_GROUPS],
    fallback: Vec<instance::GpuQuad>,
    fallback_ranges: [(u32, u32); instance::FACE_GROUP_COUNT],
}

/// A bounded page-cache session. It builds and uploads only the 16x16x16 pages
/// requested by the current camera, instead of retaining the whole scene mesh.
///
/// Resident pages share one arena buffer of fixed-size slots. Every frame
/// binds that buffer once and issues one draw per (visible page, visible face
/// group) with the page origin supplied through a dynamic uniform offset, so
/// the frame never rebinds a vertex buffer.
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
    /// One buffer of `max_pages * SLOT_QUADS * 32` bytes.
    arena: wgpu::Buffer,
    /// Slots not held by a resident page, lowest first.
    free_slots: Vec<usize>,
    /// Page origin per slot relative to `frame_origin`, re-uploaded whenever
    /// the resident set changes. Slot `s` reads offset `s * stride`.
    region_origins: Vec<[f32; 4]>,
    region_uniforms: frame::RegionUniforms,
    pages: BTreeMap<[i32; 3], CachedPage>,
    all_pages: Vec<[i32; 3]>,
    max_pages: usize,
    /// Byte budget. Compared against slot counts: a resident page is charged
    /// one full slot (`SLOT_QUADS * 32` bytes) regardless of fill, which is
    /// what the arena actually reserves.
    max_bytes: u64,
    pages_per_frame: usize,
    /// Sum of slot bytes and fallback buffer bytes charged to the budget.
    bytes: u64,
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

        // The arena is charged by slot, so the budget caps how many slots
        // exist. Never allocate more slots than the budget can hold.
        let slot_bytes = slot_bytes();
        let budget_slots = u64::try_from(max_pages)
            .unwrap_or(u64::MAX)
            .min(max_bytes.div_ceil(slot_bytes));
        let Some(slot_count) = usize::try_from(budget_slots.max(1)).ok() else {
            return Err(RenderError::invalid("page cache slot count overflow"));
        };
        let arena_bytes = slot_bytes.saturating_mul(u64::try_from(slot_count).unwrap_or(u64::MAX));
        if arena_bytes > limits.max_buffer_size {
            return Err(RenderError::unavailable(format!(
                "page arena needs {arena_bytes} bytes, GPU buffer limit is {}",
                limits.max_buffer_size
            )));
        }
        let arena = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blockscope page arena"),
            size: arena_bytes,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let free_slots: Vec<usize> = (0..slot_count).rev().collect();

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
        let all_pages = mesher.page_origins().collect();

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
            free_slots,
            region_origins,
            region_uniforms,
            pages: BTreeMap::new(),
            all_pages,
            max_pages,
            max_bytes,
            pages_per_frame,
            bytes: 0,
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

    /// Number of vertex buffers holding resident page geometry. Always one
    /// for the arena, plus one per page on the fallback path.
    pub fn arena_buffers(&self) -> usize {
        1 + self
            .pages
            .values()
            .filter(|page| page.is_fallback())
            .count()
    }

    /// Pages drawn from a private buffer instead of the arena.
    pub fn fallback_pages(&self) -> usize {
        self.pages
            .values()
            .filter(|page| page.is_fallback())
            .count()
    }

    /// `set_vertex_buffer` calls recorded by the most recent frame.
    pub const fn vertex_buffer_binds_per_frame(&self) -> u64 {
        self.vertex_buffer_binds
    }

    pub const fn resident_bytes(&self) -> u64 {
        self.bytes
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
        type FallbackDraw<'b> = (&'b wgpu::Buffer, [(u32, u32); instance::FACE_GROUP_COUNT]);
        let mut fallbacks: Vec<FallbackDraw<'_>> = Vec::new();

        for (origin, page) in &self.pages {
            if !page_visible(*origin, &camera, self.width, self.height) {
                continue;
            }
            match page {
                CachedPage::Arena { slot, ranges } => {
                    let mut page_ranges = Vec::with_capacity(COMPACT_FACE_GROUPS);
                    for (group, &(first, count)) in ranges.iter().enumerate() {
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
                    if page_ranges.is_empty() {
                        continue;
                    }
                    draws.push((*slot, page_ranges));
                    drawn_pages += 1;
                }
                CachedPage::Fallback { buffer, ranges, .. } => {
                    // The caller already dropped face groups the camera
                    // cannot see; here every remaining range is drawn.
                    let mut count = 0;
                    for &(_, range_count) in ranges.iter() {
                        count += u64::from(range_count);
                    }
                    if count == 0 {
                        continue;
                    }
                    fallbacks.push((buffer, *ranges));
                    visible_quads = visible_quads.saturating_add(count);
                    drawn_pages += 1;
                }
            }
        }

        // One bind for the arena, then one more for each fallback page.
        self.vertex_buffer_binds = u64::from(!draws.is_empty()) + fallbacks.len() as u64;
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
        if !fallbacks.is_empty() {
            let batches: Vec<backend::InstanceBatch<'_>> = fallbacks
                .iter()
                .map(|(buffer, ranges)| backend::InstanceBatch { buffer, ranges })
                .collect();
            backend::draw_instance_batches(
                device,
                queue,
                &self.targets.color_view,
                &self.targets.depth_view,
                &self.context.instance_pipeline,
                self.atlas.bind_group(options.texture_filter),
                &self.camera_bind_group,
                &batches,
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
            backend_used: crate::RenderBackend::Gpu,
            ..Default::default()
        })
    }

    fn prepare_pages(
        &mut self,
        camera: &Camera,
        options: &RenderOptions,
    ) -> Result<(usize, u64), RenderError> {
        let desired = self.desired_pages(camera, options);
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

        let mut loaded_this_frame = 0;
        for origin in &desired {
            if self.pages.contains_key(origin) {
                continue;
            }
            if loaded_this_frame >= self.pages_per_frame || self.pages.len() >= self.max_pages {
                break;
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

            // A page takes the arena when every drawable quad qualified and
            // the count fits one slot. `encode_page` routes the whole page
            // to the fallback otherwise, so the two paths are exclusive.
            let fits_slot = records.compact.len() <= SLOT_QUADS;
            let page = if fits_slot {
                let Some(slot) = self.free_slots.pop() else {
                    // No slot left: leave the page missing rather than
                    // evicting a page the camera still wants.
                    break;
                };
                let slot_bytes = slot_bytes();
                if self.bytes.saturating_add(slot_bytes) > self.max_bytes {
                    self.free_slots.push(slot);
                    continue;
                }
                let first = slot * SLOT_QUADS * COMPACT_QUAD_BYTES;
                self.context.queue.write_buffer(
                    &self.arena,
                    first as u64,
                    bytemuck::cast_slice(&records.compact),
                );
                self.bytes += slot_bytes;
                self.region_origins[slot] = [
                    (origin[0] - self.frame_origin[0]) as f32,
                    (origin[1] - self.frame_origin[1]) as f32,
                    (origin[2] - self.frame_origin[2]) as f32,
                    0.0,
                ];
                origins_dirty = true;
                CachedPage::Arena {
                    slot,
                    ranges: records.compact_ranges,
                }
            } else {
                let bytes =
                    records.fallback.len() as u64 * std::mem::size_of::<instance::GpuQuad>() as u64;
                if self.bytes.saturating_add(bytes) > self.max_bytes {
                    continue;
                }
                let buffer =
                    self.context
                        .device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("blockscope page fallback instances"),
                            contents: bytemuck::cast_slice(&records.fallback),
                            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        });
                self.bytes += bytes;
                CachedPage::Fallback {
                    buffer,
                    ranges: records.fallback_ranges,
                    bytes,
                }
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

        let missing = desired
            .iter()
            .filter(|origin| !self.pages.contains_key(*origin))
            .count() as u64;
        Ok((desired.len(), missing))
    }

    fn desired_pages(&self, camera: &Camera, options: &RenderOptions) -> Vec<[i32; 3]> {
        let target = options.camera_target.unwrap_or([
            (self.bounds.min[0] as f64 + self.bounds.max_exclusive[0] as f64) * 0.5,
            (self.bounds.min[1] as f64 + self.bounds.max_exclusive[1] as f64) * 0.5,
            (self.bounds.min[2] as f64 + self.bounds.max_exclusive[2] as f64) * 0.5,
        ]);
        let mut candidates: Vec<([i32; 3], f64)> = self
            .all_pages
            .iter()
            .filter(|origin| page_visible(**origin, camera, self.width, self.height))
            .map(|origin| {
                let center = [
                    origin[0] as f64 + 8.0,
                    origin[1] as f64 + 8.0,
                    origin[2] as f64 + 8.0,
                ];
                let dx = center[0] - target[0];
                let dy = center[1] - target[1];
                let dz = center[2] - target[2];
                (*origin, dx * dx + dy * dy + dz * dz)
            })
            .collect();
        candidates.sort_by(|left, right| {
            left.1
                .total_cmp(&right.1)
                .then_with(|| left.0.cmp(&right.0))
        });
        candidates.into_iter().map(|(origin, _)| origin).collect()
    }

    fn evict_page(&mut self, origin: [i32; 3]) {
        if let Some(page) = self.pages.remove(&origin) {
            match page {
                CachedPage::Arena { slot, .. } => {
                    self.bytes = self.bytes.saturating_sub(slot_bytes());
                    // Keep the free list lowest-first so slots pack.
                    let index = self.free_slots.partition_point(|free| *free < slot);
                    self.free_slots.insert(index, slot);
                }
                CachedPage::Fallback { bytes, .. } => {
                    self.bytes = self.bytes.saturating_sub(bytes);
                }
            }
            self.evicted_pages += 1;
        }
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

const fn slot_bytes() -> u64 {
    (SLOT_QUADS * COMPACT_QUAD_BYTES) as u64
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

fn page_visible(origin: [i32; 3], camera: &Camera, width: u32, height: u32) -> bool {
    let min = [
        origin[0] - PAGE_MARGIN,
        origin[1] - PAGE_MARGIN,
        origin[2] - PAGE_MARGIN,
    ];
    let max = [
        origin[0] + 16 + PAGE_MARGIN,
        origin[1] + 16 + PAGE_MARGIN,
        origin[2] + 16 + PAGE_MARGIN,
    ];
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for x in [min[0] as f64, max[0] as f64] {
        for y in [min[1] as f64, max[1] as f64] {
            for z in [min[2] as f64, max[2] as f64] {
                let point = camera.project([x, y, z]);
                min_x = min_x.min(point[0]);
                max_x = max_x.max(point[0]);
                min_y = min_y.min(point[1]);
                max_y = max_y.max(point[1]);
            }
        }
    }
    max_x >= 0.0 && min_x <= f64::from(width) && max_y >= 0.0 && min_y <= f64::from(height)
}

/// Encode one page as compact records grouped by face group. Records are
/// page-local (`region_origin` is the page origin) so the page can live in
/// any arena slot; the slot's region uniform carries the page origin.
///
/// If any quad does not qualify, or the compact count exceeds `slot_quads`,
/// every drawable quad of the page is re-encoded as a full `GpuQuad` in the
/// fallback instead, so a page is drawn through exactly one pipeline.
fn encode_page(
    page: &MeshPage,
    options: &RenderOptions,
    frame_origin: [i32; 3],
    slot_quads: usize,
) -> PageRecords {
    let mut groups: [Vec<compact::CompactQuad>; COMPACT_FACE_GROUPS] =
        std::array::from_fn(|_| Vec::new());
    let mut drawable = Vec::new();
    let mut all_qualify = true;

    for quad in &page.quads {
        if quad.layer == RenderLayer::Translucent {
            continue;
        }
        drawable.push(quad);
        if all_qualify {
            match compact::qualify(page, quad, page.origin, options) {
                Some(record) => groups[compact::face_group(record)].push(record),
                None => all_qualify = false,
            }
        }
    }
    if groups.iter().map(Vec::len).sum::<usize>() > slot_quads {
        all_qualify = false;
    }

    if !all_qualify {
        let page_offset = instance::page_offset(page.origin, frame_origin);
        let mut fallback_groups: [Vec<instance::GpuQuad>; instance::FACE_GROUP_COUNT] =
            std::array::from_fn(|_| Vec::new());
        for quad in drawable {
            let normal = page.quad_normal(quad);
            fallback_groups[instance::face_group_from_normal(normal)].push(instance::encode_quad(
                quad,
                page,
                normal,
                page_offset,
                options,
            ));
        }
        let mut fallback = Vec::new();
        let mut fallback_ranges = [(0u32, 0u32); instance::FACE_GROUP_COUNT];
        for (group, mut records) in fallback_groups.into_iter().enumerate() {
            let start = fallback.len() as u32;
            fallback.append(&mut records);
            fallback_ranges[group] = (start, fallback.len() as u32 - start);
        }
        return PageRecords {
            compact: Vec::new(),
            compact_ranges: [(0, 0); COMPACT_FACE_GROUPS],
            fallback,
            fallback_ranges,
        };
    }

    let mut compact = Vec::new();
    let mut compact_ranges = [(0u32, 0u32); COMPACT_FACE_GROUPS];
    for (group, mut records) in groups.into_iter().enumerate() {
        let start = compact.len() as u32;
        compact.append(&mut records);
        compact_ranges[group] = (start, compact.len() as u32 - start);
    }
    PageRecords {
        compact,
        compact_ranges,
        fallback: Vec::new(),
        fallback_ranges: [(0, 0); instance::FACE_GROUP_COUNT],
    }
}

#[cfg(test)]
mod tests {
    use super::{COMPACT_QUAD_BYTES, SLOT_QUADS, encode_page, slot_bytes};
    use crate::RenderOptions;
    use blockscope_mesh::{ColorBlockCatalog, MeshLimits, PageMesher};
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};

    /// A 16^3 checkerboard: every block shows three faces to air, which is
    /// the most quads any page of full cubes can have.
    fn checkerboard_page() -> blockscope_mesh::MeshPage {
        let mut values = Vec::with_capacity(16 * 16 * 16);
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    values.push(((x + y + z) % 2) as u32);
                }
            }
        }
        let scene = Scene::new(
            SceneMetadata {
                litematic_version: 7,
                minecraft_data_version: 3700,
                ..Default::default()
            },
            vec![Region {
                name: "main".to_string(),
                origin: [0, 0, 0],
                size: [16, 16, 16],
                data_version: 3700,
                palette: vec![
                    BlockStateKey::simple("minecraft:air"),
                    BlockStateKey::simple("minecraft:stone"),
                ],
                states: PackedIndices::from_values(1, &values).unwrap(),
                block_entities: Vec::new(),
                entities: Vec::new(),
                pending_block_tick_count: 0,
                pending_fluid_tick_count: 0,
            }],
            Vec::new(),
        )
        .unwrap();
        let catalog = ColorBlockCatalog::default();
        let limits = MeshLimits::default();
        let mut mesher = PageMesher::new(&scene, &catalog, &limits, Default::default()).unwrap();
        mesher.build_page([0, 0, 0]).unwrap()
    }

    #[test]
    fn slot_holds_the_worst_case_page_of_cubes() {
        // 3 * 16^3 faces at 32 bytes each; the arena is sized from this.
        assert_eq!(SLOT_QUADS, 12_288);
        assert_eq!(slot_bytes(), 12_288 * COMPACT_QUAD_BYTES as u64);
    }

    #[test]
    fn a_full_cap_page_takes_the_arena_without_fallback() {
        let page = checkerboard_page();
        let records = encode_page(&page, &RenderOptions::default(), [0, 0, 0], SLOT_QUADS);
        assert_eq!(records.compact.len(), SLOT_QUADS);
        assert!(records.fallback.is_empty());
    }

    #[test]
    fn a_page_over_the_cap_moves_every_quad_to_the_fallback() {
        // One quad short of the cap: the page cannot be split across the two
        // pipelines, so all of it goes to the fallback as full records.
        let page = checkerboard_page();
        let records = encode_page(&page, &RenderOptions::default(), [0, 0, 0], SLOT_QUADS - 1);
        assert!(records.compact.is_empty());
        assert_eq!(records.fallback.len(), SLOT_QUADS);
        // Fallback records are page-relative, so the count per group still
        // partitions the whole page.
        let total: u32 = records
            .fallback_ranges
            .iter()
            .map(|(_, count)| *count)
            .sum();
        assert_eq!(total as usize, SLOT_QUADS);
    }

    #[test]
    fn compact_ranges_are_contiguous_and_partition_the_records() {
        let page = checkerboard_page();
        let records = encode_page(&page, &RenderOptions::default(), [0, 0, 0], SLOT_QUADS);
        let mut expected_first = 0;
        for (first, count) in records.compact_ranges {
            assert_eq!(first, expected_first);
            expected_first += count;
        }
        assert_eq!(expected_first as usize, records.compact.len());
    }
}
