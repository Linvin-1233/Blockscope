#[cfg(test)]
mod order_tests;
mod render;
mod setup;

use super::super::bin::worker_count;
use super::super::geometry::{bounds, dot3};
use super::super::project::Triangle;
use super::super::{GpuStageTimings, RenderStatistics};
use super::translucent::TranslucentStore;
use super::vertex::Viewport;
use super::{
    GpuFailure, atlas, backend, compact, cull, draw, instance, resolve, state_table, targets,
};
use crate::{Camera, LightingProfile, RenderError, RenderOptions, RenderOutput};
use blockscope_material::TextureSet;
use blockscope_mesh::{Mesh, NO_TEXTURE, RenderLayer};
use blockscope_scene::{Bounds, Scene};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;

const MAX_INSTANCE_BYTES: usize =
    backend::MAX_INSTANCE_BATCH_BYTES as usize / std::mem::size_of::<instance::GpuQuad>();

/// Static scenes can use larger regions than Sodium's dynamic chunk world:
/// 16 x 4 x 16 pages, or 256 x 64 x 256 blocks.
const REGION_BLOCKS: [i32; 3] = [256, 64, 256];

struct ResidentBatch {
    buffer: wgpu::Buffer,
    count: u32,
}

pub(super) struct ResidentRegion {
    pub(super) bounds: Bounds,
    /// Compact instances laid out as six contiguous face-group ranges.
    pub(super) compact: wgpu::Buffer,
    pub(super) compact_ranges: [(u32, u32); compact::COMPACT_FACE_GROUPS],
}

/// Full-record instances that did not qualify for the compact record. One
/// global buffer so entity quads scattered across regions do not cost a
/// buffer per region. Not frustum-culled per region.
pub(super) struct FallbackBatch {
    pub(super) buffer: wgpu::Buffer,
    pub(super) ranges: [(u32, u32); instance::FACE_GROUP_COUNT],
}

/// One region's translucent quads as compact records, drawn after the opaque
/// pass through the WBOIT pipelines. Same shape as [`ResidentRegion`] minus
/// the opaque face-group semantics.
pub(super) struct TranslucentRegion {
    pub(super) bounds: Bounds,
    /// `CompactQuad`s laid out as six contiguous face-group ranges.
    pub(super) buffer: wgpu::Buffer,
    pub(super) ranges: [(u32, u32); compact::COMPACT_FACE_GROUPS],
}

/// One region's block instances for the state layout, with the runs of
/// consecutive records that share a state.
pub(super) struct StateRegion {
    pub(super) bounds: Bounds,
    /// `InstanceRecord`s sorted by state id.
    pub(super) instances: wgpu::Buffer,
    pub(super) runs: Vec<backend::StateRun>,
}

/// Uniform buffer holding one `Region` origin per region, addressed with
/// dynamic offsets. The buffer field is kept alive so the bind group's
/// backing resource is not dropped while the session lives. `stride` is the
/// per-slot byte distance, padded to the device's dynamic offset alignment.
pub(super) struct RegionUniforms {
    pub(super) _buffer: wgpu::Buffer,
    pub(super) bind_group: wgpu::BindGroup,
    pub(super) stride: u32,
}

/// Resident translucent geometry for the WBOIT session: compact records per
/// region, plus full records for the quads that did not qualify.
struct GpuTranslucentResident {
    regions: Vec<TranslucentRegion>,
    region_uniforms: RegionUniforms,
    fallback: Option<FallbackBatch>,
    quads: u64,
    fallback_quads: u64,
    /// Bytes actually uploaded: compact regions plus the fallback records.
    bytes: u64,
}

/// Upper bound for the resident translucent arenas. The budget check in
/// `new_inner` is the real limiter; this cap only exists so an absurd
/// request fails with a clear message instead of an allocation. The old
/// 256 MiB cap assumed the CPU sorted path was cheaper for large buffers;
/// measurement reversed that (see `docs/performance-interactive.md`).
const MAX_GPU_TRANSLUCENT_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Static translucent data copied out of the mesh pages once. Re-projecting a
/// video frame then skips opaque quads and repeated page decoding.
struct ResidentTranslucent {
    quads: Vec<TranslucentQuad>,
}

struct TranslucentQuad {
    positions: [[f64; 3]; 4],
    normal: [f32; 3],
    color: [u8; 4],
    shade: f32,
    ao: [u8; 4],
    uvs: [[i16; 2]; 4],
    texture: u16,
}

impl ResidentTranslucent {
    fn build(mesh: &Mesh, lighting: LightingProfile) -> Self {
        let mut quads = Vec::new();
        for page in &mesh.pages {
            for quad in &page.quads {
                if quad.layer != RenderLayer::Translucent {
                    continue;
                }
                let normal = page.quad_normal(quad);
                let local = page.quad_positions(quad);
                let mut positions = [[0.0f64; 3]; 4];
                for (index, position) in local.iter().enumerate() {
                    positions[index] = [
                        f64::from(page.origin[0]) + f64::from(position[0]),
                        f64::from(page.origin[1]) + f64::from(position[1]),
                        f64::from(page.origin[2]) + f64::from(position[2]),
                    ];
                }
                let shade = if quad.shade {
                    lighting.face_shade(normal)
                } else {
                    1.0
                };
                let ao = match lighting {
                    LightingProfile::FlatV1 => [3u8; 4],
                    LightingProfile::SimpleAoV1 => quad.ao,
                };
                quads.push(TranslucentQuad {
                    positions,
                    normal,
                    color: quad.color,
                    shade,
                    ao,
                    uvs: quad.uvs(),
                    texture: quad.texture,
                });
            }
        }
        Self { quads }
    }

    fn project(
        &self,
        camera: &Camera,
        statistics: &mut RenderStatistics,
        translucent: &mut Vec<Triangle>,
        parallel: &mut super::ParallelOrder,
    ) {
        for quad in &self.quads {
            if dot3(
                [
                    f64::from(quad.normal[0]),
                    f64::from(quad.normal[1]),
                    f64::from(quad.normal[2]),
                ],
                camera.forward(),
            ) >= 0.0
            {
                statistics.culled_backfaces += 1;
                continue;
            }

            let mut projected = [[0.0f64; 3]; 4];
            for (index, position) in quad.positions.iter().enumerate() {
                projected[index] = camera.project(*position);
            }

            for indices in [[0usize, 1, 2], [0, 2, 3]] {
                let points = [
                    projected[indices[0]],
                    projected[indices[1]],
                    projected[indices[2]],
                ];
                let bbox = bounds(&points);
                if bbox[0] > bbox[2] || bbox[1] > bbox[3] {
                    continue;
                }

                statistics.translucent_triangles += 1;
                if quad.texture != NO_TEXTURE {
                    statistics.textured_triangles += 1;
                }
                statistics.triangles += 1;
                parallel.record(&quad.positions, camera);
                let depth_key = (points[0][2] + points[1][2] + points[2][2]) / 3.0;
                translucent.push(Triangle {
                    sampling: crate::rasterizer::project::Sampling::Regular,
                    large: super::super::project::spans_blocks(&quad.positions),
                    plane: 0,
                    points: points.map(|point| point.map(|value| value as f32)),
                    color: quad.color,
                    shade: quad.shade,
                    ao: [
                        quad.ao[indices[0]],
                        quad.ao[indices[1]],
                        quad.ao[indices[2]],
                    ],
                    uvs: [
                        quad.uvs[indices[0]],
                        quad.uvs[indices[1]],
                        quad.uvs[indices[2]],
                    ],
                    texture: quad.texture,
                    depth_key,
                });
            }
        }
    }
}

/// Public view of the admission layout decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutDecision {
    /// Whether the state layout is the smaller candidate.
    pub state_smaller: bool,
    /// Bytes the compact arena would upload.
    pub arena_bytes: u64,
    /// Bytes the state layout would upload: shared table plus instances
    /// plus side table.
    pub state_bytes: u64,
}

/// Which resident paths an interactive session uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionMode {
    /// Offline flat batch path.
    Offline,
    /// Compact arena with CPU-sorted translucency.
    Arena,
    /// Compact arena with CPU-sorted translucency, forced even when the
    /// state layout is the smaller candidate.
    ArenaForced,
    /// Compact arena with compact WBOIT translucency.
    ArenaWboit,
    /// Block-state instancing for opaque/cutout with CPU-sorted
    /// translucency. Forces the state layout regardless of admission so
    /// tests can compare it against the arena on the same mesh.
    State,
}

/// Reusable GPU session for a fixed mesh and a sequence of cameras.
///
/// Opaque and cutout quads are encoded into resident vertex buffers once, so a
/// video frame loop only rewrites the camera uniform and re-projects the
/// translucent layer. This is the session shape the video renderer needs; the
/// resident geometry must fit the adapter working set, so large scenes still
/// use the streaming [`super::GpuRenderSession`] path.
pub struct GpuFrameSession<'a> {
    context: Arc<backend::GpuContext>,
    atlas: atlas::CachedAtlas,
    _mesh: &'a Mesh,
    bounds: Bounds,
    base_options: RenderOptions,
    width: u32,
    height: u32,
    row_stride: u32,
    readback_buffer: wgpu::Buffer,
    frame_origin: [i32; 3],
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    targets: targets::RenderTargets,
    translucent: Option<ResidentTranslucent>,
    gpu_translucent: Option<GpuTranslucentResident>,
    batches: Vec<ResidentBatch>,
    regions: Option<Vec<ResidentRegion>>,
    /// Present only when the state layout is resident. When set, `regions`
    /// is `None` and the arena fallback holds only unclaimed quads.
    state_regions: Option<Vec<StateRegion>>,
    state_buffers: Option<state_table::StateTableBuffers>,
    fallback: Option<FallbackBatch>,
    region_uniforms: Option<RegionUniforms>,
    face_shade_bind_group: Option<wgpu::BindGroup>,
    resident_quads: u64,
    compact_quads: u64,
    fallback_quads: u64,
    resident_bytes: u64,
    /// Subset of `resident_bytes` held by the WBOIT translucent arenas.
    /// Zero for the sorted translucent path.
    translucent_bytes: u64,
    /// Translucent quads uploaded as 32-byte compact records, and those
    /// kept as 92-byte full records because they did not qualify. Zero for
    /// the sorted translucent path.
    translucent_quads: u64,
    translucent_fallback_quads: u64,
    /// Timestamp queries for interactive sessions on adapters that support
    /// them. `None` for offline sessions and unsupported adapters.
    timer: Option<backend::FrameTimer>,
    /// Admission's layout decision for a structured mesh: both candidate
    /// byte counts and which one is smaller. `None` for unstructured meshes
    /// and offline sessions.
    layout_choice: Option<state_table::LayoutChoice>,
    /// Page graph for occlusion culling, built once for interactive
    /// sessions. `None` for the offline flat path.
    page_graph: Option<cull::PageGraph>,
    /// Mesh pages per resident region, in resident-region order, so a region
    /// is skipped only when every one of its pages is occluded.
    region_pages: Vec<Vec<[i32; 3]>>,
    /// Every page the mesh drew geometry for. Page statistics count these,
    /// not graph pages: a fully enclosed page has no quads after meshing and
    /// was never going to cost a draw. Pages outside the page graph (entity
    /// geometry) are never culled.
    mesh_pages: BTreeSet<[i32; 3]>,
    base_statistics: RenderStatistics,
    setup_timings: GpuStageTimings,
    frames_rendered: u64,
}

impl GpuFrameSession<'_> {
    /// Resident opaque/cutout instance bytes uploaded at construction.
    pub const fn resident_bytes(&self) -> u64 {
        self.resident_bytes
    }

    /// Number of opaque/cutout quads uploaded at construction.
    pub const fn resident_quads(&self) -> u64 {
        self.resident_quads
    }

    /// Quads uploaded as 32-byte compact records.
    pub const fn compact_quads(&self) -> u64 {
        self.compact_quads
    }

    /// Quads uploaded as 92-byte full records because they did not qualify
    /// for the compact record.
    pub const fn fallback_quads(&self) -> u64 {
        self.fallback_quads
    }

    /// Resident bytes held by the WBOIT translucent arenas, a subset of
    /// [`Self::resident_bytes`]. Zero when translucent geometry is sorted on
    /// the CPU.
    pub const fn translucent_bytes(&self) -> u64 {
        self.translucent_bytes
    }

    /// Translucent quads uploaded as 32-byte compact records into per-region
    /// arenas. Zero when translucent geometry is sorted on the CPU.
    pub const fn translucent_quads(&self) -> u64 {
        self.translucent_quads
    }

    /// Translucent quads uploaded as 92-byte full records because they did
    /// not qualify for the compact record.
    pub const fn translucent_fallback_quads(&self) -> u64 {
        self.translucent_fallback_quads
    }

    /// Graphics backend used by this session's adapter.
    pub fn adapter_backend(&self) -> wgpu::Backend {
        self.context.adapter.get_info().backend
    }

    /// Nanoseconds per timestamp tick, or `None` when timestamp queries are
    /// unavailable and GPU time is reported as `"wall_clock"`.
    pub fn timestamp_period_ns(&self) -> Option<f32> {
        self.timer.as_ref().map(|timer| timer.period_ns)
    }

    /// Number of regions uploaded at construction, for either resident
    /// layout. Zero for the offline flat path.
    pub fn regions(&self) -> usize {
        self.state_regions
            .as_ref()
            .map_or_else(|| self.regions.as_ref().map_or(0, Vec::len), Vec::len)
    }

    /// Admission's layout decision for a structured mesh: the arena and
    /// state-layout candidate byte counts and which is smaller. `None` for
    /// unstructured meshes and offline sessions.
    ///
    /// Until the state draw path lands, the session uploads the arena even
    /// when the state layout is smaller; the choice is reported so the
    /// bench can record it.
    pub fn layout_choice(&self) -> Option<LayoutDecision> {
        self.layout_choice.map(|choice| LayoutDecision {
            state_smaller: choice.state,
            arena_bytes: choice.arena_bytes,
            state_bytes: choice.state_bytes,
        })
    }

    /// Internal output size of the resident session.
    pub const fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Color texture holding the most recent frame. Valid until the next draw.
    pub fn frame_texture(&self) -> &wgpu::Texture {
        &self.targets.color
    }

    /// View of the most recent frame. Valid until the next draw.
    pub fn frame_view(&self) -> &wgpu::TextureView {
        &self.targets.color_view
    }
}

#[derive(Default, Clone, Copy)]
struct RegionTotals {
    quads: u64,
    opaque: u64,
    cutout: u64,
    textured: u64,
    compact: u64,
    fallback: u64,
    compact_bytes: u64,
    fallback_bytes: u64,
}

/// CPU-side region encoding before upload. Admission is checked on these
/// byte counts before any GPU buffer is created.
struct EncodedRegion {
    origin: [i32; 3],
    bounds: Bounds,
    records: Vec<compact::CompactQuad>,
    compact_ranges: [(u32, u32); compact::COMPACT_FACE_GROUPS],
}

struct EncodedArena {
    regions: Vec<EncodedRegion>,
    fallback: Vec<instance::GpuQuad>,
    fallback_ranges: [(u32, u32); instance::FACE_GROUP_COUNT],
    totals: RegionTotals,
}

/// CPU-side translucent encoding before upload, mirroring [`EncodedArena`]
/// for the translucent layer only.
struct EncodedTranslucentArena {
    regions: Vec<EncodedRegion>,
    fallback: Vec<instance::GpuQuad>,
    fallback_ranges: [(u32, u32); instance::FACE_GROUP_COUNT],
    quads: u64,
    fallback_quads: u64,
}

impl EncodedTranslucentArena {
    fn bytes(&self) -> u64 {
        self.quads * std::mem::size_of::<compact::CompactQuad>() as u64
            + self.fallback_quads * std::mem::size_of::<instance::GpuQuad>() as u64
    }
}

/// Uniform buffer holding one `Region` origin per region, addressed with
/// dynamic offsets. Each slot is padded to the device's
/// `min_uniform_buffer_offset_alignment`, which is 64 on D3D12 and 256 on
/// Vulkan; a 16-byte stride fails validation on the second region.
pub(super) fn build_region_uniforms(
    device: &wgpu::Device,
    context: &backend::GpuContext,
    origins: &[[f32; 4]],
    label: &str,
) -> RegionUniforms {
    // Bind at least one slot even when no region qualified, so the bind
    // group is always valid and the fallback-only path still draws.
    let mut origins = origins.to_vec();
    if origins.is_empty() {
        origins.push([0.0; 4]);
    }
    let slot_bytes = compact::REGION_UNIFORM_SIZE as u32;
    let alignment = context
        .device
        .limits()
        .min_uniform_buffer_offset_alignment
        .max(slot_bytes);
    let stride = slot_bytes.div_ceil(alignment) * alignment;
    let mut bytes = Vec::with_capacity(origins.len() * stride as usize);
    for origin in &origins {
        bytes.extend_from_slice(bytemuck::bytes_of(origin));
        bytes.resize(bytes.len() + (stride - slot_bytes) as usize, 0);
    }
    let mut usage = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
    if device
        .features()
        .contains(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT)
    {
        usage |= wgpu::BufferUsages::STORAGE;
    }
    let origin_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: &bytes,
        usage,
    });
    let size =
        wgpu::BufferSize::new(u64::from(slot_bytes)).expect("region uniform size is a valid size");
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("blockscope gpu region bind group"),
        layout: &context.region_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &origin_buffer,
                offset: 0,
                size: Some(size),
            }),
        }],
    });
    RegionUniforms {
        _buffer: origin_buffer,
        bind_group,
        stride,
    }
}

fn region_visible(bounds: &Bounds, camera: &Camera, width: u32, height: u32) -> bool {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for x in [bounds.min[0] as f64, bounds.max_exclusive[0] as f64] {
        for y in [bounds.min[1] as f64, bounds.max_exclusive[1] as f64] {
            for z in [bounds.min[2] as f64, bounds.max_exclusive[2] as f64] {
                let point = camera.project([x, y, z]);
                min_x = min_x.min(point[0]);
                max_x = max_x.max(point[0]);
                min_y = min_y.min(point[1]);
                max_y = max_y.max(point[1]);
            }
        }
    }
    max_x >= 0.0 && min_x <= f64::from(width) && max_y >= 0.0 && min_y <= f64::from(height)
}

fn upload_batch(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scratch: &mut Vec<instance::GpuQuad>,
    batches: &mut Vec<ResidentBatch>,
    statistics: &mut RenderStatistics,
) -> Result<(), GpuFailure> {
    if scratch.is_empty() {
        return Ok(());
    }
    for quad in scratch.iter() {
        statistics.triangles += 2;
        match quad.layer() {
            1 => statistics.cutout_triangles += 2,
            _ => statistics.opaque_triangles += 2,
        }
        if quad.texture != NO_TEXTURE {
            statistics.textured_triangles += 2;
        }
    }
    let bytes: &[u8] = bytemuck::cast_slice(scratch);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("blockscope gpu resident instances"),
        size: bytes.len() as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, bytes);
    batches.push(ResidentBatch {
        buffer,
        count: u32::try_from(scratch.len()).map_err(|_| {
            GpuFailure::Failed(RenderError::gpu("resident batch exceeds u32 instances"))
        })?,
    });
    scratch.clear();
    Ok(())
}

fn elapsed_us(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX)
}
