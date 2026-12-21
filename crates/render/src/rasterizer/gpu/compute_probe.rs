//! Measurement-only compute expansion throughput.
//!
//! Run alone; it shares the process-wide GPU context with the other probes:
//!
//! ```text
//! cargo test --release -p blockscope-render --features gpu --lib compute_probe -- \
//!     --ignored --nocapture --test-threads=1
//! ```
//!
//! The question is whether a compute pass can expand a compressed resident
//! form into draw-ready 32-byte records cheaply enough to replace the CPU
//! staging memcpy (92.9 ms per frame) and most of the 86 ms host-to-device
//! copy. This probe measures the expansion side only: a kernel reads 16-byte
//! source records and writes 32-byte target records, and the report gives GPU
//! time per GiB of output.
//!
//! The kernel is deliberately trivial arithmetic, so the number is an upper
//! bound on expansion throughput. A real unpacking kernel that decodes packed
//! bit fields will be slower; the margin is the point of the measurement.
//!
//! A small run is verified against the same arithmetic in Rust, so a silently
//! broken kernel cannot produce a meaningless throughput figure.

use super::backend;
use super::overlap_probe::Stamps;
use super::upload_probe::{median, wait};
use std::time::Instant;

const SOURCE_U32: u64 = 4;
const TARGET_U32: u64 = 8;
const WORKGROUP: u32 = 64;
const REPEATS: usize = 5;
/// Output volume per measurement. Halved from a GiB so the target buffer and
/// the source fit beside whatever else holds device memory.
const OUTPUT_BYTES: u64 = 512 << 20;

const SHADER: &str = r#"
@group(0) @binding(0) var<storage, read> src_words: array<u32>;
@group(0) @binding(1) var<storage, read_write> dst_words: array<u32>;

@compute @workgroup_size(64)
fn expand(@builtin(global_invocation_id) id: vec3<u32>) {
    let row = id.x;
    if (row * 8u >= arrayLength(&dst_words)) {
        return;
    }
    let src_index = row * 4u;
    let dst_index = row * 8u;
    let a = src_words[src_index];
    let b = src_words[src_index + 1u];
    let c = src_words[src_index + 2u];
    let d = src_words[src_index + 3u];
    dst_words[dst_index] = a;
    dst_words[dst_index + 1u] = b;
    dst_words[dst_index + 2u] = c;
    dst_words[dst_index + 3u] = d;
    dst_words[dst_index + 4u] = a ^ (b << 1u);
    dst_words[dst_index + 5u] = b ^ (c << 1u);
    dst_words[dst_index + 6u] = c ^ (d << 1u);
    dst_words[dst_index + 7u] = d ^ (a << 1u);
}
"#;

fn expected(source: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(source.len() * 2);
    for record in source.as_chunks::<4>().0 {
        let (a, b, c, d) = (record[0], record[1], record[2], record[3]);
        out.extend_from_slice(&[
            a,
            b,
            c,
            d,
            a ^ (b << 1),
            b ^ (c << 1),
            c ^ (d << 1),
            d ^ (a << 1),
        ]);
    }
    out
}

struct Pipeline {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

fn pipeline(device: &wgpu::Device) -> Pipeline {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("compute probe shader"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("compute probe layout"),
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
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("compute probe pipeline layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("compute probe"),
        layout: Some(&pipeline_layout),
        module: &shader,
        entry_point: Some("expand"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    if let Some(error) = pollster::block_on(scope.pop()) {
        eprintln!("compute pipeline validation error: {error:?}");
    }
    Pipeline { pipeline, layout }
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    source: &wgpu::Buffer,
    target: &wgpu::Buffer,
    records: u64,
    source_offset: u64,
    target_offset: u64,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("compute probe chunk"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: source,
                    offset: source_offset,
                    size: wgpu::BufferSize::new(records * SOURCE_U32 * 4),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: target,
                    offset: target_offset,
                    size: wgpu::BufferSize::new(records * TARGET_U32 * 4),
                }),
            },
        ],
    })
}

/// Verify the kernel on a small buffer before any throughput number is
/// reported.
fn verify(device: &wgpu::Device, queue: &wgpu::Queue, pipeline: &Pipeline) -> bool {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let records = 64u64;
    let source_data: Vec<u32> = (0..records as u32 * 4)
        .map(|i| i.wrapping_mul(2654435761))
        .collect();
    let source = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("compute probe verify source"),
        size: records * SOURCE_U32 * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&source, 0, bytemuck::cast_slice(&source_data));
    let target = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("compute probe verify target"),
        size: records * TARGET_U32 * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("compute probe verify readback"),
        size: records * TARGET_U32 * 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let group = bind(device, &pipeline.layout, &source, &target, records, 0, 0);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("compute probe verify"),
    });
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("compute probe verify"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(records.div_ceil(u64::from(WORKGROUP)) as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&target, 0, &readback, 0, records * TARGET_U32 * 4);
    queue.submit(Some(encoder.finish()));
    let slice = readback.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    wait(device);
    receiver.recv().expect("callback").expect("map");
    let observed = {
        let view = slice.get_mapped_range().expect("view");
        bytemuck::cast_slice::<u8, u32>(&view).to_vec()
    };
    readback.unmap();
    if let Some(error) = pollster::block_on(scope.pop()) {
        eprintln!("compute verify validation error: {error:?}");
        return false;
    }
    let expected_values = expected(&source_data);
    if observed != expected_values {
        eprintln!(
            "compute verify mismatch observed_len={} expected_len={}",
            observed.len(),
            expected_values.len()
        );
        for index in 0..observed.len().min(16) {
            eprintln!(
                "compute verify index={index} observed={} expected={}",
                observed[index], expected_values[index]
            );
        }
        return false;
    }
    true
}

#[test]
#[ignore = "measurement only"]
fn compute_expansion_throughput() {
    let Ok(context) = backend::shared_context() else {
        eprintln!("no hardware adapter; nothing measured");
        return;
    };
    let device = &context.device;
    let queue = &context.queue;
    let limits = device.limits();
    eprintln!(
        "compute limits max_buffer_size={} max_storage_buffer_binding_size={} max_compute_workgroups_per_dimension={}",
        limits.max_buffer_size,
        limits.max_storage_buffer_binding_size,
        limits.max_compute_workgroups_per_dimension
    );
    let pipeline = pipeline(device);
    let verified = verify(device, queue, &pipeline);
    if let Some(message) = backend::take_error(&context.errors) {
        eprintln!("compute gpu error after verify: {message}");
    }
    eprintln!("compute verify kernel_matches_rust={verified}");
    if !verified {
        return;
    }
    if !context.timestamp_supported {
        eprintln!("no timestamp support; nothing measured");
        return;
    }
    let stamps = Stamps::new(device, context.timestamp_period_ns);

    // Two limits bound one dispatch: the storage binding size and the
    // workgroup count per dimension. Chunk on whichever is tighter.
    let binding = limits.max_storage_buffer_binding_size;
    let workgroup_cap =
        u64::from(limits.max_compute_workgroups_per_dimension) * u64::from(WORKGROUP);
    let chunk_bytes = OUTPUT_BYTES.min(binding) & !(TARGET_U32 * 4 - 1);
    let chunk_records = (chunk_bytes / (TARGET_U32 * 4)).min(workgroup_cap);
    let total_records = OUTPUT_BYTES / (TARGET_U32 * 4);
    let chunks = total_records.div_ceil(chunk_records);
    let source = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("compute probe source"),
        size: total_records * SOURCE_U32 * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let target = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("compute probe target"),
        size: total_records * TARGET_U32 * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let source_data = vec![0x1234_5678u32; (total_records * SOURCE_U32) as usize];
    queue.write_buffer(&source, 0, bytemuck::cast_slice(&source_data));
    queue.submit([]);
    let groups: Vec<(wgpu::BindGroup, u64)> = (0..chunks)
        .map(|chunk| {
            // The last chunk holds the remainder, so its binding must be
            // smaller than the others or it runs past the buffer.
            let records = chunk_records.min(total_records - chunk * chunk_records);
            (
                bind(
                    device,
                    &pipeline.layout,
                    &source,
                    &target,
                    records,
                    chunk * chunk_records * SOURCE_U32 * 4,
                    chunk * chunk_records * TARGET_U32 * 4,
                ),
                records,
            )
        })
        .collect();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);

    // A colour target only exists so the pass-level timestamp markers have an
    // attachment; the compute pass never touches it.
    let color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("compute probe marker target"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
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
    let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());

    let mut walls = Vec::with_capacity(REPEATS);
    let mut cpus = Vec::with_capacity(REPEATS);
    let mut gpus = Vec::with_capacity(REPEATS);
    for _ in 0..REPEATS {
        let started = Instant::now();
        let mut cpu_us = 0;
        for chunk in 0..chunks {
            let encode_started = Instant::now();
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("compute probe"),
            });
            if chunk == 0 {
                stamps.mark(&mut encoder, &color_view, 0);
            }
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("compute probe"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&pipeline.pipeline);
                pass.set_bind_group(0, &groups[chunk as usize].0, &[]);
                let records = groups[chunk as usize].1;
                pass.dispatch_workgroups(records.div_ceil(u64::from(WORKGROUP)) as u32, 1, 1);
            }
            if chunk + 1 == chunks {
                stamps.mark(&mut encoder, &color_view, 1);
            }
            queue.submit(Some(encoder.finish()));
            cpu_us += encode_started.elapsed().as_micros() as u64;
        }
        wait(device);
        walls.push(started.elapsed().as_micros() as u64);
        cpus.push(cpu_us);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("compute probe resolve"),
        });
        stamps.resolve(&mut encoder);
        queue.submit(Some(encoder.finish()));
        gpus.push(stamps.elapsed_us(device, 0, 1));
    }

    let gib = OUTPUT_BYTES as f64 / (1u64 << 30) as f64;
    let gpu = median(&gpus);
    if let Some(error) = pollster::block_on(scope.pop()) {
        eprintln!("compute expand validation error: {error:?}");
    }
    if let Some(message) = backend::take_error(&context.errors) {
        eprintln!("compute gpu error after expand: {message}");
    }
    eprintln!(
        "compute expand output_bytes={OUTPUT_BYTES} chunks={chunks} chunk_records={chunk_records} repeats={REPEATS} wall_us_p50={} cpu_us_p50={} gpu_us_p50={gpu} gpu_ms_per_gib={:.2} output_gib_per_s={:.2}",
        median(&walls),
        median(&cpus),
        gpu as f64 / 1000.0 / gib,
        gib / (gpu as f64 / 1e6)
    );
}
