//! Measurement-only draw-call pricing.
//!
//! Run alone; it shares the process-wide GPU context with the other probes:
//!
//! ```text
//! cargo test --release -p blockscope-render --features gpu --lib draw_call_probe -- \
//!     --ignored --nocapture --test-threads=1
//! ```
//!
//! The block-granularity ladder trades 10.8M submitted quads for 2,144,890
//! draw calls, and nothing in the repository prices a draw call on this
//! backend. This probe issues `n` draws of one fixed instance range against
//! one bound vertex buffer, in two variants:
//!
//! * `plain` — the dynamic-offset bind group is set once per pass.
//! * `dynamic` — it is re-set before every draw, as a per-block origin
//!   uniform would be.
//!
//! Each `n` is measured twice, with one and with 64 instances per draw, so the
//! per-draw overhead can be separated from the per-quad work. A submits-only
//! control with the same submission count is subtracted, so submission and
//! pass overhead does not leak into the per-draw figure.

use super::backend;
use super::overlap_probe::Stamps;
use super::upload_probe::{median, wait};
use std::time::Instant;

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const BATCH: usize = 4096;
const REPEATS: usize = 3;
const COUNTS: [usize; 6] = [1, 100, 1_000, 10_000, 100_000, 1_000_000];
const INSTANCES: [u32; 2] = [1, 64];
const UNIFORM_STRIDE: u32 = 256;
const UNIFORM_SLOTS: u32 = 1024;

const SHADER: &str = r#"
struct Out {
    @builtin(position) position: vec4<f32>,
};

@group(0) @binding(0) var<uniform> origin: vec4<f32>;

@vertex
fn vs_main(@location(0) corner: vec4<f32>, @builtin(instance_index) instance: u32) -> Out {
    var out: Out;
    let cell = instance % 1024u;
    let x = f32(cell % 32u) / 32.0 * 1.8 - 0.9;
    let y = f32(cell / 32u) / 32.0 * 1.8 - 0.9;
    out.position = vec4<f32>(
        x + corner.x * 0.002 + origin.x * 0.0001,
        y + corner.y * 0.002 + origin.y * 0.0001,
        0.5,
        1.0,
    );
    return out;
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(0.25, 0.5, 0.75, 1.0);
}
"#;

struct Target {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    vertex: wgpu::Buffer,
    color: wgpu::TextureView,
}

fn target(device: &wgpu::Device, queue: &wgpu::Queue) -> Target {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("draw call probe shader"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("draw call probe layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("draw call probe pipeline layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let buffers = vec![Some(wgpu::VertexBufferLayout {
        array_stride: 16,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 0,
            shader_location: 0,
        }],
    })];
    let targets = [Some(wgpu::ColorTargetState {
        format: wgpu::TextureFormat::Rgba8Unorm,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    })];
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("draw call probe"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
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
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: 1,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    });

    let uniform = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("draw call probe origins"),
        size: u64::from(UNIFORM_STRIDE) * u64::from(UNIFORM_SLOTS),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("draw call probe origins"),
        layout: &layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &uniform,
                offset: 0,
                size: wgpu::BufferSize::new(16),
            }),
        }],
    });

    // Six vertices per quad, like the compact record path's instanced draw.
    let corners: [[f32; 4]; 6] = [
        [0.0, 0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [1.0, 0.0, 0.0, 1.0],
        [1.0, 1.0, 0.0, 1.0],
    ];
    let vertex = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("draw call probe corners"),
        size: 96,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&vertex, 0, bytemuck::cast_slice(&corners));
    queue.submit([]);
    let color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("draw call probe color"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    Target {
        pipeline,
        bind_group,
        vertex,
        color: color.create_view(&wgpu::TextureViewDescriptor::default()),
    }
}

struct Run {
    wall_us: u64,
    cpu_us: u64,
    gpu_us: u64,
}

/// `draws` false records the same passes and submissions with no draw, which
/// is the control subtracted from the per-draw figure.
#[allow(clippy::too_many_arguments)]
fn run(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    stamps: &Stamps,
    target: &Target,
    count: usize,
    instances: u32,
    dynamic: bool,
    draws: bool,
) -> Run {
    let submits = count.div_ceil(BATCH).max(1);
    let per_batch = count.div_ceil(submits);
    let descriptor = wgpu::CommandEncoderDescriptor {
        label: Some("draw call probe"),
    };
    let started = Instant::now();
    let mut cpu_us = 0;
    let mut issued = 0;
    for batch in 0..submits {
        let encode_started = Instant::now();
        let mut encoder = device.create_command_encoder(&descriptor);
        if batch == 0 {
            stamps.mark(&mut encoder, &target.color, 0);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("draw call probe pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if draws {
                pass.set_pipeline(&target.pipeline);
                pass.set_vertex_buffer(0, target.vertex.slice(..));
                pass.set_bind_group(0, &target.bind_group, &[0]);
                let batch_draws = per_batch.min(count - issued);
                for index in 0..batch_draws {
                    if dynamic {
                        let offset = ((issued + index) as u32 % UNIFORM_SLOTS) * UNIFORM_STRIDE;
                        pass.set_bind_group(0, &target.bind_group, &[offset]);
                    }
                    pass.draw(0..6, 0..instances);
                }
                issued += batch_draws;
            }
        }
        if batch + 1 == submits {
            stamps.mark(&mut encoder, &target.color, 1);
        }
        queue.submit(Some(encoder.finish()));
        cpu_us += encode_started.elapsed().as_micros() as u64;
    }
    wait(device);
    let wall_us = started.elapsed().as_micros() as u64;
    let mut encoder = device.create_command_encoder(&descriptor);
    stamps.resolve(&mut encoder);
    queue.submit(Some(encoder.finish()));
    Run {
        wall_us,
        cpu_us,
        gpu_us: stamps.elapsed_us(device, 0, 1),
    }
}

#[test]
#[ignore = "measurement only"]
fn draw_call_cost() {
    let Ok(context) = backend::shared_context() else {
        eprintln!("no hardware adapter; nothing measured");
        return;
    };
    let device = &context.device;
    let queue = &context.queue;
    if !context.timestamp_supported {
        eprintln!("no timestamp support; nothing measured");
        return;
    }
    let stamps = Stamps::new(device, context.timestamp_period_ns);
    let target = target(device, queue);
    // One untimed pass so pipeline compilation does not land in a measurement.
    run(device, queue, &stamps, &target, 1_000, 1, false, true);

    for count in COUNTS {
        let mut control_gpu = Vec::with_capacity(REPEATS);
        for _ in 0..REPEATS {
            control_gpu.push(run(device, queue, &stamps, &target, count, 1, false, false).gpu_us);
        }
        let control = median(&control_gpu);
        for instances in INSTANCES {
            for dynamic in [false, true] {
                let mut walls = Vec::with_capacity(REPEATS);
                let mut cpus = Vec::with_capacity(REPEATS);
                let mut gpus = Vec::with_capacity(REPEATS);
                for _ in 0..REPEATS {
                    let result = run(
                        device, queue, &stamps, &target, count, instances, dynamic, true,
                    );
                    walls.push(result.wall_us);
                    cpus.push(result.cpu_us);
                    gpus.push(result.gpu_us);
                }
                let gpu = median(&gpus);
                let per_draw = gpu.saturating_sub(control) as f64 / count as f64;
                eprintln!(
                    "draw_call count={count} instances={instances} dynamic={dynamic} repeats={REPEATS} submits={} wall_us_p50={} cpu_us_p50={} gpu_us_p50={gpu} control_gpu_us_p50={control} gpu_us_per_draw={per_draw:.3}",
                    count.div_ceil(BATCH).max(1),
                    median(&walls),
                    median(&cpus),
                );
            }
        }
    }
}
