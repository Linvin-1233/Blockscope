//! Measurement-only overlap probe: can a host-to-device copy hide behind draws?
//!
//! Run alone; it shares the process-wide GPU context with the other probes:
//!
//! ```text
//! cargo test --release -p blockscope-render --features gpu --lib overlap_probe -- \
//!     --ignored --nocapture --test-threads=1
//! ```
//!
//! Four benchmarks over the same buffers, the same geometry, the same draw
//! count and the same submission structure:
//!
//! * `copy_only` —1 GiB copied from host-visible chunks into the window.
//! * `draw_only` —the fixed triangle workload, no copies.
//! * `interleaved` —one copy and one draw per step.
//! * `sequential` —every copy, a full GPU wait, then every draw. This is the
//!   no-overlap reference.
//!
//! The draw reads `draw_buffer` and the copy writes `copy_target`; they are
//! different buffers, so the draw never depends on the copy's output.
//!
//! Overlap is reported as `O = 1 - (T_mixed - T_ideal) / (T_serial - T_ideal)`
//! with `T_ideal = max(T_copy, T_draw)` and `T_serial = T_copy + T_draw`, from
//! wall-clock times. It is an experimental indicator, not a hardware
//! utilisation figure. GPU timestamps are reported next to the wall clock so
//! the two can be compared, never substituted for each other.

use super::backend;
use super::upload_probe::{median, wait};
use std::time::Instant;

const WINDOW: u64 = 8 << 20;
const TOTAL: u64 = 1 << 30;
const CHUNK: u64 = 32 << 20;
const STEPS: usize = (TOTAL / WINDOW) as usize;
const TRIANGLES: usize = 2_000_000;
const REPEATS: usize = 5;
const STAMP_SLOTS: u32 = 4;
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;

const SHADER: &str = r#"
struct Out {
    @builtin(position) position: vec4<f32>,
};

@vertex
fn vs_main(@location(0) data: vec4<f32>) -> Out {
    var out: Out;
    out.position = vec4<f32>(data.xy, 0.5, 1.0);
    return out;
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(0.25, 0.5, 0.75, 1.0);
}
"#;

/// Encoder-level GPU timestamps. Slot 0 and 1 bracket one measured region;
/// slots 2 and 3 bracket a second one in the sequential benchmark.
pub(super) struct Stamps {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    period_ns: f32,
}

impl Stamps {
    pub(super) fn new(device: &wgpu::Device, period_ns: f32) -> Self {
        let set = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("overlap probe timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: STAMP_SLOTS,
        });
        let bytes = (wgpu::QUERY_SIZE * STAMP_SLOTS) as u64;
        Self {
            set,
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("overlap probe resolve"),
                size: bytes,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("overlap probe readback"),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            period_ns,
        }
    }

    /// A marker pass that writes one slot. Encoder-level `write_timestamp`
    /// returned zeros on this D3D12 configuration, so the probe uses the
    /// pass-level form the production timer uses.
    pub(super) fn mark(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        slot: u32,
    ) {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("overlap probe marker"),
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
            timestamp_writes: Some(wgpu::RenderPassTimestampWrites {
                query_set: &self.set,
                beginning_of_pass_write_index: Some(slot),
                end_of_pass_write_index: None,
            }),
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }

    pub(super) fn resolve(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.resolve_query_set(&self.set, 0..STAMP_SLOTS, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(
            &self.resolve,
            0,
            &self.read,
            0,
            (wgpu::QUERY_SIZE * STAMP_SLOTS) as u64,
        );
    }

    /// Microseconds between two slots. Blocks until the resolve has landed.
    pub(super) fn elapsed_us(&self, device: &wgpu::Device, begin: u32, end: u32) -> u64 {
        let slice = self.read.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        wait(device);
        receiver.recv().expect("callback").expect("map");
        let ticks: Vec<u64> = {
            let view = slice.get_mapped_range().expect("view");
            (0..STAMP_SLOTS as usize)
                .map(|index| {
                    let bytes: [u8; 8] = view[index * 8..index * 8 + 8].try_into().unwrap();
                    u64::from_le_bytes(bytes)
                })
                .collect()
        };
        self.read.unmap();
        let delta = ticks[end as usize].saturating_sub(ticks[begin as usize]);
        (delta as f64 * f64::from(self.period_ns) / 1000.0) as u64
    }
}

fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("overlap probe shader"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("overlap probe layout"),
        bind_group_layouts: &[],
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
        format,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("overlap probe draw"),
        layout: Some(&layout),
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
    })
}

/// `count` tiny triangles starting at triangle `first`. Each covers about one
/// pixel, so the workload is vertex-bound like the compact draw path.
fn triangle_vertices(first: usize, count: usize) -> Vec<[f32; 4]> {
    let mut out = Vec::with_capacity(count * 3);
    for index in first..first + count {
        let hash = (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let x = ((hash >> 16) & 0xFFFF) as f32 / 65535.0 * 1.9 - 0.95;
        let y = ((hash >> 32) & 0xFFFF) as f32 / 65535.0 * 1.9 - 0.95;
        out.push([x, y, 0.5, 1.0]);
        out.push([x + 0.002, y, 0.5, 1.0]);
        out.push([x, y + 0.002, 0.5, 1.0]);
    }
    out
}

struct Workload<'a> {
    chunks: &'a [wgpu::Buffer],
    windows_per_chunk: u64,
    copy_target: &'a wgpu::Buffer,
    draw_buffer: &'a wgpu::Buffer,
    vertex_count: u32,
    pipeline: &'a wgpu::RenderPipeline,
    color: &'a wgpu::TextureView,
    draw_repeats: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    CopyOnly,
    DrawOnly,
    Interleaved,
    Sequential,
}

struct Run {
    wall_us: u64,
    cpu_us: u64,
    gpu_us: u64,
}

fn record_copies(
    encoder: &mut wgpu::CommandEncoder,
    work: &Workload<'_>,
    steps: std::ops::Range<usize>,
) {
    for step in steps {
        let step = step as u64;
        encoder.copy_buffer_to_buffer(
            &work.chunks[(step / work.windows_per_chunk) as usize],
            (step % work.windows_per_chunk) * WINDOW,
            work.copy_target,
            0,
            WINDOW,
        );
    }
}

fn record_draws(
    encoder: &mut wgpu::CommandEncoder,
    work: &Workload<'_>,
    steps: std::ops::Range<usize>,
) {
    let per_step = work.vertex_count / STEPS as u32;
    for step in steps {
        let first = step as u32 * per_step;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("overlap probe draw"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: work.color,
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
        pass.set_pipeline(work.pipeline);
        pass.set_vertex_buffer(0, work.draw_buffer.slice(..));
        for _ in 0..work.draw_repeats {
            pass.draw(first..first + per_step, 0..1);
        }
    }
}

/// One measurement. `batch` steps share a submission; `split` submits the
/// copies and the draws of a batch as two separate command buffers.
fn run(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    stamps: Option<&Stamps>,
    work: &Workload<'_>,
    mode: Mode,
    batch: usize,
    split: bool,
) -> Run {
    let batches: Vec<std::ops::Range<usize>> = (0..STEPS)
        .step_by(batch)
        .map(|start| start..(start + batch).min(STEPS))
        .collect();
    let descriptor = wgpu::CommandEncoderDescriptor {
        label: Some("overlap probe"),
    };
    let started = Instant::now();
    // A cell keeps the two submit closures from fighting over the counter.
    let cpu_us = std::cell::Cell::new(0u64);
    let mut gpu_us = 0;

    let submit_copies = |range: std::ops::Range<usize>, first: bool, last: bool| {
        let encode_started = Instant::now();
        let mut encoder = device.create_command_encoder(&descriptor);
        if first && let Some(stamps) = stamps {
            stamps.mark(&mut encoder, work.color, 0);
        }
        record_copies(&mut encoder, work, range);
        if last && let Some(stamps) = stamps {
            stamps.mark(&mut encoder, work.color, 1);
        }
        queue.submit(Some(encoder.finish()));
        cpu_us.set(cpu_us.get() + encode_started.elapsed().as_micros() as u64);
    };
    let submit_draws = |range: std::ops::Range<usize>, first: bool, last: bool| {
        let encode_started = Instant::now();
        let mut encoder = device.create_command_encoder(&descriptor);
        if first && let Some(stamps) = stamps {
            stamps.mark(
                &mut encoder,
                work.color,
                if mode == Mode::Sequential { 2 } else { 0 },
            );
        }
        record_draws(&mut encoder, work, range);
        if last && let Some(stamps) = stamps {
            stamps.mark(
                &mut encoder,
                work.color,
                if mode == Mode::Sequential { 3 } else { 1 },
            );
        }
        queue.submit(Some(encoder.finish()));
        cpu_us.set(cpu_us.get() + encode_started.elapsed().as_micros() as u64);
    };

    match mode {
        Mode::Sequential => {
            for (index, range) in batches.iter().enumerate() {
                submit_copies(range.clone(), index == 0, index + 1 == batches.len());
            }
            wait(device);
            for (index, range) in batches.iter().enumerate() {
                submit_draws(range.clone(), index == 0, index + 1 == batches.len());
            }
            wait(device);
        }
        _ => {
            for (index, range) in batches.iter().enumerate() {
                let first = index == 0;
                let last = index + 1 == batches.len();
                if mode == Mode::Interleaved && split {
                    submit_copies(range.clone(), first, false);
                    submit_draws(range.clone(), false, last);
                } else {
                    let encode_started = Instant::now();
                    let mut encoder = device.create_command_encoder(&descriptor);
                    if first && let Some(stamps) = stamps {
                        stamps.mark(&mut encoder, work.color, 0);
                    }
                    if mode != Mode::DrawOnly {
                        record_copies(&mut encoder, work, range.clone());
                    }
                    if mode != Mode::CopyOnly {
                        record_draws(&mut encoder, work, range.clone());
                    }
                    if last && let Some(stamps) = stamps {
                        stamps.mark(&mut encoder, work.color, 1);
                    }
                    queue.submit(Some(encoder.finish()));
                    cpu_us.set(cpu_us.get() + encode_started.elapsed().as_micros() as u64);
                }
            }
            wait(device);
        }
    }
    let wall_us = started.elapsed().as_micros() as u64;

    if let Some(stamps) = stamps {
        let mut encoder = device.create_command_encoder(&descriptor);
        stamps.resolve(&mut encoder);
        queue.submit(Some(encoder.finish()));
        gpu_us = match mode {
            Mode::Sequential => stamps.elapsed_us(device, 0, 1) + stamps.elapsed_us(device, 2, 3),
            _ => stamps.elapsed_us(device, 0, 1),
        };
    }
    Run {
        wall_us,
        cpu_us: cpu_us.get(),
        gpu_us,
    }
}

fn measure(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    stamps: Option<&Stamps>,
    work: &Workload<'_>,
    mode: Mode,
    batch: usize,
    split: bool,
) -> (u64, u64, u64) {
    let mut walls = Vec::with_capacity(REPEATS);
    let mut cpus = Vec::with_capacity(REPEATS);
    let mut gpus = Vec::with_capacity(REPEATS);
    for _ in 0..REPEATS {
        let result = run(device, queue, stamps, work, mode, batch, split);
        walls.push(result.wall_us);
        cpus.push(result.cpu_us);
        gpus.push(result.gpu_us);
    }
    (median(&walls), median(&cpus), median(&gpus))
}

#[test]
#[ignore = "measurement only"]
fn copy_draw_overlap() {
    let Ok(context) = backend::shared_context() else {
        eprintln!("no hardware adapter; nothing measured");
        return;
    };
    let device = &context.device;
    let queue = &context.queue;
    let stamps = context
        .timestamp_supported
        .then(|| Stamps::new(device, context.timestamp_period_ns));
    eprintln!(
        "overlap setup steps={STEPS} window_bytes={WINDOW} triangles={TRIANGLES} timestamps={} period_ns={}",
        stamps.is_some(),
        context.timestamp_period_ns
    );

    // Host-visible source, filled and unmapped before any copy is submitted.
    let windows_per_chunk = CHUNK / WINDOW;
    let chunks: Vec<_> = (0..TOTAL / CHUNK)
        .map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("overlap probe host geometry"),
                size: CHUNK,
                usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            })
        })
        .collect();
    let fill = vec![0x5au8; WINDOW as usize];
    for buffer in &chunks {
        let mut view = buffer.slice(..).get_mapped_range_mut().expect("mapped");
        for window in 0..windows_per_chunk {
            view.slice((window * WINDOW) as usize..((window + 1) * WINDOW) as usize)
                .copy_from_slice(&fill);
        }
        drop(view);
        buffer.unmap();
    }

    let copy_target = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("overlap probe window"),
        size: WINDOW,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let vertex_count = (TRIANGLES * 3) as u32;
    let draw_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("overlap probe geometry"),
        size: u64::from(vertex_count) * 16,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let per_step_triangles = TRIANGLES / STEPS;
    for step in 0..STEPS {
        let vertices = triangle_vertices(step * per_step_triangles, per_step_triangles);
        queue.write_buffer(
            &draw_buffer,
            step as u64 * per_step_triangles as u64 * 48,
            bytemuck::cast_slice(&vertices),
        );
    }
    queue.submit([]);

    let color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("overlap probe color"),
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
    let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
    let pipeline = pipeline(device, wgpu::TextureFormat::Rgba8Unorm);

    let mut work = Workload {
        chunks: &chunks,
        windows_per_chunk,
        copy_target: &copy_target,
        draw_buffer: &draw_buffer,
        vertex_count,
        pipeline: &pipeline,
        color: &color_view,
        draw_repeats: 1,
    };

    // Calibrate the draw workload against the copy so the two are comparable;
    // every benchmark below then uses this one fixed draw count.
    let (copy_baseline, _, _) = measure(
        device,
        queue,
        stamps.as_ref(),
        &work,
        Mode::CopyOnly,
        1,
        false,
    );
    let mut chosen = 1;
    let mut chosen_us = 0;
    for repeats in [1u32, 2, 4, 8] {
        work.draw_repeats = repeats;
        let (wall, _, _) = measure(
            device,
            queue,
            stamps.as_ref(),
            &work,
            Mode::DrawOnly,
            1,
            false,
        );
        eprintln!(
            "overlap calibrate draw_repeats={repeats} draw_only_wall_us={wall} copy_only_wall_us={copy_baseline}"
        );
        if chosen_us == 0
            || (wall as i64 - copy_baseline as i64).abs()
                < (chosen_us as i64 - copy_baseline as i64).abs()
        {
            chosen = repeats;
            chosen_us = wall;
        }
    }
    work.draw_repeats = chosen;
    eprintln!("overlap chosen draw_repeats={chosen}");

    for (batch, split) in [(1usize, false), (1, true), (8, false)] {
        let label = format!("batch{batch}_{}", if split { "split" } else { "same" });
        let (copy_wall, copy_cpu, copy_gpu) = measure(
            device,
            queue,
            stamps.as_ref(),
            &work,
            Mode::CopyOnly,
            batch,
            split,
        );
        let (draw_wall, draw_cpu, draw_gpu) = measure(
            device,
            queue,
            stamps.as_ref(),
            &work,
            Mode::DrawOnly,
            batch,
            split,
        );
        let (mixed_wall, mixed_cpu, mixed_gpu) = measure(
            device,
            queue,
            stamps.as_ref(),
            &work,
            Mode::Interleaved,
            batch,
            split,
        );
        let (serial_wall, serial_cpu, serial_gpu) = measure(
            device,
            queue,
            stamps.as_ref(),
            &work,
            Mode::Sequential,
            batch,
            split,
        );

        let ideal = copy_wall.max(draw_wall);
        let serial = copy_wall + draw_wall;
        let overlap = if serial > ideal {
            1.0 - (mixed_wall as f64 - ideal as f64) / (serial as f64 - ideal as f64)
        } else {
            f64::NAN
        };
        let gpu_ideal = copy_gpu.max(draw_gpu);
        let gpu_serial = copy_gpu + draw_gpu;
        let gpu_overlap = if gpu_serial > gpu_ideal {
            1.0 - (mixed_gpu as f64 - gpu_ideal as f64) / (gpu_serial as f64 - gpu_ideal as f64)
        } else {
            f64::NAN
        };
        eprintln!(
            "overlap profile={label} repeats={REPEATS} copy_only[wall={copy_wall} cpu={copy_cpu} gpu={copy_gpu}] draw_only[wall={draw_wall} cpu={draw_cpu} gpu={draw_gpu}] interleaved[wall={mixed_wall} cpu={mixed_cpu} gpu={mixed_gpu}] sequential[wall={serial_wall} cpu={serial_cpu} gpu={serial_gpu}]",
        );
        eprintln!(
            "overlap verdict profile={label} t_copy={copy_wall} t_draw={draw_wall} t_mixed={mixed_wall} t_serial_sum={serial} t_serial_measured={serial_wall} t_ideal={ideal} overlap_wall={overlap:.3} overlap_gpu={gpu_overlap:.3}",
        );
    }
}
