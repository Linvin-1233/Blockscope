//! Measurement-only realistic unpacking kernels.
//!
//! Run alone; it shares the process-wide GPU context with the other probes:
//!
//! ```text
//! cargo test --release -p blockscope-render --features gpu --lib unpack_probe -- \
//!     --ignored --nocapture --test-threads=1
//! ```
//!
//! The field-entropy probe (`record_compress_probe.rs`) says the 32-byte
//! compact record and the 92-byte fallback record hold about 11 and 33 bytes
//! of information. This probe prices the other half of that trade: a compute
//! kernel that unpacks bit-packed source records into the draw-ready layout.
//!
//! Three layouts, each verified against a Rust mirror of the same bit layout
//! before any timing is reported:
//!
//! * `compact` — 20 source bytes into the 32-byte compact record. Field widths
//!   follow the observed ranges, not the entropy, so this is the conservative
//!   encoding: a lookup-table encoder would read fewer bytes but pay for the
//!   gathers.
//! * `fallback_packed` — 52 source bytes into the 92-byte fallback record,
//!   with the twelve corner positions stored as 1/16-unit integers. This is
//!   lossless only for quads whose corners are all on the 1/16 grid.
//! * `fallback_float` — 76 source bytes into the same record, with the corner
//!   positions left as `f32`. This is the lossless path for off-grid quads.
//!
//! The per-record share of on-grid fallback quads is not measured here, so the
//! two fallback rows are reported separately rather than blended.

use super::backend;
use super::overlap_probe::Stamps;
use super::upload_probe::{median, wait};
use std::time::Instant;

const WORKGROUP: u32 = 64;
const REPEATS: usize = 5;
/// Output volume per measurement, bounded by the storage binding size.
const OUTPUT_BYTES: u64 = 512 << 20;

const SHADER: &str = r#"
@group(0) @binding(0) var<storage, read> src_words: array<u32>;
@group(0) @binding(1) var<storage, read_write> dst_words: array<u32>;

@compute @workgroup_size(64)
fn expand_compact(@builtin(global_invocation_id) id: vec3<u32>) {
    let row = id.x;
    if (row * 8u >= arrayLength(&dst_words)) {
        return;
    }
    let s = row * 5u;
    let d = row * 8u;
    let w0 = src_words[s];
    let w1 = src_words[s + 1u];
    let w2 = src_words[s + 2u];
    let w3 = src_words[s + 3u];
    let w4 = src_words[s + 4u];

    let ox = (w0 & 0x1FFu) - 4u;
    let oy = ((w0 >> 9u) & 0x1FFu) - 4u;
    let oz = ((w0 >> 18u) & 0x1FFu) - 4u;
    let size0 = (w0 >> 27u) & 0x1Fu;
    let size1 = w1 & 0x1Fu;
    let ao0 = (w1 >> 5u) & 0x3u;
    let ao1 = (w1 >> 7u) & 0x3u;
    let ao2 = (w1 >> 9u) & 0x3u;
    let ao3 = (w1 >> 11u) & 0x3u;
    let packed = (w1 >> 13u) & 0x3Fu;
    let texture = ((w1 >> 19u) & 0x1FFFu) | ((w2 & 0x7u) << 13u);
    let color0 = (w2 >> 3u) & 0xFFu;
    let color1 = (w2 >> 11u) & 0xFFu;
    let color2 = (w2 >> 19u) & 0xFFu;
    let uv0 = ((w2 >> 27u) & 0x1Fu) | ((w3 & 0xFFu) << 5u);
    let uv1 = (w3 >> 8u) & 0x1FFFu;
    let uv2_raw = ((w3 >> 21u) & 0x7FFu) | ((w4 & 0x7u) << 11u);
    let uv3_raw = (w4 >> 3u) & 0x3FFFu;
    let uv2 = select(uv2_raw, uv2_raw - 16384u, uv2_raw >= 8192u);
    let uv3 = select(uv3_raw, uv3_raw - 16384u, uv3_raw >= 8192u);

    dst_words[d] = (ox & 0xFFFFu) | ((oy & 0xFFFFu) << 16u);
    dst_words[d + 1u] = oz & 0xFFFFu;
    dst_words[d + 2u] = (uv0 & 0xFFFFu) | ((uv1 & 0xFFFFu) << 16u);
    dst_words[d + 3u] = (uv2 & 0xFFFFu) | ((uv3 & 0xFFFFu) << 16u);
    dst_words[d + 4u] = size0 | (size1 << 16u);
    dst_words[d + 5u] = color0 | (color1 << 8u) | (color2 << 16u) | (255u << 24u);
    dst_words[d + 6u] = ao0 | (ao1 << 8u) | (ao2 << 16u) | (ao3 << 24u);
    dst_words[d + 7u] = (texture & 0xFFFFu) | (packed << 16u);
}

@compute @workgroup_size(64)
fn expand_fallback_packed(@builtin(global_invocation_id) id: vec3<u32>) {
    let row = id.x;
    if (row * 23u >= arrayLength(&dst_words)) {
        return;
    }
    let s = row * 13u;
    let d = row * 23u;
    for (var i = 0u; i < 6u; i = i + 1u) {
        let word = src_words[s + i];
        let low = word & 0xFFFFu;
        let high = (word >> 16u) & 0xFFFFu;
        let low_signed = select(low, low - 65536u, low >= 32768u);
        let high_signed = select(high, high - 65536u, high >= 32768u);
        dst_words[d + i * 2u] = bitcast<u32>(f32(i32(low_signed)) * 0.0625);
        dst_words[d + i * 2u + 1u] = bitcast<u32>(f32(i32(high_signed)) * 0.0625);
    }
    for (var i = 0u; i < 4u; i = i + 1u) {
        dst_words[d + 12u + i] = src_words[s + 6u + i];
    }
    dst_words[d + 16u] = 0u;
    dst_words[d + 17u] = 0u;
    dst_words[d + 18u] = 0u;
    let misc = src_words[s + 10u];
    let ao = (misc >> 24u) & 0xFFu;
    dst_words[d + 19u] = (misc & 0xFFu) | (((misc >> 8u) & 0xFFu) << 8u)
        | (((misc >> 16u) & 0xFFu) << 16u) | (255u << 24u);
    dst_words[d + 20u] = (ao & 0x3u) | (((ao >> 2u) & 0x3u) << 8u)
        | (((ao >> 4u) & 0x3u) << 16u) | (((ao >> 6u) & 0x3u) << 24u);
    dst_words[d + 21u] = src_words[s + 12u];
    let tail = src_words[s + 11u];
    dst_words[d + 22u] = (tail & 0xFFFFu) | (((tail >> 16u) & 0xFFu) << 16u);
}

@group(0) @binding(2) var<uniform> page_offset: vec4<f32>;

@compute @workgroup_size(64)
fn expand_fallback_shared(@builtin(global_invocation_id) id: vec3<u32>) {
    let row = id.x;
    if (row * 23u >= arrayLength(&dst_words)) {
        return;
    }
    let s = row * 20u;
    let d = row * 23u;
    for (var i = 0u; i < 12u; i = i + 1u) {
        dst_words[d + i] = src_words[s + i];
    }
    for (var i = 0u; i < 4u; i = i + 1u) {
        dst_words[d + 12u + i] = src_words[s + 12u + i];
    }
    for (var i = 0u; i < 3u; i = i + 1u) {
        dst_words[d + 16u + i] = bitcast<u32>(page_offset[i]);
    }
    dst_words[d + 19u] = src_words[s + 16u];
    dst_words[d + 20u] = src_words[s + 17u];
    dst_words[d + 21u] = src_words[s + 18u];
    dst_words[d + 22u] = src_words[s + 19u];
}

@compute @workgroup_size(64)
fn expand_fallback_float(@builtin(global_invocation_id) id: vec3<u32>) {
    let row = id.x;
    if (row * 23u >= arrayLength(&dst_words)) {
        return;
    }
    let s = row * 19u;
    let d = row * 23u;
    for (var i = 0u; i < 12u; i = i + 1u) {
        dst_words[d + i] = src_words[s + i];
    }
    for (var i = 0u; i < 4u; i = i + 1u) {
        dst_words[d + 12u + i] = src_words[s + 12u + i];
    }
    dst_words[d + 16u] = 0u;
    dst_words[d + 17u] = 0u;
    dst_words[d + 18u] = 0u;
    let misc = src_words[s + 16u];
    let ao = (misc >> 24u) & 0xFFu;
    dst_words[d + 19u] = (misc & 0xFFu) | (((misc >> 8u) & 0xFFu) << 8u)
        | (((misc >> 16u) & 0xFFu) << 16u) | (255u << 24u);
    dst_words[d + 20u] = (ao & 0x3u) | (((ao >> 2u) & 0x3u) << 8u)
        | (((ao >> 4u) & 0x3u) << 16u) | (((ao >> 6u) & 0x3u) << 24u);
    dst_words[d + 21u] = src_words[s + 18u];
    let tail = src_words[s + 17u];
    dst_words[d + 22u] = (tail & 0xFFFFu) | (((tail >> 16u) & 0xFFu) << 16u);
}
"#;

fn expand_compact(src: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(src.len() / 5 * 8);
    for record in src.as_chunks::<5>().0 {
        let (w0, w1, w2, w3, w4) = (record[0], record[1], record[2], record[3], record[4]);
        let ox = (w0 & 0x1FF).wrapping_sub(4);
        let oy = ((w0 >> 9) & 0x1FF).wrapping_sub(4);
        let oz = ((w0 >> 18) & 0x1FF).wrapping_sub(4);
        let size0 = (w0 >> 27) & 0x1F;
        let size1 = w1 & 0x1F;
        let ao0 = (w1 >> 5) & 0x3;
        let ao1 = (w1 >> 7) & 0x3;
        let ao2 = (w1 >> 9) & 0x3;
        let ao3 = (w1 >> 11) & 0x3;
        let packed = (w1 >> 13) & 0x3F;
        let texture = ((w1 >> 19) & 0x1FFF) | ((w2 & 0x7) << 13);
        let color0 = (w2 >> 3) & 0xFF;
        let color1 = (w2 >> 11) & 0xFF;
        let color2 = (w2 >> 19) & 0xFF;
        let uv0 = ((w2 >> 27) & 0x1F) | ((w3 & 0xFF) << 5);
        let uv1 = (w3 >> 8) & 0x1FFF;
        let uv2_raw = ((w3 >> 21) & 0x7FF) | ((w4 & 0x7) << 11);
        let uv3_raw = (w4 >> 3) & 0x3FFF;
        let uv2 = if uv2_raw >= 8192 {
            uv2_raw.wrapping_sub(16384)
        } else {
            uv2_raw
        };
        let uv3 = if uv3_raw >= 8192 {
            uv3_raw.wrapping_sub(16384)
        } else {
            uv3_raw
        };
        out.push((ox & 0xFFFF) | ((oy & 0xFFFF) << 16));
        out.push(oz & 0xFFFF);
        out.push((uv0 & 0xFFFF) | ((uv1 & 0xFFFF) << 16));
        out.push((uv2 & 0xFFFF) | ((uv3 & 0xFFFF) << 16));
        out.push(size0 | (size1 << 16));
        out.push(color0 | (color1 << 8) | (color2 << 16) | (255 << 24));
        out.push(ao0 | (ao1 << 8) | (ao2 << 16) | (ao3 << 24));
        out.push((texture & 0xFFFF) | (packed << 16));
    }
    out
}

fn expand_fallback_packed(src: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(src.len() / 13 * 23);
    for record in src.as_chunks::<13>().0 {
        for word in &record[0..6] {
            for half in 0..2 {
                let raw = (word >> (16 * half)) & 0xFFFF;
                let signed = if raw >= 0x8000 {
                    raw as i32 - 0x10000
                } else {
                    raw as i32
                };
                out.push((signed as f32 * 0.0625).to_bits());
            }
        }
        out.extend_from_slice(&record[6..10]);
        out.extend_from_slice(&[0, 0, 0]);
        let misc = record[10];
        let ao = (misc >> 24) & 0xFF;
        out.push(
            (misc & 0xFF)
                | (((misc >> 8) & 0xFF) << 8)
                | (((misc >> 16) & 0xFF) << 16)
                | (255 << 24),
        );
        out.push(
            (ao & 0x3)
                | (((ao >> 2) & 0x3) << 8)
                | (((ao >> 4) & 0x3) << 16)
                | (((ao >> 6) & 0x3) << 24),
        );
        out.push(record[12]);
        let tail = record[11];
        out.push((tail & 0xFFFF) | (((tail >> 16) & 0xFF) << 16));
    }
    out
}

fn expand_fallback_shared(src: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(src.len() / 20 * 23);
    let offset = [106.0f32, -32.0, 0.0625];
    for record in src.as_chunks::<20>().0 {
        out.extend_from_slice(&record[..16]);
        out.extend(offset.map(f32::to_bits));
        out.extend_from_slice(&record[16..20]);
    }
    out
}

fn expand_fallback_float(src: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(src.len() / 19 * 23);
    for record in src.as_chunks::<19>().0 {
        out.extend_from_slice(&record[0..12]);
        out.extend_from_slice(&record[12..16]);
        out.extend_from_slice(&[0, 0, 0]);
        let misc = record[16];
        let ao = (misc >> 24) & 0xFF;
        out.push(
            (misc & 0xFF)
                | (((misc >> 8) & 0xFF) << 8)
                | (((misc >> 16) & 0xFF) << 16)
                | (255 << 24),
        );
        out.push(
            (ao & 0x3)
                | (((ao >> 2) & 0x3) << 8)
                | (((ao >> 4) & 0x3) << 16)
                | (((ao >> 6) & 0x3) << 24),
        );
        out.push(record[18]);
        let tail = record[17];
        out.push((tail & 0xFFFF) | (((tail >> 16) & 0xFF) << 16));
    }
    out
}

struct Kernel {
    name: &'static str,
    entry: &'static str,
    source_words: u64,
    target_words: u64,
    mirror: fn(&[u32]) -> Vec<u32>,
}

const KERNELS: [Kernel; 4] = [
    Kernel {
        name: "compact",
        entry: "expand_compact",
        source_words: 5,
        target_words: 8,
        mirror: expand_compact,
    },
    Kernel {
        name: "fallback_packed",
        entry: "expand_fallback_packed",
        source_words: 13,
        target_words: 23,
        mirror: expand_fallback_packed,
    },
    Kernel {
        name: "fallback_float",
        entry: "expand_fallback_float",
        source_words: 19,
        target_words: 23,
        mirror: expand_fallback_float,
    },
    Kernel {
        name: "fallback_shared",
        entry: "expand_fallback_shared",
        source_words: 20,
        target_words: 23,
        mirror: expand_fallback_shared,
    },
];

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    entry: &str,
) -> wgpu::ComputePipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("unpack probe shader"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("unpack probe pipeline layout"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("unpack probe"),
        layout: Some(&pipeline_layout),
        module: &shader,
        entry_point: Some(entry),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    })
}

fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("unpack probe layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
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
    })
}

// Buffers shared by every chunk of one dispatch; only the record window varies.
struct Chunk<'a> {
    offset: &'a wgpu::Buffer,
    source: &'a wgpu::Buffer,
    target: &'a wgpu::Buffer,
    kernel: &'a Kernel,
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    chunk: &Chunk<'_>,
    records: u64,
    offset_records: u64,
) -> wgpu::BindGroup {
    let Chunk {
        offset,
        source,
        target,
        kernel,
    } = *chunk;
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("unpack probe chunk"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 2,
                resource: offset.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: source,
                    offset: offset_records * kernel.source_words * 4,
                    size: wgpu::BufferSize::new(records * kernel.source_words * 4),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: target,
                    offset: offset_records * kernel.target_words * 4,
                    size: wgpu::BufferSize::new(records * kernel.target_words * 4),
                }),
            },
        ],
    })
}

fn page_offset_buffer(device: &wgpu::Device) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("unpack probe shared page offset"),
        contents: bytemuck::bytes_of(&[106.0f32, -32.0, 0.0625, 0.0]),
        usage: wgpu::BufferUsages::UNIFORM,
    })
}

/// Run the kernel on a few records and compare with the Rust mirror.
fn verify(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    kernel: &Kernel,
) -> bool {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let pipeline = pipeline(device, layout, kernel.entry);
    let records = 64u64;
    let source_data: Vec<u32> = (0..records as u32 * kernel.source_words as u32)
        .map(|index| index.wrapping_mul(2_654_435_761))
        .collect();
    let source = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("unpack probe verify source"),
        size: records * kernel.source_words * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&source, 0, bytemuck::cast_slice(&source_data));
    let target = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("unpack probe verify target"),
        size: records * kernel.target_words * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("unpack probe verify readback"),
        size: records * kernel.target_words * 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let offset = page_offset_buffer(device);
    let group = bind(
        device,
        layout,
        &Chunk {
            offset: &offset,
            source: &source,
            target: &target,
            kernel,
        },
        records,
        0,
    );
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("unpack probe verify"),
    });
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("unpack probe verify"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(records.div_ceil(u64::from(WORKGROUP)) as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&target, 0, &readback, 0, records * kernel.target_words * 4);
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
        eprintln!("unpack {} validation error: {error:?}", kernel.name);
        return false;
    }
    let expected_values = (kernel.mirror)(&source_data);
    if observed != expected_values {
        for index in 0..observed.len().min(24) {
            if observed[index] != expected_values[index] {
                eprintln!(
                    "unpack {} mismatch index={index} observed={} expected={}",
                    kernel.name, observed[index], expected_values[index]
                );
            }
        }
        return false;
    }
    true
}

#[test]
#[ignore = "measurement only"]
fn unpack_throughput() {
    let Ok(context) = backend::shared_context() else {
        eprintln!("no hardware adapter; nothing measured");
        return;
    };
    let device = &context.device;
    let queue = &context.queue;
    let limits = device.limits();
    eprintln!(
        "unpack limits max_storage_buffer_binding_size={} max_compute_workgroups_per_dimension={}",
        limits.max_storage_buffer_binding_size, limits.max_compute_workgroups_per_dimension
    );
    let layout = layout(device);
    let offset = page_offset_buffer(device);

    let verified: Vec<bool> = KERNELS
        .iter()
        .map(|kernel| {
            let ok = verify(device, queue, &layout, kernel);
            eprintln!("unpack {} verified={ok}", kernel.name);
            ok
        })
        .collect();
    if !verified.iter().all(|ok| *ok) {
        eprintln!("unpack aborting: a kernel did not match its Rust mirror");
        return;
    }
    if !context.timestamp_supported {
        eprintln!("no timestamp support; nothing measured");
        return;
    }
    let stamps = Stamps::new(device, context.timestamp_period_ns);

    let color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("unpack probe marker target"),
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

    for kernel in &KERNELS {
        let pipeline = pipeline(device, &layout, kernel.entry);
        let workgroup_cap =
            u64::from(limits.max_compute_workgroups_per_dimension) * u64::from(WORKGROUP);
        let binding = limits.max_storage_buffer_binding_size;
        let record_bytes = kernel.target_words * 4;
        let chunk_records = (OUTPUT_BYTES / record_bytes)
            .min(binding / record_bytes)
            .min(workgroup_cap);
        let total_records = OUTPUT_BYTES / record_bytes;
        let chunks = total_records.div_ceil(chunk_records);

        let source = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("unpack probe source"),
            size: total_records * kernel.source_words * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let target = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("unpack probe target"),
            size: total_records * record_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let source_data = vec![0x1234_5678u32; (total_records * kernel.source_words) as usize];
        queue.write_buffer(&source, 0, bytemuck::cast_slice(&source_data));
        queue.submit([]);
        let groups: Vec<(wgpu::BindGroup, u64)> = (0..chunks)
            .map(|chunk| {
                let records = chunk_records.min(total_records - chunk * chunk_records);
                (
                    bind(
                        device,
                        &layout,
                        &Chunk {
                            offset: &offset,
                            source: &source,
                            target: &target,
                            kernel,
                        },
                        records,
                        chunk * chunk_records,
                    ),
                    records,
                )
            })
            .collect();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);

        let mut walls = Vec::with_capacity(REPEATS);
        let mut cpus = Vec::with_capacity(REPEATS);
        let mut gpus = Vec::with_capacity(REPEATS);
        for _ in 0..REPEATS {
            let started = Instant::now();
            let mut cpu_us = 0;
            for (chunk, (group, records)) in groups.iter().enumerate() {
                let encode_started = Instant::now();
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("unpack probe"),
                });
                if chunk == 0 {
                    stamps.mark(&mut encoder, &color_view, 0);
                }
                {
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("unpack probe"),
                        timestamp_writes: None,
                    });
                    pass.set_pipeline(&pipeline);
                    pass.set_bind_group(0, group, &[]);
                    pass.dispatch_workgroups(records.div_ceil(u64::from(WORKGROUP)) as u32, 1, 1);
                }
                if chunk + 1 == groups.len() {
                    stamps.mark(&mut encoder, &color_view, 1);
                }
                queue.submit(Some(encoder.finish()));
                cpu_us += encode_started.elapsed().as_micros() as u64;
            }
            wait(device);
            walls.push(started.elapsed().as_micros() as u64);
            cpus.push(cpu_us);
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("unpack probe resolve"),
            });
            stamps.resolve(&mut encoder);
            queue.submit(Some(encoder.finish()));
            gpus.push(stamps.elapsed_us(device, 0, 1));
        }
        if let Some(error) = pollster::block_on(scope.pop()) {
            eprintln!("unpack {} validation error: {error:?}", kernel.name);
        }

        let gib = (total_records * record_bytes) as f64 / (1u64 << 30) as f64;
        let gpu = median(&gpus);
        eprintln!(
            "unpack {} source_bytes_per_record={} target_bytes_per_record={record_bytes} chunks={chunks} repeats={REPEATS} wall_us_p50={} cpu_us_p50={} gpu_us_p50={gpu} gpu_ms_per_gib={:.2} output_gib_per_s={:.2}",
            kernel.name,
            kernel.source_words * 4,
            median(&walls),
            median(&cpus),
            gpu as f64 / 1000.0 / gib,
            gib / (gpu as f64 / 1e6)
        );
    }
}
