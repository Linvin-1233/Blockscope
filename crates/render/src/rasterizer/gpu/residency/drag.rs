use blockscope_entity_mesh::PreparedSceneStream;
#[path = "details.rs"]
mod details;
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
    if !APPLE_SILICON {
        [8, 8]
    } else if mode != Layers::Entities {
        [4, 16]
    } else {
        [8, 4]
    }
}

#[path = "layers.rs"]
pub(super) mod layers;
use layers::Layers;

pub(super) struct Preview {
    cells: wgpu::Buffer,
    entry: Option<u64>,
    cell_size: u32,
    pub(super) active: bool,
    pub(super) loading: bool,
    pipeline: NavigationPipeline,
    sparse: bool,
    details: bool,
    layers: Layers,
    status: RayStatus,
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
        )?;
        let index_bytes = self.drag.as_ref().unwrap().cells.size();
        if index_bytes > budget - budget / 4 {
            return Err(RenderError::unavailable(
                "navigation index exceeds resized GPU budget",
            ));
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
        let preview = self.drag.as_mut().unwrap();
        preview.inputs = Preview::bind(
            device,
            &preview.pipeline,
            &preview.cells,
            &targets.color_view,
            &preview.status,
        );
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
                &mesher,
                scene,
                origin,
                options,
                overview::index_limit(options, max_bytes),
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
        if let Some(extra) = extra {
            let (words, sparse) = grid.as_mut().ok_or_else(|| {
                RenderError::unavailable("full block grid required for supplemental geometry")
            })?;
            let budget = session.max_bytes - session.max_bytes / 4;
            details::append(words, *sparse, extra, origin, options, budget)?;
        }
        let full = grid.is_some_and(|grid| session.install_grid(grid, extra.is_some()));
        if !full && extra.is_some() {
            return Err(RenderError::unavailable(
                "cannot upload combined navigation index",
            ));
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

    /// Call on a worker while decoding the scene to overlap device setup.
    pub fn warm_up_gpu() -> Result<(), RenderError> {
        let context = backend::shared_context().map_err(GpuFailure::into_error)?;
        let _ = Preview::pipeline(&context, false, false, false, Layers::Short);
        Ok(())
    }

    /// Compile the likely shader early; the encoded grid makes the final selection.
    pub fn warm_up_navigation(scene: &Scene) -> Result<(), RenderError> {
        let context = backend::shared_context().map_err(GpuFailure::into_error)?;
        let details = blockscope_entity_mesh::has_supplemental_geometry(scene, Default::default());
        if let Some(mode) = Layers::predict(scene, details) {
            let _ = Preview::pipeline(&context, false, details, false, mode);
        }
        Ok(())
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
            mesher,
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
        let Some((preview, bytes)) = Preview::upload(self, grid, details) else {
            return false;
        };
        self.max_bytes -= bytes;
        self.drag = Some(preview);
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

    pub(super) fn draw_preview(
        &mut self,
        options: &RenderOptions,
    ) -> Result<RenderStatistics, RenderError> {
        let start = Instant::now();
        let camera = self.frame_camera(options)?;
        let preview = self.drag.as_mut().unwrap();
        let cells = &preview.cells;
        if let Some(address) = preview.entry {
            let coefficients = grid::entry_planes(&camera, self.bounds, self.width, self.height);
            self.context
                .queue
                .write_buffer(cells, address, bytemuck::cast_slice(&coefficients));
            if preview.details {
                let coefficients =
                    details::intercept(&camera, self.frame_origin, self.width, self.height);
                self.context.queue.write_buffer(
                    cells,
                    address + 48 * 4,
                    bytemuck::cast_slice(&coefficients),
                );
            }
        }
        let mut camera =
            camera_uniform_for_bounds_with_origin(&self.bounds, &camera, self.frame_origin)?;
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
        queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));
        let mut encoder = device.create_command_encoder(&Default::default());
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
                    self.width.div_ceil(group(preview.layers)[0]),
                    self.height.div_ceil(group(preview.layers)[1]),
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
                            load: wgpu::LoadOp::Clear(backend::clear_color(options.background)),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, self.atlas.bind_group(options.texture_filter), &[]);
                pass.set_bind_group(1, &self.camera_bind_group, &[]);
                pass.set_bind_group(2, &preview.inputs, &[]);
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
            return Err(RenderError::gpu(if flags & 0x7ff_fffc >= 0x400_0000 {
                "navigation frame budget exceeded"
            } else {
                "navigation ray budget exceeded"
            }));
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
}

impl Preview {
    fn upload(
        session: &PageResidencySession<'_>,
        (data, sparse): (Vec<u32>, bool),
        details: bool,
    ) -> Option<(Self, u64)> {
        let device = &session.context.device;
        let limits = device.limits();
        let bytes = data.len() as u64 * 4;
        let overview = data[7] == 0;
        let cell_size = if overview {
            f32::from_bits(data[3]) as u32
        } else {
            1
        };
        if bytes > session.max_bytes - session.max_bytes / 4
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
        const WINDOW: usize = 64 << 20;
        for (i, chunk) in bytemuck::cast_slice(&data).chunks(WINDOW).enumerate() {
            let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            session
                .context
                .queue
                .write_buffer(&cells, (i * WINDOW) as u64, chunk);
            if pollster::block_on(memory.pop()).is_some() {
                return None;
            }
            if (i + 1) * WINDOW < bytes as usize {
                session.context.queue.submit([]);
                session.wait_for_gpu().ok()?;
            }
        }
        let header = data[7] as usize + 9 + if sparse { 65536 } else { 0 };
        let layers = Layers::select(&data, header, sparse, details);
        let deep = layers.deep();
        if std::env::var_os("BLOCKSCOPE_RESIDENCY_TRACE").is_some() {
            eprintln!("navigation index={bytes} deep={deep}");
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};
                if let Some(device) = MTLCreateSystemDefaultDevice() {
                    eprintln!("Metal allocated bytes={}", device.currentAllocatedSize());
                }
            }
        }
        let pipeline = Self::pipeline(&session.context, sparse, details, overview, layers)?;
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
        Some((
            Self {
                cells,
                // Offset record zero is reserved and never used by geometry.
                entry: (!overview)
                    .then(|| 4 * (u64::from(data[7]) + 9 + if sparse { 65536 } else { 0 })),
                cell_size,
                active: false,
                loading: false,
                pipeline,
                sparse,
                details,
                layers,
                status,
                linear: std::sync::OnceLock::new(),
                inputs,
            },
            bytes,
        ))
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

    fn pipeline(
        context: &backend::GpuContext,
        sparse: bool,
        details: bool,
        overview: bool,
        layers: Layers,
    ) -> Option<NavigationPipeline> {
        let deep = layers.deep();
        let build = || {
            if context.navigation_compute
                && let Some(pipeline) =
                    Self::compile(context, sparse, details, overview, true, true, layers)
            {
                return Some(pipeline);
            }
            if deep {
                return None;
            }
            Self::compile(context, sparse, details, overview, true, false, layers)
        };
        if overview || (deep && sparse) {
            build()
        } else {
            let slot = layers.slot(sparse, details);
            context.navigation_pipeline[slot].get_or_init(build).clone()
        }
    }

    fn compile(
        context: &backend::GpuContext,
        sparse: bool,
        details: bool,
        overview: bool,
        nearest_only: bool,
        compute: bool,
        mode: Layers,
    ) -> Option<NavigationPipeline> {
        let deep = mode.deep();
        let device = &context.device;
        if device.limits().max_storage_buffers_per_shader_stage < 2
            || !compute
                && !context.adapter.get_downlevel_capabilities().flags.contains(
                    wgpu::DownlevelFlags::FRAGMENT_STORAGE
                        | wgpu::DownlevelFlags::FRAGMENT_WRITABLE_STORAGE,
                )
        {
            return None;
        }
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        // Keep the private layer array out of the other backends' shaders.
        let metal = APPLE_SILICON && context.adapter.get_info().backend == wgpu::Backend::Metal;
        let layers = if mode == Layers::Stacked {
            include_str!("../shaders/drag_stacked.wgsl")
        } else if deep {
            include_str!("../shaders/drag_deep.wgsl")
        } else if mode != Layers::Entities && metal {
            include_str!("../shaders/drag_layers_metal.wgsl")
        } else {
            include_str!("../shaders/drag_layers.wgsl")
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("navigation"),
            source: wgpu::ShaderSource::Wgsl(
                [
                    include_str!("../shaders/instance_common.wgsl"),
                    include_str!("../shaders/atlas.wgsl"),
                    include_str!("../shaders/opaque.wgsl"),
                    include_str!("../shaders/drag.wgsl"),
                    include_str!("../shaders/drag_details.wgsl"),
                    include_str!("../shaders/drag_budget.wgsl"),
                    if deep { "" } else { "const DEEP=false;\n" },
                    if metal {
                        "const REPLAY_BATCH=16u;\n"
                    } else {
                        "const REPLAY_BATCH=2u;\n"
                    },
                    layers,
                ]
                .concat()
                .into(),
            ),
        });
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: if compute {
                wgpu::ShaderStages::COMPUTE
            } else {
                wgpu::ShaderStages::FRAGMENT
            },
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        if compute {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: backend::COLOR_FORMAT,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            });
        }
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: entries[0].visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: false },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
        let grid = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("navigation grid"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("navigation"),
            bind_group_layouts: &[
                Some(&context.bind_group_layout),
                Some(&context.camera_layout),
                Some(&grid),
            ],
            immediate_size: 0,
        });
        let compilation_options = wgpu::PipelineCompilationOptions {
            constants: &[
                ("DETAILS", f64::from(details)),
                (
                    "SHORT",
                    f64::from(matches!(
                        mode,
                        Layers::Short | Layers::Bounded | Layers::Stacked
                    )),
                ),
                ("ENTITIES_ONLY", f64::from(mode == Layers::Entities)),
                ("COUNTED", f64::from(mode != Layers::Bounded)),
                ("INSTANCED", f64::from(mode == Layers::Instanced)),
                ("SPARSE", f64::from(sparse)),
                ("OVERVIEW", f64::from(overview)),
                ("NEAREST_ONLY", f64::from(nearest_only)),
                ("GROUP_X", f64::from(group(mode)[0])),
                ("GROUP_Y", f64::from(group(mode)[1])),
            ],
            ..Default::default()
        };
        let pipeline = if compute {
            NavigationPipeline::Compute(device.create_compute_pipeline(
                &wgpu::ComputePipelineDescriptor {
                    label: Some("navigation"),
                    layout: Some(&layout),
                    module: &shader,
                    entry_point: Some("trace_compute"),
                    compilation_options,
                    cache: None,
                },
            ))
        } else {
            NavigationPipeline::Fragment(device.create_render_pipeline(
                &wgpu::RenderPipelineDescriptor {
                    label: Some("navigation"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("fullscreen"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    multisample: Default::default(),
                    depth_stencil: None,
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("trace"),
                        compilation_options,
                        targets: &[Some(wgpu::ColorTargetState {
                            format: backend::COLOR_FORMAT,
                            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            ))
        };
        let oom = pollster::block_on(memory.pop());
        let invalid = pollster::block_on(validation.pop());
        if let Some(error) = oom.or(invalid) {
            if std::env::var_os("BLOCKSCOPE_RESIDENCY_TRACE").is_some() {
                eprintln!("navigation pipeline unavailable: {error}");
            }
            return None;
        }
        Some(pipeline)
    }
}
