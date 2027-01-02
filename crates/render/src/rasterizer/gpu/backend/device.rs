use super::super::{compact, instance, state_table};
use super::*;

pub(super) fn init_context() -> Result<GpuContext, GpuFailure> {
    #[cfg(windows)]
    if std::env::var_os("BLOCKSCOPE_DRAG_DX12").is_some() {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12;
        match create_context(desc) {
            Ok(context) => return Ok(context),
            Err(error) => eprintln!(
                "DX12 navigation unavailable: {}",
                error.into_error().message
            ),
        }
    } else {
        // Avoid starting the DX12 driver just to enumerate it. Only a
        // discrete Vulkan adapter already satisfies the highest preference;
        // otherwise let wgpu compare all backends, including hybrid systems.
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(desc);
        if let Ok(adapter) = request_adapter_from(&instance)
            && adapter.get_info().device_type == wgpu::DeviceType::DiscreteGpu
        {
            return context_for(instance, adapter);
        }
    }
    create_context(wgpu::InstanceDescriptor::new_without_display_handle())
}

fn create_context(desc: wgpu::InstanceDescriptor) -> Result<GpuContext, GpuFailure> {
    let instance = wgpu::Instance::new(desc);
    let adapter = request_adapter_from(&instance)?;
    context_for(instance, adapter)
}

fn context_for(instance: wgpu::Instance, adapter: wgpu::Adapter) -> Result<GpuContext, GpuFailure> {
    let (device, queue, wboit_supported, timestamp_supported, working_set_bytes, errors) =
        create_device(&adapter)?;
    let timestamp_period_ns = if timestamp_supported {
        queue.get_timestamp_period()
    } else {
        0.0
    };
    let limits = device.limits();
    let navigation_compute = adapter
        .get_downlevel_capabilities()
        .flags
        .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
        && limits.max_compute_workgroup_size_x >= 8
        && limits.max_compute_workgroup_size_y >= 8
        && limits.max_compute_invocations_per_workgroup >= 64
        && limits.max_storage_textures_per_shader_stage > 0
        && adapter
            .get_texture_format_features(COLOR_FORMAT)
            .allowed_usages
            .contains(wgpu::TextureUsages::STORAGE_BINDING);
    let compute_stage = if navigation_compute {
        wgpu::ShaderStages::COMPUTE
    } else {
        wgpu::ShaderStages::empty()
    };
    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("blockscope gpu bind group layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT | compute_stage,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT | compute_stage,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT | compute_stage,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("blockscope gpu camera layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | compute_stage,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let wboit_composite_layout =
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blockscope gpu wboit composite layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
    // Region origin is addressed with a dynamic offset so one buffer holds
    // every region and the draw loop never rebinds a buffer per region.
    let region_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("blockscope gpu region layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(compact::REGION_UNIFORM_SIZE),
            },
            count: None,
        }],
    });
    let face_shade_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("blockscope gpu face shade layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: Some(compact::FACE_SHADE_UNIFORM_SIZE),
            },
            count: None,
        }],
    });
    // The state table is read-only storage: records (CompactQuad words),
    // per-state ranges, and the per-instance mask/AO bytes.
    let state_table_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("blockscope gpu state table layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    if let Some(message) = take_error(&errors) {
        return Err(GpuFailure::Unavailable(RenderError::unavailable(format!(
            "GPU pipeline initialization failed: {message}"
        ))));
    }
    Ok(GpuContext {
        instance,
        adapter,
        device,
        queue,
        bind_group_layout,
        camera_layout,
        wboit_composite_layout,
        region_layout,
        face_shade_layout,
        state_table_layout,
        mesh: OnceLock::new(),
        navigation_compute,
        navigation_pipeline: Default::default(),
        resident_pipelines: OnceLock::new(),
        wboit_supported,
        timestamp_supported,
        timestamp_period_ns,
        working_set_bytes,
        errors,
    })
}

pub(super) fn mesh_pipelines(context: &GpuContext) -> MeshPipelines {
    let GpuContext {
        device,
        bind_group_layout,
        camera_layout,
        region_layout,
        face_shade_layout,
        state_table_layout,
        wboit_composite_layout,
        wboit_supported,
        ..
    } = context;
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("blockscope gpu pipeline layout"),
        bind_group_layouts: &[Some(bind_group_layout)],
        immediate_size: 0,
    });
    let wboit_composite_pipeline_layout =
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blockscope gpu wboit composite pipeline layout"),
            bind_group_layouts: &[Some(wboit_composite_layout)],
            immediate_size: 0,
        });
    let instance_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("blockscope gpu instance pipeline layout"),
        bind_group_layouts: &[Some(bind_group_layout), Some(camera_layout)],
        immediate_size: 0,
    });
    let compact_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("blockscope gpu compact pipeline layout"),
        bind_group_layouts: &[
            Some(bind_group_layout),
            Some(camera_layout),
            Some(region_layout),
            Some(face_shade_layout),
        ],
        immediate_size: 0,
    });
    let instanced_pipeline_layout =
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blockscope gpu instanced pipeline layout"),
            bind_group_layouts: &[
                Some(bind_group_layout),
                Some(camera_layout),
                Some(region_layout),
                Some(face_shade_layout),
                Some(state_table_layout),
            ],
            immediate_size: 0,
        });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("blockscope gpu shader"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("../shaders/shader.wgsl"),
                include_str!("../shaders/atlas.wgsl")
            )
            .into(),
        ),
    });
    let instance_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("blockscope gpu instance shader"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("../shaders/instance.wgsl"),
                include_str!("../shaders/instance_common.wgsl"),
                include_str!("../shaders/atlas.wgsl"),
                include_str!("../shaders/opaque.wgsl")
            )
            .into(),
        ),
    });
    let translucent_pipeline = create_pipeline(
        device,
        &pipeline_layout,
        &shader,
        "blockscope gpu translucent",
        Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        }),
        false,
        &[vertex::layout()],
    );
    let instance_pipeline = create_pipeline(
        device,
        &instance_pipeline_layout,
        &instance_shader,
        "blockscope gpu instance",
        None,
        true,
        &[instance::layout()],
    );
    let wboit_pipeline =
        create_wboit_pipeline(device, &pipeline_layout, &shader, &[vertex::layout()], &[]);
    let instance_wboit_pipeline = wboit_supported.then(|| {
        create_wboit_pipeline(
            device,
            &instance_pipeline_layout,
            &instance_shader,
            &[instance::layout()],
            &[],
        )
    });
    let compact_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("blockscope gpu compact shader"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("../shaders/compact.wgsl"),
                include_str!("../shaders/compact_region.wgsl"),
                include_str!("../shaders/atlas.wgsl"),
                include_str!("../shaders/opaque.wgsl")
            )
            .into(),
        ),
    });
    let compact_pipelines =
        compact::create_pipelines(device, &compact_pipeline_layout, &compact_shader);
    let compact_wboit_pipelines = wboit_supported.then(|| {
        compact::create_wboit_pipelines(device, &compact_pipeline_layout, &compact_shader)
    });
    let instanced_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("blockscope gpu instanced shader"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("../shaders/instanced.wgsl"),
                include_str!("../shaders/atlas.wgsl"),
                include_str!("../shaders/opaque.wgsl")
            )
            .into(),
        ),
    });
    let instanced_pipelines =
        state_table::create_pipelines(device, &instanced_pipeline_layout, &instanced_shader);
    let wboit_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("blockscope gpu wboit composite shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/wboit.wgsl").into()),
    });
    let wboit_composite_pipeline =
        create_composite_pipeline(device, &wboit_composite_pipeline_layout, &wboit_shader);
    MeshPipelines {
        instance_pipeline,
        instance_wboit_pipeline,
        compact_pipelines,
        compact_wboit_pipelines,
        instanced_pipelines,
        translucent_pipeline,
        wboit_pipeline,
        wboit_composite_pipeline,
    }
}

fn create_device(
    adapter: &wgpu::Adapter,
) -> Result<(wgpu::Device, wgpu::Queue, bool, bool, u64, ErrorSlot), GpuFailure> {
    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu {
        return Err(GpuFailure::Unavailable(RenderError::unavailable(
            "only a software GPU adapter is available",
        )));
    }
    let wboit_supported = wboit_supported(adapter);
    let vram = budget::detect_vram_bytes(&info);
    let working_set_bytes = budget::working_set_bytes(vram.bytes);

    // Timestamp queries are only consumed by interactive sessions, but the
    // device is process-wide. Offline callers simply never read them.
    let features = adapter.features();
    let timestamp_supported = features.contains(wgpu::Features::TIMESTAMP_QUERY);
    let mut required_features = features & wgpu::Features::TIMESTAMP_QUERY;
    if cfg!(windows) && info.backend == wgpu::Backend::Vulkan {
        required_features |= features & wgpu::Features::IMMEDIATES;
        if !cfg!(debug_assertions) {
            required_features |= features & wgpu::Features::PIPELINE_CACHE;
        }
    }
    // COUNT guarantees native multi-draw rather than a loop of indirect calls.
    let indirect =
        wgpu::Features::INDIRECT_FIRST_INSTANCE | wgpu::Features::MULTI_DRAW_INDIRECT_COUNT;
    if features.contains(indirect)
        && adapter.get_downlevel_capabilities().flags.contains(
            wgpu::DownlevelFlags::INDIRECT_EXECUTION | wgpu::DownlevelFlags::VERTEX_STORAGE,
        )
    {
        required_features |= indirect;
    }

    let limits = adapter.limits();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("blockscope gpu device"),
        required_features,
        required_limits: limits,
        default_queue: wgpu::QueueDescriptor { label: None },
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        trace: wgpu::Trace::Off,
    }))
    .map_err(|error| {
        GpuFailure::Unavailable(RenderError::unavailable(format!(
            "cannot create GPU device: {error}"
        )))
    })?;

    let errors = Arc::new(Mutex::new(None));
    // A successful poll can also mean that the device was lost and its
    // queue discarded. Never count discarded submissions as completed frames.
    let lost = Arc::clone(&errors);
    device.set_device_lost_callback(move |reason, message| {
        if let Ok(mut slot) = lost.lock() {
            *slot = Some(format!("GPU device lost ({reason:?}): {message}"));
        }
    });
    let slot = Arc::clone(&errors);
    device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
        if let Ok(mut slot) = slot.lock()
            && slot.is_none()
        {
            *slot = Some(error.to_string());
        }
    }));

    Ok((
        device,
        queue,
        wboit_supported,
        timestamp_supported,
        working_set_bytes,
        errors,
    ))
}

fn create_composite_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    let targets = [Some(wgpu::ColorTargetState {
        format: COLOR_FORMAT,
        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        write_mask: wgpu::ColorWrites::ALL,
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("blockscope gpu wboit composite"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: 1,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}
