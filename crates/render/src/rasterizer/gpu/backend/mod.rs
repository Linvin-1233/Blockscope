use super::GpuFailure;
use super::budget;
use super::vertex::{self, GpuVertex};
use crate::{Camera, RenderError, RenderOptions, RenderOutput};
use blockscope_material::TextureSet;
use blockscope_mesh::Mesh;
use blockscope_scene::Scene;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use wgpu::util::DeviceExt;

mod device;
mod passes;
pub(super) use passes::{
    StateRun, clear_color, clear_targets, clear_wboit_targets, composite_wboit, draw,
    draw_compact_pages, draw_compact_regions, draw_compact_regions_wboit, draw_instanced_regions,
    draw_wboit,
};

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
    mesh: OnceLock<MeshPipelines>,
    pub(super) navigation_compute: bool,
    pub(super) navigation_pipeline: [OnceLock<Option<super::residency::NavigationPipeline>>; 22],
    pub(super) resident_pipelines: OnceLock<super::residency::ResidentPipelines>,
    pub(super) wboit_supported: bool,
    /// Whether the adapter supports `TIMESTAMP_QUERY` and the device was
    /// created with it. Interactive sessions use this to pick a time source.
    pub(super) timestamp_supported: bool,
    /// Nanoseconds per timestamp tick, from `Queue::get_timestamp_period`.
    pub(super) timestamp_period_ns: f32,
    pub(super) working_set_bytes: u64,
    pub(super) errors: ErrorSlot,
}

// Ray navigation uses the layouts but none of the mesh pipelines.
pub(super) struct MeshPipelines {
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
}

impl GpuContext {
    pub(super) fn mesh(&self) -> &MeshPipelines {
        self.mesh.get_or_init(|| device::mesh_pipelines(self))
    }
}

static CONTEXT: OnceLock<Result<Arc<GpuContext>, String>> = OnceLock::new();

pub(super) fn shared_context() -> Result<Arc<GpuContext>, GpuFailure> {
    CONTEXT
        .get_or_init(|| {
            device::init_context()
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

pub(super) fn create_pipeline(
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
/// Wait and readback callers share the same timer. The mutex serializes
/// resolving and mapping the pending frame, and protects the cached ticks.
pub(super) struct FrameTimer {
    query_set: wgpu::QuerySet,
    resolve_buffer: wgpu::Buffer,
    readback_buffer: wgpu::Buffer,
    pub(super) period_ns: f32,
    metal: bool,
    state: Mutex<TimerState>,
}

enum PendingTimestampRead {
    Marker(wgpu::SubmissionIndex),
    Resolve(Option<wgpu::SubmissionIndex>),
}

#[derive(Default)]
struct TimerState {
    /// First written slot and raw ticks from the most recent resolved frame.
    resolved: Option<(u32, [u64; TIMESTAMP_SLOTS as usize])>,
    /// First written slot and the submission to collect for the pending frame.
    pending: Option<(u32, PendingTimestampRead)>,
}

impl FrameTimer {
    pub(super) fn new(context: &GpuContext) -> Self {
        let device = &context.device;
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
            period_ns: context.timestamp_period_ns,
            metal: context.adapter.get_info().backend == wgpu::Backend::Metal,
            state: Mutex::new(TimerState::default()),
        }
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

    pub(super) fn interactive_translucent_marker(
        &self,
        slot: u32,
    ) -> wgpu::RenderPassTimestampWrites<'_> {
        // Metal's vertex-start samples can precede an earlier pass's fragment-end
        // sample. Match the opaque end's stage for the remaining boundaries.
        if self.metal {
            self.timestamp_writes(None, Some(slot))
        } else {
            self.timestamp_writes(Some(slot), None)
        }
    }

    /// Submit the last marker without blocking the render path. Only slots
    /// from `first_slot` onward were written for this frame.
    pub(super) fn finish_frame(
        &self,
        context: &GpuContext,
        color: &wgpu::TextureView,
        first_slot: u32,
        last_marker: wgpu::RenderPassTimestampWrites<'_>,
    ) -> Result<(), String> {
        let marker = write_timestamp_marker(&context.device, &context.queue, color, last_marker);
        let mut state = self.state.lock().map_err(|error| error.to_string())?;
        // Defer Metal resolve until the samples are complete.
        // See crates/render/src/rasterizer/gpu/metal-timestamp-resolve.adr.md.
        let pending = if self.metal {
            PendingTimestampRead::Marker(
                marker.ok_or("could not submit the final GPU timestamp marker")?,
            )
        } else {
            PendingTimestampRead::Resolve(self.submit_resolve(context, first_slot))
        };
        state.pending = Some((first_slot, pending));
        Ok(())
    }

    fn submit_resolve(
        &self,
        context: &GpuContext,
        first_slot: u32,
    ) -> Option<wgpu::SubmissionIndex> {
        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("blockscope gpu timestamp resolve"),
            });
        encoder.resolve_query_set(
            &self.query_set,
            first_slot..TIMESTAMP_SLOTS,
            &self.resolve_buffer,
            0,
        );
        encoder.copy_buffer_to_buffer(
            &self.resolve_buffer,
            0,
            &self.readback_buffer,
            0,
            u64::from(wgpu::QUERY_SIZE * (TIMESTAMP_SLOTS - first_slot)),
        );
        context.queue.submit(Some(encoder.finish()))
    }

    /// Collect one pending frame, waiting only at readback.
    pub(super) fn read(&self, context: &GpuContext) -> Result<(), String> {
        let mut state = self.state.lock().map_err(|error| error.to_string())?;
        let Some((first_slot, pending)) = state.pending.take() else {
            return Ok(());
        };
        state.resolved = None;
        let device = &context.device;
        let resolve = match pending {
            PendingTimestampRead::Marker(marker) => {
                device
                    .poll(wgpu::PollType::Wait {
                        submission_index: Some(marker),
                        timeout: None,
                    })
                    .map_err(|error| format!("timestamp sample wait failed: {error}"))?;
                Some(
                    self.submit_resolve(context, first_slot)
                        .ok_or("could not submit the GPU timestamp resolve")?,
                )
            }
            PendingTimestampRead::Resolve(resolve) => resolve,
        };
        let (sender, receiver) = mpsc::channel();
        let bytes = u64::from(wgpu::QUERY_SIZE * (TIMESTAMP_SLOTS - first_slot));
        let slice = self.readback_buffer.slice(..bytes);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        if let Err(error) = device.poll(wgpu::PollType::Wait {
            submission_index: resolve,
            timeout: None,
        }) {
            self.readback_buffer.unmap();
            return Err(format!("timestamp readback wait failed: {error}"));
        }
        // Another thread polling the shared device can own this callback.
        receiver
            .recv()
            .map_err(|e| format!("timestamp callback failed: {e}"))?
            .map_err(|e| format!("timestamp readback failed: {e}"))?;
        let mut ticks = [0u64; TIMESTAMP_SLOTS as usize];
        let mapped = slice.get_mapped_range().map(|view| {
            for (tick, bytes) in ticks[first_slot as usize..]
                .iter_mut()
                .zip(view.as_chunks::<{ wgpu::QUERY_SIZE as usize }>().0)
            {
                *tick = u64::from_le_bytes(*bytes);
            }
        });
        self.readback_buffer.unmap();
        mapped.map_err(|error| format!("timestamp map failed: {error}"))?;
        state.resolved = Some((first_slot, ticks));
        Ok(())
    }

    /// Microseconds between two slots, starting at the first written slot
    /// if the requested interval begins before it.
    pub(super) fn elapsed_us(&self, begin: u32, end: u32) -> u64 {
        let Ok(state) = self.state.lock() else {
            return 0;
        };
        let Some((first_slot, ticks)) = state.resolved else {
            return 0;
        };
        if end < first_slot {
            return 0;
        }
        let begin = begin.max(first_slot);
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
    timestamp_writes: wgpu::RenderPassTimestampWrites<'_>,
) -> Option<wgpu::SubmissionIndex> {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu timestamp marker"),
    });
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
    queue.submit(Some(encoder.finish()))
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

    map_readback(device, buffer, buffer.size(), resolve)
}

pub(super) fn map_readback<T>(
    device: &wgpu::Device,
    buffer: &wgpu::Buffer,
    size: u64,
    resolve: impl FnOnce(&[u8]) -> T,
) -> Result<T, GpuFailure> {
    map_readback_after(device, buffer, size, None, None, resolve)
}

// The producer can finish before later passes that don't touch this buffer.
pub(super) fn map_readback_after<T>(
    device: &wgpu::Device,
    buffer: &wgpu::Buffer,
    size: u64,
    submission_index: Option<wgpu::SubmissionIndex>,
    timeout: Option<std::time::Duration>,
    resolve: impl FnOnce(&[u8]) -> T,
) -> Result<T, GpuFailure> {
    let slice = buffer.slice(..size);
    let (sender, receiver) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index,
            timeout,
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
