use super::GpuFailure;
use super::budget;
use super::vertex::{self, GpuVertex};
use crate::{Camera, RenderError, RenderOptions, RenderOutput};
use blockscope_material::TextureSet;
use blockscope_mesh::Mesh;
use blockscope_scene::Scene;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use wgpu::util::DeviceExt;

pub(super) const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub(super) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub(super) const WBOIT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(super) const TRANSLUCENT_BATCH_TRIANGLES: usize = 1_000_000;
/// Upper bound for one instance upload. Larger page chunks are split so the
/// three-slot staging ring stays inside the documented GPU working budget.
pub(super) const MAX_INSTANCE_BATCH_BYTES: u64 = 32 * 1024 * 1024;

/// Process-wide device and pipelines.
///
/// Pipeline creation and shader compilation are expensive and look like render
/// time until the first readback. Caching them once per process makes repeated
/// renders (multi-view jobs, `serve`, tests) pay that cost once.
pub(super) struct GpuContext {
    pub(super) instance: wgpu::Instance,
    pub(super) adapter: wgpu::Adapter,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) bind_group_layout: wgpu::BindGroupLayout,
    pub(super) camera_layout: wgpu::BindGroupLayout,
    pub(super) wboit_composite_layout: wgpu::BindGroupLayout,
    pub(super) region_layout: wgpu::BindGroupLayout,
    pub(super) face_shade_layout: wgpu::BindGroupLayout,
    /// Read-only storage layout for the state table: records, ranges, side.
    pub(super) state_table_layout: wgpu::BindGroupLayout,
    pub(super) instance_pipeline: wgpu::RenderPipeline,
    pub(super) instance_wboit_pipeline: Option<wgpu::RenderPipeline>,
    /// One compact pipeline per axis face group (0..=5).
    pub(super) compact_pipelines: [wgpu::RenderPipeline; super::compact::COMPACT_FACE_GROUPS],
    /// One compact WBOIT pipeline per axis face group for the translucent
    /// layer. `None` when the adapter cannot blend `WBOIT_FORMAT`.
    pub(super) compact_wboit_pipelines:
        Option<[wgpu::RenderPipeline; super::compact::COMPACT_FACE_GROUPS]>,
    /// One state-instanced pipeline per axis face group.
    pub(super) instanced_pipelines: [wgpu::RenderPipeline; super::compact::COMPACT_FACE_GROUPS],
    pub(super) translucent_pipeline: wgpu::RenderPipeline,
    pub(super) wboit_pipeline: wgpu::RenderPipeline,
    pub(super) wboit_composite_pipeline: wgpu::RenderPipeline,
    pub(super) wboit_supported: bool,
    /// Whether the adapter supports `TIMESTAMP_QUERY` and the device was
    /// created with it. Interactive sessions use this to pick a time source.
    pub(super) timestamp_supported: bool,
    /// Nanoseconds per timestamp tick, from `Queue::get_timestamp_period`.
    pub(super) timestamp_period_ns: f32,
    pub(super) working_set_bytes: u64,
    pub(super) errors: ErrorSlot,
}

static CONTEXT: OnceLock<Result<Arc<GpuContext>, String>> = OnceLock::new();

pub(super) fn shared_context() -> Result<Arc<GpuContext>, GpuFailure> {
    CONTEXT
        .get_or_init(|| {
            init_context()
                .map(Arc::new)
                .map_err(|failure| failure.into_error().message)
        })
        .clone()
        .map_err(|message| GpuFailure::Unavailable(RenderError::unavailable(message)))
}

pub(super) fn context_initialized() -> bool {
    CONTEXT.get().is_some_and(|context| context.is_ok())
}

/// Probe the adapter once for the backend policy. This does not create a
/// device or pipelines, so a CPU-only job never pays shader compilation.
pub(super) fn adapter_profile() -> Option<super::AdapterProfile> {
    static PROFILE: OnceLock<Option<super::AdapterProfile>> = OnceLock::new();
    PROFILE
        .get_or_init(|| {
            let adapter = request_adapter().ok()?;
            let info = adapter.get_info();
            let vram = budget::detect_vram_bytes(&info);
            let wboit_supported = wboit_supported(&adapter);
            Some(super::AdapterProfile {
                software: info.device_type == wgpu::DeviceType::Cpu,
                working_set_bytes: budget::working_set_bytes(vram.bytes),
                vram_bytes: vram.bytes,
                vram_source: vram.source,
                adapter_name: info.name,
                device_type: info.device_type,
                wboit_supported,
            })
        })
        .clone()
}

fn init_context() -> Result<GpuContext, GpuFailure> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = request_adapter_from(&instance)?;
    let (device, queue, wboit_supported, timestamp_supported, working_set_bytes, errors) =
        create_device(&adapter)?;
    let timestamp_period_ns = if timestamp_supported {
        queue.get_timestamp_period()
    } else {
        0.0
    };
    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("blockscope gpu bind group layout"),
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
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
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
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("blockscope gpu pipeline layout"),
        bind_group_layouts: &[Some(&bind_group_layout)],
        immediate_size: 0,
    });
    let wboit_composite_pipeline_layout =
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blockscope gpu wboit composite pipeline layout"),
            bind_group_layouts: &[Some(&wboit_composite_layout)],
            immediate_size: 0,
        });
    let instance_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("blockscope gpu instance pipeline layout"),
        bind_group_layouts: &[Some(&bind_group_layout), Some(&camera_layout)],
        immediate_size: 0,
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
                min_binding_size: wgpu::BufferSize::new(super::compact::REGION_UNIFORM_SIZE),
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
                min_binding_size: Some(super::compact::FACE_SHADE_UNIFORM_SIZE),
            },
            count: None,
        }],
    });
    let compact_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("blockscope gpu compact pipeline layout"),
        bind_group_layouts: &[
            Some(&bind_group_layout),
            Some(&camera_layout),
            Some(&region_layout),
            Some(&face_shade_layout),
        ],
        immediate_size: 0,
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
    let instanced_pipeline_layout =
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blockscope gpu instanced pipeline layout"),
            bind_group_layouts: &[
                Some(&bind_group_layout),
                Some(&camera_layout),
                Some(&region_layout),
                Some(&face_shade_layout),
                Some(&state_table_layout),
            ],
            immediate_size: 0,
        });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("blockscope gpu shader"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(include_str!("shader.wgsl"), include_str!("atlas.wgsl")).into(),
        ),
    });
    let instance_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("blockscope gpu instance shader"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("instance.wgsl"),
                include_str!("atlas.wgsl"),
                include_str!("opaque.wgsl")
            )
            .into(),
        ),
    });
    let translucent_pipeline = create_pipeline(
        &device,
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
        &device,
        &instance_pipeline_layout,
        &instance_shader,
        "blockscope gpu instance",
        None,
        true,
        &[super::instance::layout()],
    );
    let wboit_pipeline =
        create_wboit_pipeline(&device, &pipeline_layout, &shader, &[vertex::layout()], &[]);
    let instance_wboit_pipeline = wboit_supported.then(|| {
        create_wboit_pipeline(
            &device,
            &instance_pipeline_layout,
            &instance_shader,
            &[super::instance::layout()],
            &[],
        )
    });
    let compact_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("blockscope gpu compact shader"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("compact.wgsl"),
                include_str!("atlas.wgsl"),
                include_str!("opaque.wgsl")
            )
            .into(),
        ),
    });
    let compact_pipelines =
        super::compact::create_pipelines(&device, &compact_pipeline_layout, &compact_shader);
    let compact_wboit_pipelines = wboit_supported.then(|| {
        super::compact::create_wboit_pipelines(&device, &compact_pipeline_layout, &compact_shader)
    });
    let instanced_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("blockscope gpu instanced shader"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("instanced.wgsl"),
                include_str!("atlas.wgsl"),
                include_str!("opaque.wgsl")
            )
            .into(),
        ),
    });
    let instanced_pipelines = super::state_table::create_pipelines(
        &device,
        &instanced_pipeline_layout,
        &instanced_shader,
    );
    let wboit_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("blockscope gpu wboit composite shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("wboit.wgsl").into()),
    });
    let wboit_composite_pipeline =
        create_composite_pipeline(&device, &wboit_composite_pipeline_layout, &wboit_shader);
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
        instance_pipeline,
        instance_wboit_pipeline,
        compact_pipelines,
        compact_wboit_pipelines,
        instanced_pipelines,
        translucent_pipeline,
        wboit_pipeline,
        wboit_composite_pipeline,
        wboit_supported,
        timestamp_supported,
        timestamp_period_ns,
        working_set_bytes,
        errors,
    })
}

pub(super) fn render(
    scene: &Scene,
    mesh: &Mesh,
    camera: &Camera,
    options: &RenderOptions,
    textures: Option<&TextureSet>,
) -> Result<RenderOutput, GpuFailure> {
    let mut session = super::GpuRenderSession::new_with_camera(scene, camera, options, textures)?;
    session.render_pages_inner(&mesh.pages)?;
    session.finish_inner()
}

pub(super) type ErrorSlot = Arc<Mutex<Option<String>>>;

pub(super) fn take_error(errors: &ErrorSlot) -> Option<String> {
    errors.lock().ok().and_then(|mut slot| slot.take())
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
    let timestamp_supported = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let required_features = if timestamp_supported {
        wgpu::Features::TIMESTAMP_QUERY
    } else {
        wgpu::Features::empty()
    };

    let limits = adapter.limits();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("blockscope gpu device"),
        required_features,
        required_limits: limits,
        default_queue: wgpu::QueueDescriptor { label: None },
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .map_err(|error| {
        GpuFailure::Unavailable(RenderError::unavailable(format!(
            "cannot create GPU device: {error}"
        )))
    })?;

    let errors = Arc::new(Mutex::new(None));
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

fn request_adapter() -> Result<wgpu::Adapter, GpuFailure> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    request_adapter_from(&instance)
}

fn request_adapter_from(instance: &wgpu::Instance) -> Result<wgpu::Adapter, GpuFailure> {
    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .map_err(|error| {
        GpuFailure::Unavailable(RenderError::unavailable(format!("no GPU adapter: {error}")))
    })
}

fn wboit_supported(adapter: &wgpu::Adapter) -> bool {
    let features = adapter.get_texture_format_features(WBOIT_FORMAT);
    features
        .allowed_usages
        .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
        && features
            .flags
            .contains(wgpu::TextureFormatFeatureFlags::BLENDABLE)
}

fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    label: &str,
    blend: Option<wgpu::BlendState>,
    depth_write_enabled: bool,
    buffers: &[wgpu::VertexBufferLayout<'static>],
) -> wgpu::RenderPipeline {
    let buffers: Vec<Option<wgpu::VertexBufferLayout<'static>>> =
        buffers.iter().cloned().map(Some).collect();
    let targets = [Some(wgpu::ColorTargetState {
        format: COLOR_FORMAT,
        blend,
        write_mask: wgpu::ColorWrites::ALL,
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &buffers,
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
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(depth_write_enabled),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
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

pub(super) fn clear_targets(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    background: crate::Background,
) {
    // The color attachment holds premultiplied alpha, so a solid background is
    // scaled by its own alpha before clearing.
    let clear = match background {
        crate::Background::Transparent => wgpu::Color::TRANSPARENT,
        crate::Background::Solid(color) => {
            let alpha = f64::from(color.a) / 255.0;
            wgpu::Color {
                r: f64::from(color.r) / 255.0 * alpha,
                g: f64::from(color.g) / 255.0 * alpha,
                b: f64::from(color.b) / 255.0 * alpha,
                a: alpha,
            }
        }
    };
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu clear"),
    });
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("blockscope gpu clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(clear),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    queue.submit(Some(encoder.finish()));
}

pub(super) fn vertex_buffer(
    device: &wgpu::Device,
    vertices: &[GpuVertex],
) -> Result<wgpu::Buffer, GpuFailure> {
    let bytes = std::mem::size_of_val(vertices) as u64;
    if bytes > device.limits().max_buffer_size {
        return Err(GpuFailure::Failed(RenderError::gpu(format!(
            "vertex batch needs {bytes} bytes, GPU buffer limit is {}",
            device.limits().max_buffer_size
        ))));
    }
    Ok(
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope gpu vertices"),
            contents: bytemuck::cast_slice(vertices),
            usage: wgpu::BufferUsages::VERTEX,
        }),
    )
}

pub(super) fn create_wboit_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    buffers: &[wgpu::VertexBufferLayout<'static>],
    constants: &[(&str, f64)],
) -> wgpu::RenderPipeline {
    let buffers: Vec<Option<wgpu::VertexBufferLayout<'static>>> =
        buffers.iter().cloned().map(Some).collect();
    let targets = [
        Some(wgpu::ColorTargetState {
            format: WBOIT_FORMAT,
            blend: Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
            }),
            write_mask: wgpu::ColorWrites::ALL,
        }),
        Some(wgpu::ColorTargetState {
            format: WBOIT_FORMAT,
            blend: Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
            }),
            write_mask: wgpu::ColorWrites::ALL,
        }),
    ];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("blockscope gpu wboit"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            // Pipeline constants select the face group on the compact
            // layout; the full-record layout passes none.
            compilation_options: wgpu::PipelineCompilationOptions {
                constants,
                zero_initialize_workgroup_memory: true,
            },
            buffers: &buffers,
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
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: 1,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_wboit"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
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

/// One resident buffer and the instance ranges to draw from it.
pub(super) struct InstanceBatch<'a> {
    pub(super) buffer: &'a wgpu::Buffer,
    pub(super) ranges: &'a [(u32, u32)],
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_instances(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    atlas_bind_group: &wgpu::BindGroup,
    camera_bind_group: &wgpu::BindGroup,
    buffer: &wgpu::Buffer,
    instance_count: usize,
) {
    let count = u32::try_from(instance_count).unwrap_or(u32::MAX);
    let ranges = [(0, count)];
    let batch = InstanceBatch {
        buffer,
        ranges: &ranges,
    };
    draw_instance_batches(
        device,
        queue,
        color,
        depth,
        pipeline,
        atlas_bind_group,
        camera_bind_group,
        &[batch],
    );
}

/// Draw many region buffers and face-group ranges in one render pass. The
/// per-region vertex layout is identical, so the pass only switches the vertex
/// buffer between regions instead of submitting one command buffer per region.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_instance_batches(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    atlas_bind_group: &wgpu::BindGroup,
    camera_bind_group: &wgpu::BindGroup,
    batches: &[InstanceBatch<'_>],
) {
    if batches
        .iter()
        .all(|batch| batch.ranges.iter().all(|(_, count)| *count == 0))
    {
        return;
    }
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu instance draw"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu instance"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, atlas_bind_group, &[]);
        pass.set_bind_group(1, camera_bind_group, &[]);
        for batch in batches {
            pass.set_vertex_buffer(0, batch.buffer.slice(..));
            for &(first, count) in batch.ranges {
                if count == 0 {
                    continue;
                }
                pass.draw(0..6, first..first.saturating_add(count));
            }
        }
    }
    queue.submit(Some(encoder.finish()));
}

/// One visible face-group range of a compact region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CompactRange {
    pub(super) first: u32,
    pub(super) count: u32,
    pub(super) group: usize,
}

/// Timestamp slots written by an interactive frame.
pub(super) const TIMESTAMP_SLOTS: u32 = 4;
pub(super) const TIMESTAMP_OPAQUE_BEGIN: u32 = 0;
pub(super) const TIMESTAMP_OPAQUE_END: u32 = 1;
pub(super) const TIMESTAMP_TRANSLUCENT_BEGIN: u32 = 2;
pub(super) const TIMESTAMP_TRANSLUCENT_END: u32 = 3;

/// Per-session timestamp queries and the resolve buffer. One set is reused
/// every frame; the previous frame's results are read on the next wait.
///
/// `read` takes `&self` because the caller only has a shared reference while
/// waiting on the GPU. The cached results live behind a mutex so that is
/// sound; the buffer mapping itself only needs `&Device`.
pub(super) struct FrameTimer {
    pub(super) query_set: wgpu::QuerySet,
    pub(super) resolve_buffer: wgpu::Buffer,
    pub(super) readback_buffer: wgpu::Buffer,
    pub(super) period_ns: f32,
    state: Mutex<TimerState>,
}

#[derive(Default)]
struct TimerState {
    /// Raw tick pairs from the most recent resolved frame, or `None` until
    /// the first resolve completes.
    resolved: Option<[u64; TIMESTAMP_SLOTS as usize]>,
    /// A resolve was submitted and not yet read.
    pending: bool,
}

impl FrameTimer {
    pub(super) fn new(device: &wgpu::Device, period_ns: f32) -> Self {
        let query_set = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("blockscope gpu frame timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: TIMESTAMP_SLOTS,
        });
        let bytes = (wgpu::QUERY_SIZE * TIMESTAMP_SLOTS) as u64;
        let resolve_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blockscope gpu timestamp resolve"),
            size: bytes,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blockscope gpu timestamp readback"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            query_set,
            resolve_buffer,
            readback_buffer,
            period_ns,
            state: Mutex::new(TimerState::default()),
        }
    }

    pub(super) fn has_pending_resolve(&self) -> bool {
        self.state.lock().is_ok_and(|state| state.pending)
    }

    pub(super) fn timestamp_writes(
        &self,
        begin: Option<u32>,
        end: Option<u32>,
    ) -> wgpu::RenderPassTimestampWrites<'_> {
        wgpu::RenderPassTimestampWrites {
            query_set: &self.query_set,
            beginning_of_pass_write_index: begin,
            end_of_pass_write_index: end,
        }
    }

    /// Resolve the queries and copy them to the readback buffer. Submit this
    /// after every pass of the frame has been recorded.
    pub(super) fn resolve(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.resolve_query_set(&self.query_set, 0..TIMESTAMP_SLOTS, &self.resolve_buffer, 0);
        encoder.copy_buffer_to_buffer(
            &self.resolve_buffer,
            0,
            &self.readback_buffer,
            0,
            (wgpu::QUERY_SIZE * TIMESTAMP_SLOTS) as u64,
        );
        if let Ok(mut state) = self.state.lock() {
            state.pending = true;
        }
    }

    /// Read the resolved ticks. Blocks until the copy completes. Returns the
    /// previous frame's result because the resolve is submitted at the end of
    /// the frame it measures.
    pub(super) fn read(&self, device: &wgpu::Device) -> Result<(), String> {
        let (sender, receiver) = mpsc::channel();
        let slice = self.readback_buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| format!("timestamp readback wait failed: {error}"))?;
        // Another thread polling the shared device can own this callback.
        receiver
            .recv()
            .map_err(|e| format!("timestamp callback failed: {e}"))?
            .map_err(|e| format!("timestamp readback failed: {e}"))?;
        let mut ticks = [0u64; TIMESTAMP_SLOTS as usize];
        {
            let view = slice
                .get_mapped_range()
                .map_err(|error| format!("timestamp map failed: {error}"))?;
            for (index, tick) in ticks.iter_mut().enumerate() {
                let bytes: [u8; 8] = view[index * 8..index * 8 + 8].try_into().unwrap();
                *tick = u64::from_le_bytes(bytes);
            }
        }
        self.readback_buffer.unmap();
        if let Ok(mut state) = self.state.lock() {
            state.resolved = Some(ticks);
            state.pending = false;
        }
        Ok(())
    }

    /// Microseconds between two resolved slots, clamped at zero.
    pub(super) fn elapsed_us(&self, begin: u32, end: u32) -> u64 {
        let Ok(state) = self.state.lock() else {
            return 0;
        };
        let Some(ticks) = state.resolved else {
            return 0;
        };
        let delta = ticks[end as usize].saturating_sub(ticks[begin as usize]);
        let ns = delta as f64 * f64::from(self.period_ns);
        (ns / 1000.0) as u64
    }
}

/// Submit a pass that only writes one timestamp slot. Used to bracket the
/// translucent draws, which submit their own encoders and cannot carry the
/// query writes themselves.
pub(super) fn write_timestamp_marker(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    timer: &FrameTimer,
    slot: u32,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu timestamp marker"),
    });
    let timestamp_writes = timer.timestamp_writes(Some(slot), None);
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("blockscope gpu timestamp marker"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: Some(timestamp_writes),
        occlusion_query_set: None,
        multiview_mask: None,
    });
    queue.submit(Some(encoder.finish()));
}

/// Resolve the frame's timestamps and copy them for readback.
pub(super) fn resolve_timestamps(device: &wgpu::Device, queue: &wgpu::Queue, timer: &FrameTimer) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu timestamp resolve"),
    });
    timer.resolve(&mut encoder);
    queue.submit(Some(encoder.finish()));
}

/// Record every compact region draw into one encoder and submit once.
///
/// Compact regions share the atlas, camera, and face-shade bind groups. The
/// region origin bind group is rebound per region with a dynamic offset, and
/// the vertex buffer is rebound per region. Each visible face group is one
/// draw with its own pipeline. The fallback buffer, when present, is drawn
/// once after the regions through the full-record instance pipeline.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_compact_regions(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    atlas_bind_group: &wgpu::BindGroup,
    camera_bind_group: &wgpu::BindGroup,
    region_uniforms: &super::frame::RegionUniforms,
    face_shade_bind_group: &wgpu::BindGroup,
    regions: &[super::frame::ResidentRegion],
    draws: &[(usize, Vec<CompactRange>)],
    compact_pipelines: &[wgpu::RenderPipeline],
    instance_pipeline: &wgpu::RenderPipeline,
    fallback: Option<&super::frame::FallbackBatch>,
    forward: [f64; 3],
    timer: Option<&FrameTimer>,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu compact region draw"),
    });
    {
        let timestamp_writes = timer.map(|timer| {
            timer.timestamp_writes(Some(TIMESTAMP_OPAQUE_BEGIN), Some(TIMESTAMP_OPAQUE_END))
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu compact regions"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, atlas_bind_group, &[]);
        pass.set_bind_group(1, camera_bind_group, &[]);
        pass.set_bind_group(3, face_shade_bind_group, &[]);
        for (index, ranges) in draws {
            let region = &regions[*index];
            let offset = *index as u32 * region_uniforms.stride;
            pass.set_bind_group(2, &region_uniforms.bind_group, &[offset]);
            pass.set_vertex_buffer(0, region.compact.slice(..));
            for range in ranges {
                pass.set_pipeline(&compact_pipelines[range.group]);
                pass.draw(0..6, range.first..range.first.saturating_add(range.count));
            }
        }
        if let Some(fallback) = fallback {
            pass.set_pipeline(instance_pipeline);
            pass.set_vertex_buffer(0, fallback.buffer.slice(..));
            for (group, &(first, count)) in fallback.ranges.iter().enumerate() {
                if count == 0 || !super::instance::face_visible(group, forward) {
                    continue;
                }
                pass.draw(0..6, first..first.saturating_add(count));
            }
        }
    }
    queue.submit(Some(encoder.finish()));
}

/// Record every translucent compact region draw into the WBOIT accumulate
/// and reveal targets and submit once.
///
/// Same loop as [`draw_compact_regions`]: atlas, camera, and face-shade bind
/// groups are shared, the region origin is rebound per region with a dynamic
/// offset, and each visible face group is one draw through its compact WBOIT
/// pipeline. The translucent fallback buffer, when present, is drawn after
/// the regions through the full-record WBOIT pipeline. Depth is tested but
/// not written, so opaque geometry occludes translucent quads and translucent
/// quads never occlude each other.
///
/// Draw resident pages out of one shared arena in a single render pass.
///
/// The arena is bound once. Each page is addressed through its region
/// uniform slot (dynamic offset) and each visible face group is one draw
/// with its own pipeline; `CompactRange::first` is already absolute in the
/// arena so no vertex buffer is rebound between pages. Returns the number
/// of `set_vertex_buffer` calls recorded, which is always 1.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_compact_pages(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    atlas_bind_group: &wgpu::BindGroup,
    camera_bind_group: &wgpu::BindGroup,
    region_uniforms: &super::frame::RegionUniforms,
    face_shade_bind_group: &wgpu::BindGroup,
    arena: &wgpu::Buffer,
    draws: &[(usize, Vec<CompactRange>)],
    compact_pipelines: &[wgpu::RenderPipeline],
) -> u64 {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu compact page draw"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu compact pages"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, atlas_bind_group, &[]);
        pass.set_bind_group(1, camera_bind_group, &[]);
        pass.set_bind_group(3, face_shade_bind_group, &[]);
        pass.set_vertex_buffer(0, arena.slice(..));
        for (slot, ranges) in draws {
            let offset = *slot as u32 * region_uniforms.stride;
            pass.set_bind_group(2, &region_uniforms.bind_group, &[offset]);
            for range in ranges {
                pass.set_pipeline(&compact_pipelines[range.group]);
                pass.draw(0..6, range.first..range.first.saturating_add(range.count));
            }
        }
    }
    queue.submit(Some(encoder.finish()));
    1
}

/// Record every translucent compact region draw into the WBOIT accumulate
/// and reveal targets and submit once.
///
/// Same loop as [`draw_compact_regions`]: atlas, camera, and face-shade bind
/// groups are shared, the region origin is rebound per region with a dynamic
/// offset, and each visible face group is one draw through its compact WBOIT
/// pipeline. The translucent fallback buffer, when present, is drawn after
/// the regions through the full-record WBOIT pipeline. Depth is tested but
/// not written, so opaque geometry occludes translucent quads and translucent
/// quads never occlude each other.
///
/// The pass carries no timestamp writes: the caller brackets the translucent
/// span, including the composite, with marker passes.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_compact_regions_wboit(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    accum: &wgpu::TextureView,
    reveal: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    atlas_bind_group: &wgpu::BindGroup,
    camera_bind_group: &wgpu::BindGroup,
    region_uniforms: &super::frame::RegionUniforms,
    face_shade_bind_group: &wgpu::BindGroup,
    regions: &[super::frame::TranslucentRegion],
    draws: &[(usize, Vec<CompactRange>)],
    compact_wboit_pipelines: &[wgpu::RenderPipeline],
    instance_wboit_pipeline: &wgpu::RenderPipeline,
    fallback: Option<&super::frame::FallbackBatch>,
    forward: [f64; 3],
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu compact wboit draw"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu compact wboit"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: accum,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(wgpu::RenderPassColorAttachment {
                    view: reveal,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                }),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, atlas_bind_group, &[]);
        pass.set_bind_group(1, camera_bind_group, &[]);
        pass.set_bind_group(3, face_shade_bind_group, &[]);
        for (index, ranges) in draws {
            let offset = *index as u32 * region_uniforms.stride;
            pass.set_bind_group(2, &region_uniforms.bind_group, &[offset]);
            pass.set_vertex_buffer(0, regions[*index].buffer.slice(..));
            for range in ranges {
                pass.set_pipeline(&compact_wboit_pipelines[range.group]);
                pass.draw(0..6, range.first..range.first.saturating_add(range.count));
            }
        }
        if let Some(fallback) = fallback {
            pass.set_pipeline(instance_wboit_pipeline);
            pass.set_vertex_buffer(0, fallback.buffer.slice(..));
            for (group, &(first, count)) in fallback.ranges.iter().enumerate() {
                if count == 0 || !super::instance::face_visible(group, forward) {
                    continue;
                }
                pass.draw(0..6, first..first.saturating_add(count));
            }
        }
    }
    queue.submit(Some(encoder.finish()));
}

/// One consecutive run of instances sharing a state inside a region.
#[derive(Debug, Clone, Copy)]
pub(super) struct StateRun {
    pub(super) first: u32,
    pub(super) count: u32,
    pub(super) quads: u32,
}

/// Record every state-instanced region draw into one encoder and submit once.
///
/// Instances are sorted by state inside each region. Each run becomes one
/// draw of `instances * quads_per_state` invocations; the shader recovers
/// the block and the quad from `instance_index` and rejects quads outside
/// the pipeline's face group. The arena fallback for unclaimed quads is
/// drawn once after the regions, exactly as in the compact path.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_instanced_regions(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    atlas_bind_group: &wgpu::BindGroup,
    camera_bind_group: &wgpu::BindGroup,
    region_bind_group: &wgpu::BindGroup,
    region_stride: u32,
    face_shade_bind_group: &wgpu::BindGroup,
    state_bind_group: &wgpu::BindGroup,
    regions: &[super::frame::StateRegion],
    draws: &[(usize, Vec<StateRun>)],
    instanced_pipelines: &[wgpu::RenderPipeline],
    instance_pipeline: &wgpu::RenderPipeline,
    fallback: Option<&super::frame::FallbackBatch>,
    forward: [f64; 3],
    timer: Option<&FrameTimer>,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu instanced region draw"),
    });
    {
        let timestamp_writes = timer.map(|timer| {
            timer.timestamp_writes(Some(TIMESTAMP_OPAQUE_BEGIN), Some(TIMESTAMP_OPAQUE_END))
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu instanced regions"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, atlas_bind_group, &[]);
        pass.set_bind_group(1, camera_bind_group, &[]);
        pass.set_bind_group(3, face_shade_bind_group, &[]);
        pass.set_bind_group(4, state_bind_group, &[]);
        for (index, runs) in draws {
            let region = &regions[*index];
            let offset = *index as u32 * region_stride;
            pass.set_bind_group(2, region_bind_group, &[offset]);
            pass.set_vertex_buffer(0, region.instances.slice(..));
            for run in runs {
                // The vertex buffer is sliced to the run so `instance_index`
                // starts at zero and the shader derives block and quad from
                // it directly. Every pipeline is submitted for the run; the
                // shader drops quads whose face group differs.
                let start = u64::from(run.first)
                    * std::mem::size_of::<super::state_table::InstanceRecord>() as u64;
                pass.set_vertex_buffer(0, region.instances.slice(start..));
                let total = run.count * run.quads;
                for pipeline in instanced_pipelines {
                    pass.set_pipeline(pipeline);
                    pass.draw(0..6, 0..total);
                }
            }
        }
        if let Some(fallback) = fallback {
            pass.set_pipeline(instance_pipeline);
            pass.set_vertex_buffer(0, fallback.buffer.slice(..));
            for (group, &(first, count)) in fallback.ranges.iter().enumerate() {
                if count == 0 || !super::instance::face_visible(group, forward) {
                    continue;
                }
                pass.draw(0..6, first..first.saturating_add(count));
            }
        }
    }
    queue.submit(Some(encoder.finish()));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
    buffer: &wgpu::Buffer,
    vertex_count: usize,
    translucent: bool,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu draw"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(if translucent {
                "blockscope gpu translucent"
            } else {
                "blockscope gpu opaque"
            }),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..vertex_count as u32, 0..1);
    }
    queue.submit(Some(encoder.finish()));
}

pub(super) fn clear_wboit_targets(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    accum: &wgpu::TextureView,
    reveal: &wgpu::TextureView,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu wboit clear"),
    });
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("blockscope gpu wboit clear"),
        color_attachments: &[
            Some(wgpu::RenderPassColorAttachment {
                view: accum,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            }),
            Some(wgpu::RenderPassColorAttachment {
                view: reveal,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            }),
        ],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    queue.submit(Some(encoder.finish()));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_wboit(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    accum: &wgpu::TextureView,
    reveal: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
    buffer: &wgpu::Buffer,
    vertex_count: usize,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu wboit draw"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu wboit"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: accum,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(wgpu::RenderPassColorAttachment {
                    view: reveal,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                }),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..vertex_count as u32, 0..1);
    }
    queue.submit(Some(encoder.finish()));
}

pub(super) fn composite_wboit(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu wboit composite"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu wboit composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
    queue.submit(Some(encoder.finish()));
}

pub(super) fn create_readback_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("blockscope gpu readback"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    })
}

/// Copy the color target into `buffer`, map it, and hand the mapped bytes to
/// `resolve`. The caller owns the buffer so a frame session can reuse it.
#[allow(clippy::too_many_arguments)]
pub(super) fn read_back<T>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::Texture,
    buffer: &wgpu::Buffer,
    width: u32,
    height: u32,
    row_stride: u32,
    resolve: impl FnOnce(&[u8]) -> T,
) -> Result<T, GpuFailure> {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu readback"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: color,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row_stride),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));

    let slice = buffer.slice(..);
    let (sender, receiver) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .map_err(|error| {
            GpuFailure::Failed(RenderError::gpu(format!("GPU poll failed: {error}")))
        })?;
    match receiver.recv() {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            return Err(GpuFailure::Failed(RenderError::gpu(format!(
                "GPU readback mapping failed: {error}"
            ))));
        }
        Err(error) => {
            return Err(GpuFailure::Failed(RenderError::gpu(format!(
                "GPU readback callback failed: {error}"
            ))));
        }
    }

    let data = slice.get_mapped_range().map_err(|error| {
        GpuFailure::Failed(RenderError::gpu(format!(
            "GPU readback view failed: {error}"
        )))
    })?;
    let result = resolve(&data);
    drop(data);
    buffer.unmap();
    Ok(result)
}

pub(super) fn align_to(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}
