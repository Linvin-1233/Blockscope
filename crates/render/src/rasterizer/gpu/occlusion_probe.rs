//! Measurement-only: GPU-side depth tiles and block occlusion tests.
//!
//! Run alone; it shares the process-wide GPU context with the other probes:
//!
//! ```text
//! cargo test --release -p blockscope-render --features gpu --lib occlusion_probe -- \
//!     --ignored --nocapture --test-threads=1
//! ```
//!
//! Two costs the culling probe left open:
//!
//! * reducing a 1280x720 depth target to 8x8 tiles of farthest depth, with the
//!   tiles staying on the GPU. The discarded experiment reduced on the GPU and
//!   then read the tiles back; keeping them on the device is a different
//!   question.
//! * testing 4,920 blocks against those tiles: project the eight corners,
//!   take the tile rectangle and the nearest depth, and hide the block when
//!   every tile in the rectangle stores a farther depth.
//!
//! Both kernels are verified against a Rust mirror of the same arithmetic
//! before any timing is reported. The depth target holds a known two-value
//! pattern, so the expected tiles and the expected hidden set are computable.

use super::backend;
use super::overlap_probe::Stamps;
use super::upload_probe::{median, wait};
use std::time::Instant;

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const TILE: u32 = 8;
const COLUMNS: u32 = WIDTH / TILE;
const ROWS: u32 = HEIGHT / TILE;
const BLOCKS: u32 = 4_920;
const REPEATS: usize = 5;
const FOV_Y: f32 = 60.0;
const ASPECT: f32 = WIDTH as f32 / HEIGHT as f32;
const NEAR: f32 = 0.1;
const FAR: f32 = 100.0;
const LEFT_DEPTH: f32 = 0.25;
const RIGHT_DEPTH: f32 = 0.75;

const FILL: &str = r#"
struct Out {
    @builtin(position) position: vec4<f32>,
};

@vertex
fn vs_left(@builtin(vertex_index) vertex: u32) -> Out {
    var out: Out;
    var corner = vec2<f32>(-1.0, -1.0);
    if (vertex == 1u || vertex == 4u) {
        corner = vec2<f32>(0.0, -1.0);
    } else if (vertex == 2u || vertex == 3u) {
        corner = vec2<f32>(-1.0, 1.0);
    } else if (vertex == 5u) {
        corner = vec2<f32>(0.0, 1.0);
    }
    out.position = vec4<f32>(corner, 0.25, 1.0);
    return out;
}

@vertex
fn vs_right(@builtin(vertex_index) vertex: u32) -> Out {
    var out: Out;
    var corner = vec2<f32>(0.0, -1.0);
    if (vertex == 1u || vertex == 4u) {
        corner = vec2<f32>(1.0, -1.0);
    } else if (vertex == 2u || vertex == 3u) {
        corner = vec2<f32>(0.0, 1.0);
    } else if (vertex == 5u) {
        corner = vec2<f32>(1.0, 1.0);
    }
    out.position = vec4<f32>(corner, 0.75, 1.0);
    return out;
}
"#;

const REDUCE: &str = r#"
@group(0) @binding(0) var depth: texture_depth_2d;
@group(0) @binding(1) var<storage, read_write> tiles: array<f32>;

const TILE: u32 = 8u;
const COLUMNS: u32 = 160u;
const WIDTH: u32 = 1280u;
const HEIGHT: u32 = 720u;

@compute @workgroup_size(64)
fn reduce(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.x;
    if (index >= arrayLength(&tiles)) {
        return;
    }
    let tx = index % COLUMNS;
    let ty = index / COLUMNS;
    var far = 0.0;
    for (var j = 0u; j < TILE; j = j + 1u) {
        for (var i = 0u; i < TILE; i = i + 1u) {
            let x = tx * TILE + i;
            let y = ty * TILE + j;
            if (x < WIDTH && y < HEIGHT) {
                far = max(far, textureLoad(depth, vec2<i32>(i32(x), i32(y)), 0));
            }
        }
    }
    tiles[index] = far;
}
"#;

const TEST: &str = r#"
struct Camera {
    view_projection: mat4x4<f32>,
    width: f32,
    height: f32,
    pad: vec2<f32>,
};

struct Block {
    lower: vec3<f32>,
    pad: f32,
    upper: vec3<f32>,
    pad2: f32,
};

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<storage, read> blocks: array<Block>;
@group(0) @binding(2) var<storage, read> tiles: array<f32>;
@group(0) @binding(3) var<storage, read_write> visible: array<u32>;

const TILE: f32 = 8.0;
const COLUMNS: u32 = 160u;
const ROWS: u32 = 90u;

@compute @workgroup_size(64)
fn test(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.x;
    if (index >= arrayLength(&blocks)) {
        return;
    }
    let block = blocks[index];
    var lo = vec3<f32>(1.0e9, 1.0e9, 1.0e9);
    var hi = vec3<f32>(-1.0e9, -1.0e9, -1.0e9);
    for (var corner = 0u; corner < 8u; corner = corner + 1u) {
        let point = vec3<f32>(
            select(block.lower.x, block.upper.x, (corner & 1u) != 0u),
            select(block.lower.y, block.upper.y, (corner & 2u) != 0u),
            select(block.lower.z, block.upper.z, (corner & 4u) != 0u),
        );
        let clip = camera.view_projection * vec4<f32>(point, 1.0);
        let ndc = clip.xyz / clip.w;
        let screen = vec3<f32>(
            (ndc.x * 0.5 + 0.5) * camera.width,
            (ndc.y * 0.5 + 0.5) * camera.height,
            ndc.z,
        );
        lo = min(lo, screen);
        hi = max(hi, screen);
    }
    let left = u32(clamp(floor(lo.x / TILE), 0.0, f32(COLUMNS - 1u)));
    let right = u32(clamp(floor(hi.x / TILE), 0.0, f32(COLUMNS - 1u)));
    let top = u32(clamp(floor(lo.y / TILE), 0.0, f32(ROWS - 1u)));
    let bottom = u32(clamp(floor(hi.y / TILE), 0.0, f32(ROWS - 1u)));
    var hidden = 1u;
    for (var y = top; y <= bottom; y = y + 1u) {
        for (var x = left; x <= right; x = x + 1u) {
            if (tiles[y * COLUMNS + x] >= lo.z) {
                hidden = 0u;
            }
        }
    }
    visible[index] = 1u - hidden;
}
"#;

fn projection() -> [f32; 16] {
    let f = 1.0 / (FOV_Y.to_radians() / 2.0).tan();
    let mut m = [0.0f32; 16];
    m[0] = f / ASPECT;
    m[5] = f;
    m[10] = FAR / (NEAR - FAR);
    m[11] = -1.0;
    m[14] = NEAR * FAR / (NEAR - FAR);
    m
}

fn project(m: &[f32; 16], point: [f32; 3]) -> [f32; 3] {
    let clip = [
        m[0] * point[0] + m[4] * point[1] + m[8] * point[2] + m[12],
        m[1] * point[0] + m[5] * point[1] + m[9] * point[2] + m[13],
        m[2] * point[0] + m[6] * point[1] + m[10] * point[2] + m[14],
        m[3] * point[0] + m[7] * point[1] + m[11] * point[2] + m[15],
    ];
    [
        (clip[0] / clip[3] * 0.5 + 0.5) * WIDTH as f32,
        (clip[1] / clip[3] * 0.5 + 0.5) * HEIGHT as f32,
        clip[2] / clip[3],
    ]
}

/// Blocks alternate between a near layer, whose nearest depth falls between
/// the two tile values, and a far layer, whose nearest depth is behind both.
fn blocks() -> Vec<[f32; 8]> {
    (0..BLOCKS)
        .map(|index| {
            let near_layer = index % 2 == 0;
            let right = (index / 2) % 2 == 1;
            let (z, half) = if near_layer {
                (-0.3, 0.05)
            } else {
                (-10.0, 0.05)
            };
            let x = if near_layer {
                if right { 0.2 } else { -0.2 }
            } else if right {
                2.0
            } else {
                -2.0
            };
            let y = ((index / 4) % 20) as f32 * 0.002 - 0.02;
            [
                x - half,
                y - half,
                z,
                0.0,
                x + half,
                y + half,
                z + half * 2.0,
                0.0,
            ]
        })
        .collect()
}

fn expected_visible(blocks: &[[f32; 8]], tiles: &[f32], m: &[f32; 16]) -> Vec<u32> {
    blocks
        .iter()
        .map(|block| {
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            for corner in 0..8 {
                let point = [
                    if corner & 1 == 0 { block[0] } else { block[4] },
                    if corner & 2 == 0 { block[1] } else { block[5] },
                    if corner & 4 == 0 { block[2] } else { block[6] },
                ];
                let screen = project(m, point);
                for axis in 0..3 {
                    min[axis] = min[axis].min(screen[axis]);
                    max[axis] = max[axis].max(screen[axis]);
                }
            }
            let left = (min[0] / TILE as f32)
                .floor()
                .clamp(0.0, (COLUMNS - 1) as f32) as u32;
            let right = (max[0] / TILE as f32)
                .floor()
                .clamp(0.0, (COLUMNS - 1) as f32) as u32;
            let top = (min[1] / TILE as f32).floor().clamp(0.0, (ROWS - 1) as f32) as u32;
            let bottom = (max[1] / TILE as f32).floor().clamp(0.0, (ROWS - 1) as f32) as u32;
            let mut hidden = true;
            for y in top..=bottom {
                for x in left..=right {
                    if tiles[(y * COLUMNS + x) as usize] >= min[2] {
                        hidden = false;
                    }
                }
            }
            u32::from(!hidden)
        })
        .collect()
}

#[test]
#[ignore = "measurement only"]
fn depth_tiles_and_block_test() {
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

    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("occlusion probe depth"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
    // The pass-level timestamp markers need a colour attachment; the depth view
    // is not one, and using it rejects the whole submission.
    let marker_color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("occlusion probe marker target"),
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
    let marker_view = marker_color.create_view(&wgpu::TextureViewDescriptor::default());

    // Fill the depth target with a known two-value pattern.
    let fill_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("occlusion probe fill"),
        source: wgpu::ShaderSource::Wgsl(FILL.into()),
    });
    let fill_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("occlusion probe fill layout"),
        bind_group_layouts: &[],
        immediate_size: 0,
    });
    let fill_pipelines = ["vs_left", "vs_right"].map(|entry| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("occlusion probe fill"),
            layout: Some(&fill_layout),
            vertex: wgpu::VertexState {
                module: &fill_shader,
                entry_point: Some(entry),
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
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: 1,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: None,
            multiview_mask: None,
            cache: None,
        })
    });
    {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("occlusion probe fill"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("occlusion probe fill"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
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
            for pipeline in &fill_pipelines {
                pass.set_pipeline(pipeline);
                pass.draw(0..6, 0..1);
            }
        }
        queue.submit(Some(encoder.finish()));
    }

    let tiles = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("occlusion probe tiles"),
        size: u64::from(COLUMNS * ROWS) * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });

    // Depth tile reduction.
    let reduce_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("occlusion probe reduce"),
        source: wgpu::ShaderSource::Wgsl(REDUCE.into()),
    });
    let reduce_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("occlusion probe reduce layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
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
    let reduce_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("occlusion probe reduce pipeline layout"),
        bind_group_layouts: &[Some(&reduce_layout)],
        immediate_size: 0,
    });
    let reduce_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("occlusion probe reduce"),
        layout: Some(&reduce_pipeline_layout),
        module: &reduce_shader,
        entry_point: Some("reduce"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    let reduce_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("occlusion probe reduce"),
        layout: &reduce_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&depth_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &tiles,
                    offset: 0,
                    size: None,
                }),
            },
        ],
    });

    let descriptor = wgpu::CommandEncoderDescriptor {
        label: Some("occlusion probe"),
    };
    let mut reduce_gpu = Vec::with_capacity(REPEATS);
    let mut reduce_wall = Vec::with_capacity(REPEATS);
    for _ in 0..REPEATS {
        let started = Instant::now();
        let mut encoder = device.create_command_encoder(&descriptor);
        stamps.mark(&mut encoder, &marker_view, 0);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("occlusion probe reduce"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&reduce_pipeline);
            pass.set_bind_group(0, &reduce_group, &[]);
            pass.dispatch_workgroups((COLUMNS * ROWS).div_ceil(64), 1, 1);
        }
        stamps.mark(&mut encoder, &marker_view, 1);
        queue.submit(Some(encoder.finish()));
        wait(device);
        reduce_wall.push(started.elapsed().as_micros() as u64);
        let mut encoder = device.create_command_encoder(&descriptor);
        stamps.resolve(&mut encoder);
        queue.submit(Some(encoder.finish()));
        reduce_gpu.push(stamps.elapsed_us(device, 0, 1));
    }

    // Read the tiles back once for verification and for the Rust mirror.
    let tiles_read = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("occlusion probe tiles readback"),
        size: u64::from(COLUMNS * ROWS) * 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&descriptor);
    encoder.copy_buffer_to_buffer(&tiles, 0, &tiles_read, 0, u64::from(COLUMNS * ROWS) * 4);
    queue.submit(Some(encoder.finish()));
    let slice = tiles_read.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    wait(device);
    receiver.recv().expect("callback").expect("map");
    let tile_values = {
        let view = slice.get_mapped_range().expect("view");
        bytemuck::cast_slice::<u8, f32>(&view).to_vec()
    };
    tiles_read.unmap();
    let left_ok = (0..ROWS).all(|row| {
        (0..COLUMNS / 2 - 1).all(|column| {
            (tile_values[(row * COLUMNS + column) as usize] - LEFT_DEPTH).abs() < 1e-5
        })
    });
    let right_ok = (0..ROWS).all(|row| {
        (COLUMNS / 2 + 1..COLUMNS).all(|column| {
            (tile_values[(row * COLUMNS + column) as usize] - RIGHT_DEPTH).abs() < 1e-5
        })
    });
    eprintln!("occlusion tiles verify left_half_ok={left_ok} right_half_ok={right_ok}");

    // Block visibility test.
    let m = projection();
    let block_data = blocks();
    let block_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("occlusion probe blocks"),
        size: block_data.len() as u64 * 32,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&block_buffer, 0, bytemuck::cast_slice(&block_data));
    let mut camera_data = [0.0f32; 20];
    camera_data[..16].copy_from_slice(&m);
    camera_data[16] = WIDTH as f32;
    camera_data[17] = HEIGHT as f32;
    let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("occlusion probe camera"),
        size: 80,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&camera_buffer, 0, bytemuck::cast_slice(&camera_data));
    let visible = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("occlusion probe visible"),
        size: u64::from(BLOCKS) * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    queue.submit([]);

    let test_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("occlusion probe test"),
        source: wgpu::ShaderSource::Wgsl(TEST.into()),
    });
    let test_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("occlusion probe test layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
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
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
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
    let test_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("occlusion probe test pipeline layout"),
        bind_group_layouts: &[Some(&test_layout)],
        immediate_size: 0,
    });
    let test_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("occlusion probe test"),
        layout: Some(&test_pipeline_layout),
        module: &test_shader,
        entry_point: Some("test"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    let test_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("occlusion probe test"),
        layout: &test_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &camera_buffer,
                    offset: 0,
                    size: None,
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &block_buffer,
                    offset: 0,
                    size: None,
                }),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &tiles,
                    offset: 0,
                    size: None,
                }),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &visible,
                    offset: 0,
                    size: None,
                }),
            },
        ],
    });

    let mut test_gpu = Vec::with_capacity(REPEATS);
    let mut test_wall = Vec::with_capacity(REPEATS);
    let test_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    for _ in 0..REPEATS {
        let started = Instant::now();
        let mut encoder = device.create_command_encoder(&descriptor);
        stamps.mark(&mut encoder, &marker_view, 0);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("occlusion probe test"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&test_pipeline);
            pass.set_bind_group(0, &test_group, &[]);
            pass.dispatch_workgroups(BLOCKS.div_ceil(64), 1, 1);
        }
        stamps.mark(&mut encoder, &marker_view, 1);
        queue.submit(Some(encoder.finish()));
        wait(device);
        test_wall.push(started.elapsed().as_micros() as u64);
        let mut encoder = device.create_command_encoder(&descriptor);
        stamps.resolve(&mut encoder);
        queue.submit(Some(encoder.finish()));
        test_gpu.push(stamps.elapsed_us(device, 0, 1));
    }
    if let Some(error) = pollster::block_on(test_scope.pop()) {
        eprintln!("occlusion test validation error: {error:?}");
    }
    if let Some(message) = backend::take_error(&context.errors) {
        eprintln!("occlusion gpu error after test: {message}");
    }

    let visible_read = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("occlusion probe visible readback"),
        size: u64::from(BLOCKS) * 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&descriptor);
    encoder.copy_buffer_to_buffer(&visible, 0, &visible_read, 0, u64::from(BLOCKS) * 4);
    queue.submit(Some(encoder.finish()));
    let slice = visible_read.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    wait(device);
    receiver.recv().expect("callback").expect("map");
    let visible_values = {
        let view = slice.get_mapped_range().expect("view");
        bytemuck::cast_slice::<u8, u32>(&view).to_vec()
    };
    visible_read.unmap();

    let expected = expected_visible(&block_data, &tile_values, &m);
    let mismatches = visible_values
        .iter()
        .zip(expected.iter())
        .filter(|(observed, expected)| observed != expected)
        .count();
    let visible_count = visible_values.iter().filter(|value| **value == 1).count();
    eprintln!(
        "occlusion test verify blocks={BLOCKS} visible={visible_count} mismatches={mismatches}"
    );

    eprintln!(
        "occlusion reduce repeats={REPEATS} wall_us_p50={} gpu_us_p50={} tiles={}",
        median(&reduce_wall),
        median(&reduce_gpu),
        COLUMNS * ROWS
    );
    eprintln!(
        "occlusion test repeats={REPEATS} wall_us_p50={} gpu_us_p50={} blocks={BLOCKS}",
        median(&test_wall),
        median(&test_gpu)
    );
}
