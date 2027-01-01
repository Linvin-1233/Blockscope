use blockscope_entity_mesh::PreparedSceneStream;
#[path = "coverage.rs"]
mod coverage;
#[path = "details.rs"]
mod details;
#[path = "navigation_pipeline.rs"]
mod pipeline;
use super::super::camera_uniform_for_bounds_with_origin;
use super::*;

#[derive(Clone)]
pub(in super::super) enum NavigationPipeline {
    Compute(wgpu::ComputePipeline),
    Fragment(wgpu::RenderPipeline),
}

// Keep dispatch dimensions and WGSL specialization in sync.
const APPLE_SILICON: bool = cfg!(all(target_vendor = "apple", target_arch = "aarch64"));
fn group(mode: Layers) -> [u32; 2] {
    if matches!(mode, Layers::Mixed | Layers::OpaqueDetails) && APPLE_SILICON {
        [8, 16]
    } else if matches!(mode, Layers::Mixed | Layers::Stacked) && !APPLE_SILICON {
        [8, 4]
    } else if !APPLE_SILICON {
        [8, 8]
    } else {
        [4, 16]
    }
}

#[path = "layers.rs"]
pub(super) mod layers;
use layers::Layers;

pub(super) struct UploadedGrid {
    cells: wgpu::Buffer,
    entry: Option<u64>,
    cell_size: u32,
    origin: [i32; 3],
    pipeline: NavigationPipeline,
    sparse: bool,
    details: bool,
    layers: Layers,
}

pub(super) struct Preview {
    clip_bounds: Bounds,
    cells: wgpu::Buffer,
    entry: Option<u64>,
    cell_size: u32,
    // A detail upload can be centered on a panned camera.
    origin: [i32; 3],
    interior: bool,
    pub(super) active: bool,
    pub(super) loading: bool,
    pipeline: NavigationPipeline,
    sparse: bool,
    details: bool,
    layers: Layers,
    status: RayStatus,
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
        let mut index_bytes = self.drag.as_ref().unwrap().cells.size();
        if let Some(overview) = &self.overview {
            index_bytes += overview.cells.size();
            if index_bytes > limit {
                index_bytes = overview.cells.size();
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
        extra: Option<&PreparedSceneStream<'_>>,
    ) -> Result<Self, RenderError> {
        let camera = Camera::new(&scene.bounds, options)?;
        let (_, origin) = super::super::camera_uniform(scene, &camera)?;
        let mut grid = std::thread::scope(|scope| {
            if extra.is_none() {
                let _ = std::thread::Builder::new()
                    .spawn_scoped(scope, || Self::warm_up_navigation(scene));
            }
            grid::encode(
                grid::Source::Pages(&mesher),
                scene,
                origin,
                options,
                overview::index_limit(options, max_bytes, extra.is_none()),
                extra.map(PreparedSceneStream::suppressed_blocks),
            )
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
        let mut clip_bounds = scene.bounds;
        if let Some(extra) = extra {
            let (words, sparse) = grid.as_mut().ok_or_else(|| {
                RenderError::unavailable("full block grid required for supplemental geometry")
            })?;
            let budget = session.max_bytes - session.max_bytes / 4;
            clip_bounds = details::append(words, *sparse, extra, origin, options, budget)?;
        }
        let full = grid.is_some_and(|grid| session.install_grid(grid, extra.is_some()));
        if !full && extra.is_some() {
            return Err(RenderError::unavailable(
                "cannot upload combined navigation index",
            ));
        }
        if full {
            session.drag.as_mut().unwrap().clip_bounds = clip_bounds;
        }
        if full
            || overview::build(&session, textures, None)
                .is_some_and(|data| session.install_grid((data, false), false))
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

    /// Start only the shared device until the scene can predict the shader layout.
    pub fn warm_up_device() -> Result<(), RenderError> {
        backend::shared_context()
            .map(drop)
            .map_err(GpuFailure::into_error)
    }

    /// Call on a worker while decoding the scene to overlap device setup.
    pub fn warm_up_gpu() -> Result<(), RenderError> {
        let context = backend::shared_context().map_err(GpuFailure::into_error)?;
        let _ = Preview::pipeline(&context, false, false, false, Layers::Dense);
        Ok(())
    }

    /// Compile the likely shader early; the encoded grid makes the final selection.
    pub fn warm_up_navigation(scene: &Scene) -> Result<(), RenderError> {
        Self::navigation_warmup(scene)()
    }

    /// The job owns only the predicted layout, so preparation can continue
    /// through material resolution and grid encoding while the driver compiles.
    pub fn navigation_warmup(scene: &Scene) -> impl FnOnce() -> Result<(), RenderError> + use<> {
        let details = blockscope_entity_mesh::has_supplemental_geometry(scene, Default::default());
        let sparse = grid::needs_tiles(scene.bounds.size(), u64::MAX);
        let stacked = !details && !sparse && layers::stacked(scene);
        move || {
            let context = backend::shared_context().map_err(GpuFailure::into_error)?;
            // Indexing determines whether translucent geometry needs sample
            // ordering. Warm both possible layouts while materials resolve.
            let (primary, alternate) = if details {
                (Layers::OpaqueDetails, Some(Layers::Mixed))
            } else {
                (
                    Layers::blocks(sparse, stacked),
                    (!stacked).then_some(Layers::Oversized),
                )
            };
            let warm = |mode| Preview::pipeline(&context, sparse, details, false, mode);
            std::thread::scope(|scope| {
                if let Some(mode) = alternate {
                    let _ = std::thread::Builder::new().spawn_scoped(scope, move || warm(mode));
                }
                warm(primary);
            });
            Ok(())
        }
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
        self.install_grid(grid, false)
    }

    pub(super) fn install_grid(&mut self, grid: (Vec<u32>, bool), details: bool) -> bool {
        let Some(index) = UploadedGrid::upload(
            &self.context,
            self.max_bytes,
            grid,
            details,
            self.frame_origin,
        ) else {
            return false;
        };
        self.max_bytes -= index.cells.size();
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
        let bytes = detail.grid.cells.size();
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
            self.max_bytes += self.drag.replace(overview).unwrap().cells.size();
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
        if let Some(address) = preview.entry {
            let coefficients = grid::entry_planes(&camera, self.bounds, self.width, self.height);
            self.context
                .queue
                .write_buffer(cells, address, bytemuck::cast_slice(&coefficients));
            if preview.details {
                let coefficients =
                    details::intercept(&camera, preview.origin, self.width, self.height);
                self.context.queue.write_buffer(
                    cells,
                    address + 48 * 4,
                    bytemuck::cast_slice(&coefficients),
                );
            }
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
                        matches!(preview.pipeline, NavigationPipeline::Compute(_)),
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
            && matches!(pipeline, NavigationPipeline::Compute(_))
            && let Some((offset, size)) = coverage::clip(
                &camera,
                preview.clip_bounds,
                preview.origin,
                preview.cell_size,
                preview.details,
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
        let status = &mut preview.status;
        if let Some(address) = preview.entry {
            // A failed Metal command buffer can leave a successful poll and
            // stale readback. Require this frame's tag from the shader.
            status.frame = (status.frame + 1) & 31;
            queue.write_buffer(cells, address + 62 * 4, bytemuck::bytes_of(&status.frame));
        }
        encoder.clear_buffer(&status.flag, 0, None);
        match pipeline {
            NavigationPipeline::Compute(pipeline) => {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, self.atlas.bind_group(options.texture_filter), &[]);
                pass.set_bind_group(1, &self.camera_bind_group, &[]);
                pass.set_bind_group(2, &preview.inputs, &[]);
                pass.dispatch_workgroups(
                    extent[0].div_ceil(group(preview.layers)[0]),
                    extent[1].div_ceil(group(preview.layers)[1]),
                    1,
                );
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
        (data, sparse): (Vec<u32>, bool),
        details: bool,
        origin: [i32; 3],
    ) -> Option<Self> {
        let device = &context.device;
        let limits = device.limits();
        let bytes = data.len() as u64 * 4;
        let overview = data[7] == 0;
        let cell_size = if overview {
            f32::from_bits(data[3]) as u32
        } else {
            1
        };
        if bytes > available - available / 4
            || bytes > limits.max_storage_buffer_binding_size
            || bytes > limits.max_buffer_size
        {
            return None;
        }
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let cells = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("navigation voxels"),
            size: bytes,
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        if pollster::block_on(memory.pop()).is_some() {
            return None;
        }
        // A mapped-at-creation buffer can require a second allocation as
        // large as the whole index. Bound staging even for giant schematics.
        const WINDOW: usize = if APPLE_SILICON { 4 << 20 } else { 64 << 20 };
        for (i, chunk) in bytemuck::cast_slice(&data).chunks(WINDOW).enumerate() {
            let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            context
                .queue
                .write_buffer(&cells, (i * WINDOW) as u64, chunk);
            if pollster::block_on(memory.pop()).is_some() {
                return None;
            }
            if (i + 1) * WINDOW < bytes as usize {
                context.queue.submit([])?;
                device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
            }
        }
        let header = data[7] as usize + 9 + if sparse { 65536 } else { 0 };
        let layers = Layers::select(&data, header, sparse, details);
        let pipeline = Preview::pipeline(context, sparse, details, overview, layers)?;
        if std::env::var_os("BLOCKSCOPE_RESIDENCY_TRACE").is_some() {
            eprintln!("navigation index={bytes} layout={layers:?} sparse={sparse}");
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
            entry: (!overview).then_some(4 * header as u64),
            cell_size,
            origin,
            pipeline,
            sparse,
            details,
            layers,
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
        } = index;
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
        );
        Self {
            clip_bounds: session.bounds,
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
            layers,
            status,
            split_view: None,
            linear: std::sync::OnceLock::new(),
            inputs,
        }
    }

    fn bind(
        device: &wgpu::Device,
        pipeline: &NavigationPipeline,
        cells: &wgpu::Buffer,
        view: &wgpu::TextureView,
        status: &RayStatus,
    ) -> wgpu::BindGroup {
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: cells.as_entire_binding(),
        }];
        let grid = match pipeline {
            NavigationPipeline::Fragment(p) => p.get_bind_group_layout(2),
            NavigationPipeline::Compute(p) => {
                entries.push(wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                });
                p.get_bind_group_layout(2)
            }
        };
        entries.push(wgpu::BindGroupEntry {
            binding: 2,
            resource: status.flag.as_entire_binding(),
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("navigation"),
            layout: &grid,
            entries: &entries,
        })
    }
}
