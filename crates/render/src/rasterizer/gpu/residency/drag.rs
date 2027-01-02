use blockscope_entity_mesh::PreparedSceneStream;
#[path = "coverage.rs"]
mod coverage;
#[path = "cubes.rs"]
mod cubes;
#[path = "details.rs"]
mod details;
#[path = "models.rs"]
mod models;
#[path = "navigation_pipeline.rs"]
mod pipeline;
pub(super) use pipeline::GridUpload;
#[cfg(windows)]
#[path = "pipeline_cache.rs"]
mod pipeline_cache;
#[path = "projection.rs"]
pub(super) mod projection;
#[path = "sheets.rs"]
mod sheets;
#[path = "skips.rs"]
mod skips;
#[path = "surface.rs"]
mod surface;
use super::super::camera_uniform_for_bounds_with_origin;
use super::*;

#[derive(Clone)]
pub(in super::super) enum NavigationPipeline {
    Compute(wgpu::ComputePipeline, Option<projection::Shaders>),
    Fragment(wgpu::RenderPipeline),
}

#[path = "layers.rs"]
pub(super) mod layers;
use layers::{APPLE_SILICON, Layers, group};

// Keep the immutable addresses between the two camera coefficient ranges.
// One queue write updates both ranges and the completion tag together.
struct FrameHeader {
    offset: u64,
    words: [u32; 63],
}

pub(super) struct UploadedGrid {
    cells: wgpu::Buffer,
    entry: Option<FrameHeader>,
    cell_size: u32,
    origin: [i32; 3],
    pipeline: NavigationPipeline,
    sparse: bool,
    details: bool,
    layers: Layers,
    projection_groups: u32,
}

pub(super) struct Preview {
    cells: wgpu::Buffer,
    entry: Option<FrameHeader>,
    cell_size: u32,
    // A detail upload can be centered on a panned camera.
    origin: [i32; 3],
    interior: bool,
    pub(super) active: bool,
    pub(super) loading: bool,
    pipeline: NavigationPipeline,
    sparse: bool,
    details: bool,
    clip_bounds: Bounds,
    layers: Layers,
    status: RayStatus,
    projection: Option<projection::Pass>,
    split_view: Option<(Camera, blockscope_material::TextureFilter, bool)>,
    linear: std::sync::OnceLock<Option<NavigationPipeline>>,
    inputs: wgpu::BindGroup,
}

struct RayStatus {
    flag: wgpu::Buffer,
    read: wgpu::Buffer,
    frame: u32,
}

impl PageResidencySession<'static> {
    /// After `enable_ram_geometry`, make navigation available immediately and
    /// prepare the full mesh concurrently. A false result leaves synchronous
    /// preparation to the caller. Request another draw when `wakeup` fires.
    pub fn start_drag_preview_background(
        &mut self,
        pending_bytes: u64,
        wakeup: impl Fn() + Send + 'static,
    ) -> Result<bool, RenderError> {
        if !self.prepare_drag_preview() {
            return Ok(false);
        }
        self.start_ram_geometry_background_with_wakeup(pending_bytes, wakeup)?;
        self.drag.as_mut().unwrap().loading = true;
        Ok(true)
    }
}

impl<'a> PageResidencySession<'a> {
    pub(in super::super) fn resize_navigation(
        &mut self,
        options: &RenderOptions,
    ) -> Result<(), RenderError> {
        let width = options.internal_width();
        let height = options.internal_height();
        let wboit = self.targets.wboit.is_some();
        let budget = Self::geometry_budget(
            &self.context,
            self.requested_bytes,
            width,
            height,
            wboit,
            self.atlas.bytes,
        )
        .map_err(|_| RenderError::navigation_budget())?;
        let limit = budget - budget / 4;
        let mut index_bytes = self.drag.as_ref().unwrap().index_bytes();
        if let Some(overview) = &self.overview {
            index_bytes += overview.index_bytes();
            if index_bytes > limit {
                index_bytes = overview.index_bytes();
                self.restore_overview();
            }
        }
        if index_bytes > limit {
            return Err(RenderError::navigation_budget());
        }
        let device = &self.context.device;
        let (stride, readback) = Self::frame_readback(device, width, height)?;
        let targets = targets::create_with_storage(
            &self.context,
            width,
            height,
            options.background,
            self.context.navigation_compute,
            wboit,
        )
        .map_err(GpuFailure::into_error)?;
        for preview in self.drag.iter_mut().chain(&mut self.overview) {
            preview.inputs = Preview::bind(
                device,
                &preview.pipeline,
                &preview.cells,
                &targets.color_view,
                &preview.status,
                preview.projection.as_ref(),
            );
        }
        self.targets = targets;
        self.max_bytes = budget - index_bytes;
        self.width = width;
        self.height = height;
        self.row_stride = stride;
        self.readback_buffer = readback;
        self.base_options.width = options.width;
        self.base_options.height = options.height;
        Ok(())
    }

    /// Create a viewer session. Device setup may overlap CPU grid encoding.
    /// `ray_navigation_active` reports whether this scene fits. On fallback,
    /// prepare pages as with `new` before displaying a complete frame.
    #[allow(clippy::too_many_arguments)]
    pub fn new_navigation(
        mesher: PageMesher<'a>,
        scene: &'a Scene,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
        max_pages: usize,
        max_bytes: u64,
        pages_per_frame: usize,
    ) -> Result<Self, RenderError> {
        options.validate()?;
        if blockscope_entity_mesh::has_supplemental_geometry(scene, Default::default()) {
            return Err(RenderError::unavailable(
                "entities or block-entity details require NavigationScene with the material source",
            ));
        }
        Self::navigation(
            mesher,
            scene,
            options,
            textures,
            max_pages,
            max_bytes,
            pages_per_frame,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::rasterizer::gpu) fn navigation(
        mesher: PageMesher<'a>,
        scene: &'a Scene,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
        max_pages: usize,
        max_bytes: u64,
        pages_per_frame: usize,
        extra: Option<(&PreparedSceneStream<'_>, Option<clusters::Clusters>)>,
    ) -> Result<Self, RenderError> {
        let camera = Camera::new(&scene.bounds, options)?;
        let (_, origin) = super::super::camera_uniform(scene, &camera)?;
        // Join only the selected shader, after allocation and atlas upload.
        // A speculative sheet compilation must not delay the fallback path.
        if extra.is_none() && layers::stacked(scene) {
            let _ = std::thread::Builder::new().spawn(Self::navigation_warmup(scene));
        }
        let limit = overview::index_limit(options, max_bytes, extra.is_none());
        let mut grid = grid::encode(
            grid::Source::Pages(&mesher),
            scene,
            origin,
            options,
            limit,
            extra.as_ref().map(|(stream, _)| stream.suppressed_blocks()),
        )
        .map(|grid| GridUpload::new(grid, extra.is_some(), options.threads, limit));
        let extra = extra.map(|(stream, clusters)| {
            let plan = clusters.and_then(|clusters| {
                grid.as_mut()?
                    .prepare_clusters(clusters, scene, origin, options, limit)
            });
            (stream, plan)
        });
        let mut session = Self::allocate(
            Some(mesher),
            scene,
            options,
            textures,
            max_pages,
            max_bytes,
            pages_per_frame,
            extra.is_none(),
        )?;
        let supplemental = extra.is_some();
        let mut clip_bounds = scene.bounds;
        if let Some((extra, plan)) = extra {
            let grid = grid.as_mut().ok_or_else(|| {
                RenderError::unavailable("full block grid required for supplemental geometry")
            })?;
            clip_bounds = grid.append_details(&session, extra, origin, options, plan)?;
        }
        let full = grid.is_some_and(|grid| session.install_grid(grid));
        if !full && supplemental {
            return Err(RenderError::unavailable(
                "cannot upload combined navigation index",
            ));
        }
        if full {
            session.drag.as_mut().unwrap().clip_bounds = clip_bounds;
        }
        if full
            || overview::build(&session, textures, None)
                .is_some_and(|data| session.install_overview(data))
        {
            session.set_drag_preview(true);
        }
        Ok(session)
    }

    /// Whether no-readback draws and presentation use the full voxel index.
    pub fn ray_navigation_active(&self) -> bool {
        self.drag.as_ref().is_some_and(|p| p.active)
    }

    /// World blocks per cell: 1 for model tracing, larger for a bounded
    /// occupancy overview, `None` for the original page renderer.
    pub fn navigation_cell_size(&self) -> Option<u32> {
        self.drag.as_ref().filter(|p| p.active).map(|p| p.cell_size)
    }

    /// Keep one ray renderer for both moving and stationary interactive
    /// frames. Call before the first draw. No host mesh cache is required.
    /// False means the adapter or scene requires the existing page renderer.
    pub fn enable_ray_navigation(&mut self) -> bool {
        if !self.prepare_drag_preview() {
            return false;
        }
        self.set_drag_preview(true);
        true
    }

    /// Optional textured navigation preview with model and fluid tracing. Call after
    /// session creation and before preparing pages. Returns false if the
    /// whole scene cannot fit, leaving the normal renderer in use.
    pub fn prepare_drag_preview(&mut self) -> bool {
        if blockscope_entity_mesh::has_supplemental_geometry(self.scene, Default::default()) {
            return false;
        }
        if self.drag.is_some() {
            return true;
        }
        if self.prepared_ram_pages().0 != 0 || self.page_cull.is_some() {
            return false;
        }
        let Some(mesher) = &self.mesher.0 else {
            return false;
        };
        let Some(grid) = grid::encode(
            grid::Source::Pages(mesher),
            self.scene,
            self.frame_origin,
            &self.base_options,
            self.max_bytes,
            None,
        ) else {
            return false;
        };
        self.install_grid(GridUpload::new(
            grid,
            false,
            self.base_options.threads,
            self.max_bytes,
        ))
    }

    pub(super) fn install_overview(&mut self, data: Vec<u32>) -> bool {
        self.install_grid(GridUpload::new(
            (data, false),
            false,
            self.base_options.threads,
            self.max_bytes,
        ))
    }

    fn install_grid(&mut self, grid: GridUpload) -> bool {
        let Some(index) = UploadedGrid::upload(
            &self.context,
            self.max_bytes,
            grid,
            self.frame_origin,
            Some(&self.atlas),
        ) else {
            return false;
        };
        self.max_bytes -= index.index_bytes();
        self.drag = Some(Preview::new(self, index));
        true
    }

    /// Enable only during motion. On release, disable and request a redraw
    /// for the full mesh. This affects presentation and no-readback frames
    /// only; render_frame and still refinement always use the mesh.
    pub fn set_drag_preview(&mut self, active: bool) {
        if let Some(preview) = &mut self.drag {
            preview.active = active;
        }
    }

    pub(in super::super) fn set_interior(&mut self, enabled: bool) {
        for preview in self.drag.iter_mut().chain(&mut self.overview) {
            preview.interior = enabled && !preview.details;
        }
    }

    pub(in super::super) fn has_overview(&self) -> bool {
        self.overview.is_some()
    }

    pub(in super::super) fn install_detail(&mut self, detail: FocusedGrid<'a>) -> bool {
        if !std::ptr::eq(self.scene, detail.scene) || self.base_options.lighting != detail.lighting
        {
            return false;
        }
        let bytes = detail.grid.index_bytes();
        if bytes > self.max_bytes - self.max_bytes / 4 {
            return false;
        }
        let mut next = Preview::new(self, detail.grid);
        next.active = true;
        next.interior = self.drag.as_ref().unwrap().interior;
        self.max_bytes -= bytes;
        self.overview = self.drag.replace(next);
        true
    }

    pub(in super::super) fn restore_overview(&mut self) {
        if let Some(overview) = self.overview.take() {
            self.max_bytes += self.drag.replace(overview).unwrap().index_bytes();
        }
    }

    pub(super) fn draw_preview(
        &mut self,
        options: &RenderOptions,
    ) -> Result<RenderStatistics, RenderError> {
        match self.draw_rays(options, 0..self.height) {
            Err(e)
                if e.code == crate::RenderErrorCode::NavigationBudgetExceeded
                    && self.has_overview() =>
            {
                self.restore_overview();
                self.draw_rays(options, 0..self.height)
            }
            result => result,
        }
    }

    fn draw_rays(
        &mut self,
        options: &RenderOptions,
        rows: std::ops::Range<u32>,
    ) -> Result<RenderStatistics, RenderError> {
        let start = Instant::now();
        let camera = self.frame_camera(options)?;
        let preview = self.drag.as_mut().unwrap();
        if rows == (0..self.height)
            && let Some((last, filter, interior)) = &preview.split_view
            && last == &camera
            && *filter == options.texture_filter
            && *interior == preview.interior
        {
            return self.draw_bands(options, rows, start);
        }
        let cells = &preview.cells;
        let status = &mut preview.status;
        if let Some(header) = &mut preview.entry {
            let planes = grid::entry_planes(&camera, self.bounds, self.width, self.height);
            header.words[..45].copy_from_slice(planes.as_flattened());
            if preview.details {
                header.words[48..61].copy_from_slice(&details::intercept(
                    &camera,
                    preview.origin,
                    self.width,
                    self.height,
                ));
            }
            // A successful Metal poll can still have stale readback.
            status.frame = (status.frame + 1) & 31;
            header.words[62] = status.frame;
            self.context.queue.write_buffer(
                cells,
                header.offset,
                bytemuck::cast_slice(&header.words),
            );
        }
        let view = camera;
        let mut camera =
            camera_uniform_for_bounds_with_origin(&self.bounds, &view, preview.origin)?;
        camera.center[3] = if preview.interior { 0. } else { -1e30 };
        // Keep bilinear taps out of the nearest-only shader. Both pipelines
        // have the same explicit layouts and read the current atlas binding.
        let pipeline = if options.texture_filter == blockscope_material::TextureFilter::Linear
            && preview.cell_size == 1
        {
            preview
                .linear
                .get_or_init(|| {
                    Preview::compile(
                        &self.context,
                        preview.sparse,
                        preview.details,
                        false,
                        false,
                        matches!(preview.pipeline, NavigationPipeline::Compute(..)),
                        preview.layers,
                    )
                })
                .as_ref()
                .ok_or_else(|| RenderError::gpu("linear navigation pipeline unavailable"))?
        } else {
            &preview.pipeline
        };
        // Two unused camera components carry the clear colour losslessly
        // for the storage target, which has no fixed-function blend unit.
        if let crate::Background::Solid(color) = options.background {
            camera.up[3] = f32::from(u16::from_le_bytes([color.r, color.g]));
            camera.forward[3] = f32::from(u16::from_le_bytes([color.b, color.a]));
        }
        let device = &self.context.device;
        let queue = &self.context.queue;
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut extent = [self.width, rows.end - rows.start];
        // Rays do not use the depth range. Carry the dispatch offset there
        // so every band uses the same absolute pixel coordinates.
        camera.size[2..].copy_from_slice(&[0., rows.start as f32]);
        if rows == (0..self.height)
            && matches!(pipeline, NavigationPipeline::Compute(..))
            && let Some((offset, size)) = coverage::clip(
                &camera,
                preview.clip_bounds,
                preview.origin,
                preview.cell_size,
                preview.details,
                preview.layers.tiled(),
            )
        {
            camera.size[2..].copy_from_slice(&offset.map(|x| x as f32));
            extent = size;
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(backend::clear_color(options.background)),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));
        encoder.clear_buffer(&status.flag, 0, None);
        match pipeline {
            NavigationPipeline::Compute(pipeline, shaders) => {
                let [x, y] = group(preview.layers);
                let full = [extent[0].div_ceil(x), extent[1].div_ceil(y), 1];
                if let Some(projection) = &preview.projection {
                    projection.encode(&mut encoder, full[0] * x);
                }
                let dispatch = |encoder: &mut wgpu::CommandEncoder,
                                p: &wgpu::ComputePipeline,
                                args: Option<&wgpu::Buffer>,
                                split: Option<&surface::Split>| {
                    let mut pass = encoder.begin_compute_pass(&Default::default());
                    pass.set_bind_group(0, self.atlas.bind_group(options.texture_filter), &[]);
                    pass.set_bind_group(1, &self.camera_bind_group, &[]);
                    pass.set_bind_group(2, &preview.inputs, &[]);
                    if let Some(split) = split {
                        return split.encode(&mut pass, p, full);
                    }
                    pass.set_pipeline(p);
                    if let Some(buffer) = args {
                        pass.dispatch_workgroups_indirect(buffer, 0);
                    } else {
                        pass.dispatch_workgroups(full[0], full[1], 1);
                    }
                };
                let split = shaders.as_ref().and_then(|s| s.split.as_ref());
                if let Some(ordered) = shaders.as_ref().and_then(|s| s.ordered.as_ref()) {
                    dispatch(&mut encoder, ordered, None, split);
                    let args =
                        preview
                            .projection
                            .as_ref()
                            .unwrap()
                            .size_replay(&mut encoder, queue, full);
                    dispatch(&mut encoder, pipeline, args, None);
                } else {
                    dispatch(&mut encoder, pipeline, None, split);
                }
            }
            NavigationPipeline::Fragment(pipeline) => {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("block navigation"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.targets.color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: if rows.start == 0 {
                                wgpu::LoadOp::Clear(backend::clear_color(options.background))
                            } else {
                                wgpu::LoadOp::Load
                            },
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, self.atlas.bind_group(options.texture_filter), &[]);
                pass.set_bind_group(1, &self.camera_bind_group, &[]);
                pass.set_bind_group(2, &preview.inputs, &[]);
                pass.set_scissor_rect(0, rows.start, self.width, extent[1]);
                pass.draw(0..3, 0..1);
            }
        }
        encoder.copy_buffer_to_buffer(&status.flag, 0, &status.read, 0, 4);
        let submitted = queue
            .submit(Some(encoder.finish()))
            .ok_or_else(|| RenderError::gpu("navigation submission failed"))?;
        let flags = backend::map_readback_after(
            device,
            &status.read,
            4,
            Some(submitted),
            Some(std::time::Duration::from_secs(5)),
            |bytes| u32::from_le_bytes(bytes.try_into().unwrap()),
        )
        .map_err(GpuFailure::into_error)?;
        if flags & 2 != 0 {
            if flags & 0x7ff_fffc < 0x400_0000 {
                return Err(RenderError::new(
                    crate::RenderErrorCode::NavigationBudgetExceeded,
                    "navigation ray budget exceeded",
                ));
            }
            if std::env::var_os("BLOCKSCOPE_RESIDENCY_TRACE").is_some() {
                eprintln!(
                    "navigation frame split: {} rows exceeded budget",
                    rows.len()
                );
            }
            if rows == (0..self.height) {
                preview.split_view = Some((view, options.texture_filter, preview.interior));
            }
            return self.draw_bands(options, rows, start);
        }
        if flags & 1 == 0 || flags >> 27 != status.frame {
            return Err(RenderError::gpu(format!(
                "navigation GPU did not complete frame {}",
                status.frame
            )));
        }
        if let Some(message) = backend::take_error(&self.context.errors) {
            atlas::clear_cache();
            return Err(RenderError::gpu(format!(
                "GPU drag preview failed: {message}"
            )));
        }
        let pages = self.drawable.len() as u64;
        Ok(RenderStatistics {
            #[cfg(test)]
            pixels_tested: u64::from((flags >> 2) & 0x1ff_ffff),
            width: options.width,
            height: options.height,
            supersample: options.supersample,
            internal_width: self.width,
            internal_height: self.height,
            backend_used: crate::RenderBackend::Gpu,
            pages_total: pages,
            pages_drawn: pages,
            total_regions: pages,
            drawn_regions: pages,
            resident_pages: self.pages.len() as u64,
            loaded_pages: self.loaded_pages,
            evicted_pages: self.evicted_pages,
            ram_geometry_bytes: self.ram.as_ref().map_or(0, |r| r.total_bytes()),
            ram_geometry_pages: self.prepared_ram_pages().0 as u64,
            gpu: crate::GpuStageTimings {
                total_us: elapsed_us(start),
                ..Default::default()
            },
            ..Default::default()
        })
    }

    fn draw_bands(
        &mut self,
        options: &RenderOptions,
        rows: std::ops::Range<u32>,
        start: Instant,
    ) -> Result<RenderStatistics, RenderError> {
        let step = group(self.drag.as_ref().unwrap().layers)[1];
        let band = (rows.end - rows.start)
            .div_ceil(2)
            .next_multiple_of(step)
            .min(128);
        if band >= rows.end - rows.start {
            return Err(RenderError::navigation_budget());
        }
        let next = rows.start + band;
        let mut stats = self.draw_rays(options, rows.start..next)?;
        for y in (next..rows.end).step_by(band as usize) {
            stats = self.draw_rays(options, y..(y + band).min(rows.end))?;
        }
        stats.gpu.total_us = elapsed_us(start);
        Ok(stats)
    }
}

impl UploadedGrid {
    pub(super) fn upload(
        context: &backend::GpuContext,
        available: u64,
        mut grid: GridUpload,
        origin: [i32; 3],
        atlas: Option<&atlas::CachedAtlas>,
    ) -> Option<Self> {
        let device = &context.device;
        let limit = (available - available / 4)
            .min(device.limits().max_storage_buffer_binding_size)
            .min(device.limits().max_buffer_size);
        let (layers, pipeline, projection_groups, cells) =
            if let Some((mode, pipeline, cells)) = grid.clustered.take() {
                let groups = if mode.tiled() {
                    grid.data[grid.header + 61].div_ceil(128)
                } else {
                    0
                };
                (mode, pipeline, groups, cells)
            } else {
                grid.select_pipeline(context, limit, atlas)?
            };
        let GridUpload {
            data,
            sparse,
            details,
            header,
            ..
        } = grid;
        let overview = data[7] == 0;
        let bytes = cells.size();
        let cell_size = if overview {
            f32::from_bits(data[3]) as u32
        } else {
            1
        };
        if std::env::var_os("BLOCKSCOPE_RESIDENCY_TRACE").is_some() {
            eprintln!(
                "navigation index={bytes} layers={layers:?} projection_groups={projection_groups}"
            );
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};
                if let Some(device) = MTLCreateSystemDefaultDevice() {
                    eprintln!("Metal allocated bytes={}", device.currentAllocatedSize());
                }
            }
        }
        Some(Self {
            cells,
            entry: (!overview).then(|| FrameHeader {
                offset: 4 * header as u64,
                words: data[header..header + 63].try_into().unwrap(),
            }),
            cell_size,
            origin,
            pipeline,
            sparse,
            details,
            layers,
            projection_groups,
        })
    }
}

impl Preview {
    fn new(session: &PageResidencySession<'_>, index: UploadedGrid) -> Self {
        let device = &session.context.device;
        let UploadedGrid {
            cells,
            entry,
            cell_size,
            origin,
            pipeline,
            sparse,
            details,
            layers,
            projection_groups,
        } = index;
        let projection = projection::Pass::new(
            device,
            &pipeline,
            &cells,
            &session.camera_buffer,
            projection_groups,
        );
        let status = RayStatus {
            flag: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ray budget"),
                size: 4,
                mapped_at_creation: false,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
            }),
            read: backend::create_readback_buffer(device, 4),
            frame: 0,
        };
        let inputs = Self::bind(
            device,
            &pipeline,
            &cells,
            &session.targets.color_view,
            &status,
            projection.as_ref(),
        );
        Self {
            cells,
            entry,
            cell_size,
            origin,
            interior: false,
            active: false,
            loading: false,
            pipeline,
            sparse,
            details,
            clip_bounds: session.bounds,
            layers,
            status,
            projection,
            split_view: None,
            linear: std::sync::OnceLock::new(),
            inputs,
        }
    }

    fn index_bytes(&self) -> u64 {
        self.cells.size() + self.projection.as_ref().map_or(0, projection::Pass::bytes)
    }
}
