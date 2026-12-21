//! Measurement-only: compute culling plus compaction into one indirect draw.
//!
//! Run alone; it shares the process-wide GPU context with the other probes:
//!
//! ```text
//! cargo test --release -p blockscope-render --features gpu --lib cull_probe -- \
//!     --ignored --nocapture --test-threads=1
//! ```
//!
//! The draw-call probe prices a draw call at 0.077 us, so the block-granularity
//! ladder's 2,144,890 draws cannot replace about 76 ms of drawing. The only
//! surviving shape is a compute pass that culls and compacts the visible quads
//! into one contiguous buffer, consumed by a single indirect draw. This probe
//! prices that shape at production scale: 20,149,455 input quads, a per-block
//! visibility mask that keeps about 4.03 million of them.
//!
//! Two compaction variants are measured, because the counter is the obvious
//! bottleneck: one global atomic, and one atomic per workgroup with a shared
//! base. Each is verified before timing: the survivor count must equal the
//! mask's arithmetic, and a sample of the compacted records must hold unique
//! quad indices from visible blocks only.
//!
//! The draw here uses a synthetic shader, so its absolute cost is not the
//! production draw cost. What transfers is the ratio between drawing every
//! quad and drawing only the survivors, plus the compaction cost that has to
//! be paid to get there.

use super::backend;
use super::overlap_probe::Stamps;
use super::upload_probe::{median, wait};
use std::time::Instant;

const WORKGROUP: u32 = 64;
const REPEATS: usize = 5;
/// The production drawn-quad count at the last measured camera.
const QUADS: u64 = 20_149_455;
const QUADS_PER_BLOCK: u64 = 4096;
/// One dispatch covers `max_compute_workgroups_per_dimension * 64` quads.
const CHUNK_QUADS: u64 = 65_535 * 64;
const KEEP_EVERY: u64 = 5;
const SAMPLE_RECORDS: u64 = 65_536;

const COMPUTE: &str = r#"
@group(0) @binding(0) var<storage, read> records: array<u32>;
@group(0) @binding(1) var<storage, read> mask: array<u32>;
@group(0) @binding(2) var<storage, read_write> compacted: array<u32>;
@group(0) @binding(3) var<storage, read_write> args: array<atomic<u32>>;

const QUADS_PER_BLOCK: u32 = 4096u;
const CHUNK_QUADS: u32 = 4194240u;

@compute @workgroup_size(64)
fn cull_atomic(@builtin(global_invocation_id) id: vec3<u32>) {
    let quad = id.y * CHUNK_QUADS + id.x;
    if (quad * 8u >= arrayLength(&records)) {
        return;
    }
    let block = quad / QUADS_PER_BLOCK;
    if (((mask[block / 32u] >> (block % 32u)) & 1u) == 0u) {
        return;
    }
    let slot = atomicAdd(&args[1], 1u);
    let src = quad * 8u;
    let dst = slot * 8u;
    for (var i = 0u; i < 8u; i = i + 1u) {
        compacted[dst + i] = records[src + i];
    }
}

var<workgroup> wg_count: atomic<u32>;
var<workgroup> wg_base: u32;

@compute @workgroup_size(64)
fn cull_workgroup(
    @builtin(global_invocation_id) id: vec3<u32>,
    @builtin(local_invocation_index) local: u32,
) {
    if (local == 0u) {
        atomicStore(&wg_count, 0u);
    }
    workgroupBarrier();
    let quad = id.y * CHUNK_QUADS + id.x;
    var keep = 0u;
    if (quad * 8u < arrayLength(&records)) {
        let block = quad / QUADS_PER_BLOCK;
        keep = (mask[block / 32u] >> (block % 32u)) & 1u;
    }
    var local_slot = 0u;
    if (keep == 1u) {
        local_slot = atomicAdd(&wg_count, 1u);
    }
    workgroupBarrier();
    if (local == 0u) {
        wg_base = atomicAdd(&args[1], atomicLoad(&wg_count));
    }
    workgroupBarrier();
    if (keep == 1u) {
        let dst = (wg_base + local_slot) * 8u;
        let src = quad * 8u;
        for (var i = 0u; i < 8u; i = i + 1u) {
            compacted[dst + i] = records[src + i];
        }
    }
}
"#;

const DRAW: &str = r#"
struct Out {
    @builtin(position) position: vec4<f32>,
};

@vertex
fn vs_main(
    @location(0) data: vec4<f32>,
    @builtin(vertex_index) vertex: u32,
    @builtin(instance_index) instance: u32,
) -> Out {
    var out: Out;
    let corner = vec2<f32>(f32(vertex & 1u), f32((vertex >> 1u) & 1u));
    let cell = instance % 1024u;
    let x = f32(cell % 32u) / 32.0 * 1.8 - 0.9;
    let y = f32(cell / 32u) / 32.0 * 1.8 - 0.9;
    out.position = vec4<f32>(
        x + corner.x * 0.002 + data.x * 0.0001,
        y + corner.y * 0.002 + data.y * 0.0001,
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

struct State {
    compute: [wgpu::ComputePipeline; 2],
    bind_group: wgpu::BindGroup,
    draw: wgpu::RenderPipeline,
    records: wgpu::Buffer,
    compacted: wgpu::Buffer,
    args: wgpu::Buffer,
    color: wgpu::TextureView,
}

fn build(device: &wgpu::Device, queue: &wgpu::Queue, mask: &[u32]) -> State {
    let compute_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("cull probe compute"),
        source: wgpu::ShaderSource::Wgsl(COMPUTE.into()),
    });
    let compute_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("cull probe compute layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let compute_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("cull probe compute pipeline layout"),
        bind_group_layouts: &[Some(&compute_layout)],
        immediate_size: 0,
    });
    let compute = ["cull_atomic", "cull_workgroup"].map(|entry| {
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cull probe compute"),
            layout: Some(&compute_pipeline_layout),
            module: &compute_shader,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        })
    });

    let records = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cull probe records"),
        size: QUADS * 32,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::VERTEX
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let compacted = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cull probe compacted"),
        size: QUADS * 32,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::VERTEX
            | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let args = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cull probe indirect args"),
        size: 16,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::INDIRECT
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let mask_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cull probe mask"),
        size: mask.len() as u64 * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&mask_buffer, 0, bytemuck::cast_slice(mask));

    // Word 0 of every record is its quad index, so a compacted sample can be
    // checked for uniqueness and for membership in a visible block.
    let mut record_data = vec![0u32; (QUADS * 8) as usize];
    for quad in 0..QUADS as usize {
        record_data[quad * 8] = quad as u32;
        record_data[quad * 8 + 1] = (quad as u32).wrapping_mul(2_654_435_761);
    }
    queue.write_buffer(&records, 0, bytemuck::cast_slice(&record_data));
    queue.write_buffer(&args, 0, bytemuck::cast_slice(&[6u32, 0, 0, 0]));
    queue.submit([]);

    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cull probe bind group"),
        layout: &compute_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &records,
                    offset: 0,
                    size: None,
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &mask_buffer,
                    offset: 0,
                    size: None,
                }),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &compacted,
                    offset: 0,
                    size: None,
                }),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &args,
                    offset: 0,
                    size: None,
                }),
            },
        ],
    });

    let draw_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("cull probe draw"),
        source: wgpu::ShaderSource::Wgsl(DRAW.into()),
    });
    let draw_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("cull probe draw layout"),
        bind_group_layouts: &[],
        immediate_size: 0,
    });
    let buffers = vec![Some(wgpu::VertexBufferLayout {
        array_stride: 32,
        step_mode: wgpu::VertexStepMode::Instance,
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
    let draw = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("cull probe draw"),
        layout: Some(&draw_layout),
        vertex: wgpu::VertexState {
            module: &draw_shader,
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
            module: &draw_shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    });

    let color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cull probe color"),
        size: wgpu::Extent3d {
            width: 1280,
            height: 720,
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

    State {
        compute,
        bind_group,
        draw,
        records,
        compacted,
        args,
        color: color.create_view(&wgpu::TextureViewDescriptor::default()),
    }
}

fn reset_counter(queue: &wgpu::Queue, state: &State) {
    queue.write_buffer(&state.args, 0, bytemuck::cast_slice(&[6u32, 0, 0, 0]));
    queue.submit([]);
}

fn run_compute(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    stamps: &Stamps,
    state: &State,
    variant: usize,
) -> (u64, u64, u64) {
    let descriptor = wgpu::CommandEncoderDescriptor {
        label: Some("cull probe compute"),
    };
    let started = Instant::now();
    let encode_started = Instant::now();
    let mut encoder = device.create_command_encoder(&descriptor);
    stamps.mark(&mut encoder, &state.color, 0);
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cull probe compute"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&state.compute[variant]);
        pass.set_bind_group(0, &state.bind_group, &[]);
        let workgroups = CHUNK_QUADS / u64::from(WORKGROUP);
        pass.dispatch_workgroups(workgroups as u32, QUADS.div_ceil(CHUNK_QUADS) as u32, 1);
    }
    stamps.mark(&mut encoder, &state.color, 1);
    queue.submit(Some(encoder.finish()));
    let cpu_us = encode_started.elapsed().as_micros() as u64;
    wait(device);
    let wall_us = started.elapsed().as_micros() as u64;
    let mut encoder = device.create_command_encoder(&descriptor);
    stamps.resolve(&mut encoder);
    queue.submit(Some(encoder.finish()));
    (wall_us, cpu_us, stamps.elapsed_us(device, 0, 1))
}

fn run_draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    stamps: &Stamps,
    state: &State,
    indirect: bool,
) -> (u64, u64, u64) {
    let descriptor = wgpu::CommandEncoderDescriptor {
        label: Some("cull probe draw"),
    };
    let started = Instant::now();
    let encode_started = Instant::now();
    let mut encoder = device.create_command_encoder(&descriptor);
    stamps.mark(&mut encoder, &state.color, 0);
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cull probe draw"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &state.color,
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
        pass.set_pipeline(&state.draw);
        if indirect {
            pass.set_vertex_buffer(0, state.compacted.slice(..));
            pass.draw_indirect(&state.args, 0);
        } else {
            pass.set_vertex_buffer(0, state.records.slice(..));
            pass.draw(0..6, 0..QUADS as u32);
        }
    }
    stamps.mark(&mut encoder, &state.color, 1);
    queue.submit(Some(encoder.finish()));
    let cpu_us = encode_started.elapsed().as_micros() as u64;
    wait(device);
    let wall_us = started.elapsed().as_micros() as u64;
    let mut encoder = device.create_command_encoder(&descriptor);
    stamps.resolve(&mut encoder);
    queue.submit(Some(encoder.finish()));
    (wall_us, cpu_us, stamps.elapsed_us(device, 0, 1))
}

/// Read the survivor count and a sample of the compacted records.
fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, state: &State) -> (u32, Vec<u32>) {
    let args_read = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cull probe args readback"),
        size: 16,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let sample_read = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cull probe sample readback"),
        size: SAMPLE_RECORDS * 32,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("cull probe readback"),
    });
    encoder.copy_buffer_to_buffer(&state.args, 0, &args_read, 0, 16);
    encoder.copy_buffer_to_buffer(&state.compacted, 0, &sample_read, 0, SAMPLE_RECORDS * 32);
    queue.submit(Some(encoder.finish()));
    let read = |buffer: &wgpu::Buffer| {
        let slice = buffer.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        wait(device);
        receiver.recv().expect("callback").expect("map");
        let values = {
            let view = slice.get_mapped_range().expect("view");
            bytemuck::cast_slice::<u8, u32>(&view).to_vec()
        };
        buffer.unmap();
        values
    };
    let args = read(&args_read);
    let sample = read(&sample_read);
    (args[1], sample)
}

#[test]
#[ignore = "measurement only"]
fn cull_compact_indirect() {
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

    let blocks = QUADS.div_ceil(QUADS_PER_BLOCK);
    let mut mask = vec![0u32; blocks.div_ceil(32) as usize];
    let mut visible_blocks = 0u64;
    for block in 0..blocks {
        if block % KEEP_EVERY == 0 {
            mask[(block / 32) as usize] |= 1 << (block % 32);
            visible_blocks += 1;
        }
    }
    let expected = visible_blocks * QUADS_PER_BLOCK;
    eprintln!(
        "cull setup quads={QUADS} blocks={blocks} visible_blocks={visible_blocks} expected_survivors={expected} chunk_quads={CHUNK_QUADS}"
    );

    let state = build(device, queue, &mask);

    for (variant, name) in ["atomic", "workgroup"].iter().enumerate() {
        reset_counter(queue, &state);
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let (wall, cpu, gpu) = run_compute(device, queue, &stamps, &state, variant);
        if let Some(error) = pollster::block_on(scope.pop()) {
            eprintln!("cull {name} validation error: {error:?}");
            continue;
        }
        let (survivors, sample) = read_back(device, queue, &state);
        let mut indices = Vec::with_capacity(SAMPLE_RECORDS as usize);
        let mut bad = 0u64;
        for record in sample.as_chunks::<8>().0 {
            let quad = u64::from(record[0]);
            indices.push(quad);
            let block = quad / QUADS_PER_BLOCK;
            if !block.is_multiple_of(KEEP_EVERY) || quad >= QUADS {
                bad += 1;
            }
        }
        indices.sort_unstable();
        let unique = indices.windows(2).all(|pair| pair[0] != pair[1]);
        eprintln!(
            "cull {name} verify survivors={survivors} expected={expected} count_ok={} sample_unique={unique} sample_outside_visible={bad}",
            u64::from(survivors) == expected
        );
        let mut walls = vec![wall];
        let mut cpus = vec![cpu];
        let mut gpus = vec![gpu];
        for _ in 1..REPEATS {
            reset_counter(queue, &state);
            let (wall, cpu, gpu) = run_compute(device, queue, &stamps, &state, variant);
            walls.push(wall);
            cpus.push(cpu);
            gpus.push(gpu);
        }
        eprintln!(
            "cull {name} repeats={REPEATS} wall_us_p50={} cpu_us_p50={} gpu_us_p50={}",
            median(&walls),
            median(&cpus),
            median(&gpus)
        );
    }

    // The indirect draw consumes the counter left by the last compute run.
    for indirect in [false, true] {
        let mut walls = Vec::with_capacity(REPEATS);
        let mut cpus = Vec::with_capacity(REPEATS);
        let mut gpus = Vec::with_capacity(REPEATS);
        for _ in 0..REPEATS {
            let (wall, cpu, gpu) = run_draw(device, queue, &stamps, &state, indirect);
            walls.push(wall);
            cpus.push(cpu);
            gpus.push(gpu);
        }
        eprintln!(
            "cull draw indirect={indirect} repeats={REPEATS} wall_us_p50={} cpu_us_p50={} gpu_us_p50={}",
            median(&walls),
            median(&cpus),
            median(&gpus)
        );
    }
}
