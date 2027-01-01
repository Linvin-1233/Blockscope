use super::*;
impl Preview {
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
        let rolling = mode == Layers::Stacked;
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
        let deep = mode == Layers::Mixed || (metal && details);
        let layers = if rolling {
            include_str!("../shaders/drag_stacked.wgsl")
        } else if deep {
            include_str!("../shaders/drag_deep.wgsl")
        } else if metal {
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
                    if compute {
                        ""
                    } else {
                        include_str!("../shaders/drag_fragment.wgsl")
                    },
                    if !deep && !rolling {
                        ""
                    } else if metal && details && compute {
                        include_str!("../shaders/drag_private_metal.wgsl")
                    } else if APPLE_SILICON || !compute {
                        include_str!("../shaders/drag_private.wgsl")
                    } else {
                        include_str!("../shaders/drag_shared.wgsl")
                    },
                    include_str!("../shaders/drag_details.wgsl"),
                    include_str!("../shaders/drag_budget.wgsl"),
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
                ("GLASS_DETAILS", f64::from(mode == Layers::Mixed)),
                (
                    "OVERSIZED",
                    f64::from(!matches!(mode, Layers::Dense | Layers::Standard)),
                ),
                (
                    "DENSE_GRID",
                    f64::from(
                        matches!(
                            mode,
                            Layers::Dense | Layers::Oversized | Layers::OpaqueDetails
                        ) && !sparse
                            && !deep,
                    ),
                ),
                ("ROLLING", f64::from(rolling)),
                ("METAL_DENSE", f64::from(metal && rolling)),
                #[cfg(test)]
                ("MEASURE_WORK", 1.),
                ("SPARSE", f64::from(sparse)),
                (
                    "ROWS",
                    f64::from(matches!(mode, Layers::Rows | Layers::OpaqueRows)),
                ),
                ("OPAQUE_BLOCKS", f64::from(mode == Layers::OpaqueRows)),
                ("OVERVIEW", f64::from(overview)),
                ("NEAREST_ONLY", f64::from(nearest_only)),
                ("GROUP_X", f64::from(group(mode)[0])),
                ("GROUP_Y", f64::from(group(mode)[1])),
            ],
            zero_initialize_workgroup_memory: false,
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
