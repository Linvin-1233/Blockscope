use super::*;

impl PageResidencySession<'_> {
    /// Start the device during decoding. No shader layout is known yet.
    pub fn warm_up_device() -> Result<(), RenderError> {
        backend::shared_context()
            .map(drop)
            .map_err(GpuFailure::into_error)
    }

    /// Initialize the device and the general dense block pipeline.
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
        let mode = Layers::predict(scene, details);
        let sparse = grid::needs_tiles(scene.bounds.size(), u64::MAX);
        move || {
            let context = backend::shared_context().map_err(GpuFailure::into_error)?;
            if let Some(mode) = mode {
                let _ = Preview::pipeline(&context, false, details, false, mode);
            } else if details {
                // Both display layouts are possible until the BVH is built.
                std::thread::scope(|scope| {
                    let warm = |mode| Preview::pipeline(&context, sparse, true, false, mode);
                    let _ = std::thread::Builder::new()
                        .spawn_scoped(scope, move || warm(Layers::Mixed));
                    warm(Layers::OpaqueDetails);
                });
            }
            Ok(())
        }
    }
}

impl UploadedGrid {
    pub(super) fn index_bytes(&self) -> u64 {
        self.cells.size() + self.pipeline.replay_bytes()
    }
}

// CPU preparation can run while the adapter and atlas are still unavailable.
// The final choice of layout belongs to the device that receives the grid.
pub(in super::super) struct GridUpload {
    pub(super) data: Vec<u32>,
    pub(super) header: usize,
    pub(super) sparse: bool,
    pub(super) details: bool,
    threads: u32,
    block_layout: Option<Layers>,
    sheets: Option<sheets::Cache>,
    pub(super) clustered: Option<(Layers, NavigationPipeline, wgpu::Buffer)>,
}

impl GridUpload {
    pub(in super::super) fn new(
        (mut data, sparse): (Vec<u32>, bool),
        details: bool,
        threads: u32,
        limit: u64,
    ) -> Self {
        let header = data[7] as usize + 9 + if sparse { 65536 } else { 0 };
        let projected = !details && !sparse && data[7] != 0 && data[header + 60] != 0;
        let block_layout = if !details
            && data[7] != 0
            && data[header + 63] != rows::ROWS
            && cubes::eligible(&data, header, sparse)
        {
            Some(Layers::Cubes)
        } else if projected
            && data[header + 64] == 0
            && data[header + 45] != u32::MAX
            && models::cache_culling(&mut data, header)
        {
            Some(Layers::Models)
        } else {
            None
        };
        if let Some(mode) = block_layout {
            // The palette, not the scene dimensions, proves which shader to
            // warm. Overlap compilation with the remaining session setup.
            let _ = std::thread::Builder::new().spawn(move || {
                let context = backend::shared_context().ok()?;
                Preview::pipeline(&context, sparse, false, false, mode)
            });
        }
        let sheets = if projected && data[header + 64] & 4 != 0 {
            sheets::prepare(&mut data, header, limit)
        } else {
            None
        };
        Self {
            data,
            header,
            sparse,
            details,
            threads,
            block_layout,
            sheets,
            clustered: None,
        }
    }

    pub(super) fn append_details(
        &mut self,
        session: &PageResidencySession<'_>,
        extra: &PreparedSceneStream<'_>,
        origin: [i32; 3],
        options: &RenderOptions,
        clusters: Option<clusters::Clusters>,
    ) -> Result<Bounds, RenderError> {
        let budget = session.max_bytes - session.max_bytes / 4;
        let context = &session.context;
        if let Some(clusters) = clusters
            && !self.sparse
            && self.data[self.header + 64] & 2 == 0
            && options.lighting == crate::LightingProfile::SimpleAoV1
            && context.navigation_compute
        {
            let header = self.header;
            let solid = self.data[header + 64] == 0;
            // Mixed blocks can require exact depth replay. Keep overhang
            // links and water on the original path in that case.
            if solid
                || self.data[8..header - 1]
                    .iter()
                    .all(|word| word & 0x7f000000 == 0)
            {
                let mode = if solid {
                    Layers::SolidClusters
                } else {
                    Layers::MixedClusters
                };
                let limit = budget
                    .min(context.device.limits().max_storage_buffer_binding_size)
                    .min(context.device.limits().max_buffer_size);
                let start = self.data.len();
                let tiled = !solid
                    && session.scene.statistics.entities != 0
                    && context
                        .device
                        .limits()
                        .max_compute_invocations_per_workgroup
                        >= 128
                    && context.device.limits().max_compute_workgroup_size_x >= 128
                    && cubes::mixed(&self.data, header);
                if clusters.append(
                    &mut self.data,
                    header,
                    origin,
                    options.threads,
                    limit,
                    tiled,
                ) {
                    let end = self.data.len();
                    if tiled
                        && clusters::append_addresses(
                            &mut self.data,
                            header,
                            limit.saturating_sub(projection::TILED_OVERHEAD),
                            context.device.limits().max_compute_workgroups_per_dimension,
                        )
                    {
                        let mode = Layers::TiledClusters;
                        if let Some(cells) =
                            upload_cells(context, &self.data, projection::TILE_BYTES)
                            && let Some(p) = Preview::pipeline(context, false, true, false, mode)
                        {
                            self.clustered = Some((mode, p, cells));
                            return Ok(extra.render_bounds);
                        }
                        self.data.truncate(end);
                        self.data[header + 61] = 1;
                    }
                    // The predicted pipeline may still be compiling. Stage
                    // the validated grid before joining the driver thread.
                    if let Some(cells) = upload_cells(context, &self.data, 0)
                        && let Some(p) = Preview::pipeline(context, false, true, false, mode)
                        && self.data.len() as u64 * 4 + p.replay_bytes() <= limit
                    {
                        self.clustered = Some((mode, p, cells));
                        return Ok(extra.render_bounds);
                    }
                    self.data.truncate(start);
                    self.data[header + 45..header + 48].fill(0);
                    self.data[header + 61] = 0;
                }
            }
        }
        details::append(&mut self.data, self.sparse, extra, origin, options, budget)
    }

    pub(super) fn select_pipeline(
        &mut self,
        context: &backend::GpuContext,
        limit: u64,
        atlas: Option<&atlas::CachedAtlas>,
    ) -> Option<(Layers, NavigationPipeline, u32)> {
        let (header, sparse, details) = (self.header, self.sparse, self.details);
        let data = &mut self.data;
        let overview = data[7] == 0;
        let layers = Layers::select(data, header, sparse, details);
        if self.block_layout == Some(Layers::Cubes)
            && let Some(p) = Preview::pipeline(context, sparse, false, false, Layers::Cubes)
            && cubes::prepare(data, header, sparse, limit, self.threads)
        {
            return Some((Layers::Cubes, p, 0));
        }
        if matches!(layers, Layers::Dense | Layers::Stacked) && data[header + 60] != 0 {
            let groups = data[header + 60];
            if self.block_layout == Some(Layers::Models) {
                if groups <= context.device.limits().max_compute_workgroups_per_dimension
                    && let Some(p) = Preview::pipeline(context, false, false, false, Layers::Models)
                    && models::attach_masks(
                        data,
                        header,
                        limit,
                        atlas.and_then(|a| a.cutout_masks.as_deref()),
                    )
                {
                    return Some((Layers::Models, p, groups));
                }
                models::clear_culling(data, header);
            }
            if let Some(cache) = self.sheets.take() {
                let mode = Layers::CachedSheets;
                if let Some(atlas) = atlas.filter(|a| a.strong_alpha)
                    && groups <= context.device.limits().max_compute_workgroups_per_dimension
                    && let Some(p) = Preview::pipeline(context, false, false, false, mode)
                    && let Some(available) = limit.checked_sub(p.replay_bytes())
                    && cache.install(data, header, available, atlas.tile_count)
                {
                    return Some((mode, p, groups));
                }
                data.truncate(cache.start);
            }
            let mode = if layers == Layers::Stacked {
                Layers::Sheets
            } else {
                Layers::Projected
            };
            let base_words = data.len();
            if (mode != Layers::Sheets || atlas.is_some_and(|a| a.strong_alpha))
                && groups <= context.device.limits().max_compute_workgroups_per_dimension
                && let Some(p) = Preview::pipeline(context, false, false, false, mode)
                && base_words as u64 * 4 + p.replay_bytes() <= limit
            {
                if mode == Layers::Sheets {
                    projection::cache_culling(data, header);
                }
                return Some((mode, p, groups));
            }
            // Projection is optional. Do not lose the exact grid just because
            // the extra masks exceed the storage or per-session budget.
            data.truncate(data[header + 59] as usize + 8);
        }
        if data.len() as u64 * 4 > limit {
            return None;
        }
        let pipeline = Preview::pipeline(context, sparse, details, overview, layers)?;
        Some((layers, pipeline, 0))
    }
}

// Keep at most two small staging allocations live. Submit the next copy
// before waiting on its predecessor; the first draw submits the final tail.
pub(super) fn upload_cells(
    context: &backend::GpuContext,
    data: &[u32],
    scratch: u64,
) -> Option<wgpu::Buffer> {
    const WINDOW: usize = 4 << 20;
    let device = &context.device;
    let bytes = bytemuck::cast_slice(data);
    let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let cells = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("navigation voxels"),
        size: bytes.len() as u64 + scratch,
        mapped_at_creation: false,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    });
    if pollster::block_on(memory.pop()).is_some() {
        return None;
    }
    let mut pending = None;
    for (i, chunk) in bytes.chunks(WINDOW).enumerate() {
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        context
            .queue
            .write_buffer(&cells, (i * WINDOW) as u64, chunk);
        if pollster::block_on(memory.pop()).is_some() {
            return None;
        }
        if (i + 1) * WINDOW < bytes.len()
            && let Some(previous) = pending.replace(context.queue.submit([])?)
        {
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: Some(previous),
                    timeout: None,
                })
                .ok()?;
        }
    }
    Some(cells)
}

// With wgpu's std backend, scopes only capture errors on the calling thread.
// A failed parallel replay compilation must trigger the same fallback as a
// failure on the main thread.
struct CompileScope {
    validation: wgpu::ErrorScopeGuard,
    memory: wgpu::ErrorScopeGuard,
}

impl CompileScope {
    fn new(device: &wgpu::Device) -> Self {
        Self {
            validation: device.push_error_scope(wgpu::ErrorFilter::Validation),
            memory: device.push_error_scope(wgpu::ErrorFilter::OutOfMemory),
        }
    }

    fn finish<T>(self, pipeline: T) -> Option<T> {
        let oom = pollster::block_on(self.memory.pop());
        let invalid = pollster::block_on(self.validation.pop());
        if let Some(error) = oom.or(invalid) {
            if std::env::var_os("BLOCKSCOPE_RESIDENCY_TRACE").is_some() {
                eprintln!("navigation pipeline unavailable: {error}");
            }
            return None;
        }
        Some(pipeline)
    }
}

impl Preview {
    pub(super) fn bind(
        device: &wgpu::Device,
        pipeline: &NavigationPipeline,
        cells: &wgpu::Buffer,
        view: &wgpu::TextureView,
        status: &RayStatus,
        projection: Option<&projection::Pass>,
    ) -> wgpu::BindGroup {
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: cells.as_entire_binding(),
        }];
        let grid = match pipeline {
            NavigationPipeline::Fragment(p) => p.get_bind_group_layout(2),
            NavigationPipeline::Compute(p, _) => {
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
        if let Some(jobs) = projection.and_then(|p| p.jobs.as_ref()) {
            entries.push(wgpu::BindGroupEntry {
                binding: 3,
                resource: jobs.as_entire_binding(),
            });
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("navigation"),
            layout: &grid,
            entries: &entries,
        })
    }

    pub(super) fn pipeline(
        context: &backend::GpuContext,
        sparse: bool,
        details: bool,
        overview: bool,
        layers: Layers,
    ) -> Option<NavigationPipeline> {
        let build = || {
            if context.navigation_compute
                && let Some(pipeline) =
                    Self::compile(context, sparse, details, overview, true, true, layers)
            {
                return Some(pipeline);
            }
            if layers.clustered() || layers.projected() || layers == Layers::Cubes {
                return None;
            }
            Self::compile(context, sparse, details, overview, true, false, layers)
        };
        if overview {
            build()
        } else {
            let slot = layers.slot(sparse);
            context.navigation_pipeline[slot].get_or_init(build).clone()
        }
    }

    pub(super) fn compile(
        context: &backend::GpuContext,
        sparse: bool,
        details: bool,
        overview: bool,
        nearest_only: bool,
        compute: bool,
        mode: Layers,
    ) -> Option<NavigationPipeline> {
        let rolling = mode == Layers::Stacked || mode.sheets();
        let device = &context.device;
        if device.limits().max_storage_buffers_per_shader_stage < 2 + u32::from(mode.replays())
            || !compute
                && !context.adapter.get_downlevel_capabilities().flags.contains(
                    wgpu::DownlevelFlags::FRAGMENT_STORAGE
                        | wgpu::DownlevelFlags::FRAGMENT_WRITABLE_STORAGE,
                )
        {
            return None;
        }
        let errors = CompileScope::new(device);
        // Keep the private layer array out of the other backends' shaders.
        let metal = APPLE_SILICON && context.adapter.get_info().backend == wgpu::Backend::Metal;
        let deep = mode == Layers::Mixed || mode.clustered() || (metal && details);
        let layers = if rolling {
            include_str!("../shaders/drag_stacked.wgsl")
        } else if deep {
            include_str!("../shaders/drag_deep.wgsl")
        } else if metal {
            include_str!("../shaders/drag_layers_metal.wgsl")
        } else {
            include_str!("../shaders/drag_layers.wgsl")
        };
        let source = [
                    include_str!("../shaders/instance_common.wgsl"),
                    include_str!("../shaders/atlas.wgsl"),
                    include_str!("../shaders/opaque.wgsl"),
                    include_str!("../shaders/drag.wgsl"),
                    include_str!("../shaders/drag_start.wgsl"),
                    if compute { "" } else { include_str!("../shaders/drag_fragment.wgsl") },
                    if !deep && !rolling {
                        ""
                    } else if mode.sheets() || mode.clustered() {
                        include_str!("../shaders/drag_private.wgsl")
                    } else if metal && details && compute {
                        include_str!("../shaders/drag_private_metal.wgsl")
                    } else if APPLE_SILICON || !compute {
                        include_str!("../shaders/drag_private.wgsl")
                    } else {
                        include_str!("../shaders/drag_shared.wgsl")
                    },
                    // An override alone leaves the bilinear sampling call
                    // graph in the cold pipeline on some Vulkan drivers.
                    if nearest_only {
                        "fn navigation_sample(r:vec4<u32>, uv:vec2<f32>)->vec4<f32>{return sample_nearest(r,uv);}\n"
                    } else {
                        "fn navigation_sample(r:vec4<u32>, uv:vec2<f32>)->vec4<f32>{return sample_rect(r,uv);}\n"
                    },
                    include_str!("../shaders/drag_candidates.wgsl"),
                    include_str!("../shaders/drag_details.wgsl"),
                    include_str!("../shaders/drag_budget.wgsl"),
                    if metal {
                        "const REPLAY_BATCH=16u;\n"
                    } else {
                        "const REPLAY_BATCH=2u;\n"
                    },
                    layers,
                    if mode == Layers::Cubes || mode.clustered() {
                        include_str!("../shaders/drag_cubes.wgsl")
                    } else {
                        ""
                    },
                    if mode.clustered() {
                        include_str!("../shaders/drag_clusters.wgsl")
                    } else {
                        ""
                    },
                    if mode.replays() {
                        include_str!("../shaders/drag_replay.wgsl")
                    } else {
                        ""
                    },
                    match mode {
                        Layers::Models => include_str!("../shaders/drag_models.wgsl"),
                        _ if mode.clips() => include_str!("../shaders/drag_clips.wgsl"),
                        _ if mode.sheets() => include_str!("../shaders/drag_sheets.wgsl"),
                        _ => "",
                    },
                ]
                .concat();
        #[cfg(windows)]
        let snapshot = (mode == Layers::TiledClusters && nearest_only)
            .then(|| pipeline_cache::Snapshot::open(context, &source))
            .flatten();
        #[cfg(windows)]
        let cache = snapshot.as_ref().map(|s| &s.cache);
        #[cfg(not(windows))]
        let cache = None;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("navigation"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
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
        if mode.replays() {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: 3,
                ..entries[2]
            });
        }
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
        let constants = |entry: &str| {
            [
                ("STREAM", f64::from(entry == "trace_sheets")),
                ("NO_OCCLUDERS", f64::from(mode == Layers::Models)),
                (
                    "SURFACE",
                    f64::from(matches!(entry, "trace_mixed" | "trace_solids")),
                ),
                ("CLUSTERS", f64::from(mode.clustered())),
                (
                    "TILED_CLUSTERS",
                    f64::from(mode == Layers::TiledClusters && nearest_only),
                ),
                ("PRECLIPPED", f64::from(entry == "trace_clips")),
                ("DETAILS", f64::from(details)),
                ("GLASS_DETAILS", f64::from(mode == Layers::Mixed)),
                (
                    "OVERSIZED",
                    f64::from(matches!(mode, Layers::Oversized | Layers::Stacked)),
                ),
                (
                    "DENSE_GRID",
                    f64::from(
                        (mode == Layers::OpaqueDetails && !sparse && !deep)
                            || mode.projected()
                            || (mode == Layers::Cubes && !sparse),
                    ),
                ),
                ("ROLLING", f64::from(rolling)),
                ("METAL_DENSE", f64::from(metal && mode == Layers::Stacked)),
                #[cfg(test)]
                ("MEASURE_WORK", 1.),
                ("PROJECTED", f64::from(mode.projected())),
                ("SHEETS", f64::from(mode.sheets())),
                ("CACHED_SHEETS", f64::from(mode == Layers::CachedSheets)),
                ("SPARSE", f64::from(sparse)),
                (
                    "ROWS",
                    f64::from(matches!(mode, Layers::Rows | Layers::OpaqueRows)),
                ),
                (
                    "OPAQUE_BLOCKS",
                    f64::from(matches!(mode, Layers::OpaqueRows | Layers::SolidClusters)),
                ),
                ("OVERVIEW", f64::from(overview)),
                ("NEAREST_ONLY", f64::from(nearest_only)),
                ("GROUP_X", f64::from(group(mode)[0])),
                ("GROUP_Y", f64::from(group(mode)[1])),
            ]
        };
        let pipeline = if compute {
            let create = |entry| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("navigation"),
                    layout: Some(&layout),
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &constants(entry),
                        zero_initialize_workgroup_memory: false,
                    },
                    cache,
                })
            };
            let entry = match mode {
                Layers::Cubes => "trace_cubes",
                Layers::Models => "trace_models",
                Layers::SolidClusters => "trace_solids",
                Layers::CachedSheets if nearest_only => "trace_sheet_replay",
                _ if mode.clips() && nearest_only => "trace_clips",
                _ if mode.replays() && nearest_only => "trace_replay",
                _ => "trace_compute",
            };
            if nearest_only && mode.replays() {
                // Both kernels share the module and layout, but neither
                // depends on the other's machine code. Join before drawing.
                std::thread::scope(|scope| {
                    // In the tiled path the surface shader is the long pole.
                    // Compile the small binning pass on the replay worker.
                    let replay = || {
                        let errors = CompileScope::new(device);
                        let pipeline = create(entry);
                        let early = (mode == Layers::TiledClusters)
                            .then(|| projection::compile(context, mode, cache));
                        errors.finish((pipeline, early))
                    };
                    let job = std::thread::Builder::new().spawn_scoped(scope, replay);
                    let ordered = create(match mode {
                        _ if mode.clips() => "trace_mixed",
                        _ if mode.sheets() => "trace_sheets",
                        _ => "trace_ordered",
                    });
                    let late = (mode != Layers::TiledClusters)
                        .then(|| projection::compile(context, mode, cache));
                    let (pipeline, early) = match job {
                        Ok(job) => job.join().expect("navigation compiler panicked")?,
                        Err(_) => replay()?,
                    };
                    let mut prepass = early.or(late)?;
                    prepass.ordered = Some(ordered);
                    Some(NavigationPipeline::Compute(pipeline, Some(prepass)))
                })?
            } else {
                let prepass = (nearest_only && mode.projected())
                    .then(|| projection::compile(context, mode, cache));
                NavigationPipeline::Compute(create(entry), prepass)
            }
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
                        compilation_options: wgpu::PipelineCompilationOptions {
                            constants: &constants("trace"),
                            ..Default::default()
                        },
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
        let pipeline = errors.finish(pipeline)?;
        #[cfg(windows)]
        if let Some(snapshot) = snapshot {
            snapshot.publish();
        }
        Some(pipeline)
    }
}
