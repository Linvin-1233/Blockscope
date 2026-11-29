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
                let depth_key = (points[0][2] + points[1][2] + points[2][2]) / 3.0;
                translucent.push(Triangle {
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

impl<'a> GpuFrameSession<'a> {
    /// Upload the opaque/cutout mesh once. `options` supplies the output size,
    /// lighting profile, background, and initial camera framing.
    pub fn new(
        scene: &Scene,
        mesh: &'a Mesh,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
    ) -> Result<Self, RenderError> {
        Self::new_inner(scene, mesh, options, textures, SessionMode::Offline)
            .map_err(GpuFailure::into_error)
    }

    /// Create a session with region grouping, face-direction groups, and
    /// per-frame frustum culling. The offline `new` constructor keeps the
    /// original flat batch path. Translucent geometry still uses the CPU sorted
    /// path.
    ///
    /// Scenes containing billboard quads are rejected with
    /// `BILLBOARD_UNSUPPORTED`; the compact shader cannot orient them.
    pub fn new_interactive(
        scene: &Scene,
        mesh: &'a Mesh,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
    ) -> Result<Self, RenderError> {
        Self::new_inner(scene, mesh, options, textures, SessionMode::Arena)
            .map_err(GpuFailure::into_error)
    }

    /// Interactive session with compact WBOIT translucency: translucent quads
    /// are resident as 32-byte records in per-region arenas and drawn through
    /// the WBOIT pipelines after the opaque pass. This is an opt-in
    /// approximation; compare it with the sorted path before using it for
    /// final output.
    pub fn new_interactive_wboit(
        scene: &Scene,
        mesh: &'a Mesh,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
    ) -> Result<Self, RenderError> {
        Self::new_inner(scene, mesh, options, textures, SessionMode::ArenaWboit)
            .map_err(GpuFailure::into_error)
    }

    /// Interactive session forced onto the block-state layout. Admission
    /// normally picks the smaller layout; this constructor is for parity
    /// tests and benchmarks that need both layouts on one mesh.
    pub fn new_interactive_state(
        scene: &Scene,
        mesh: &'a Mesh,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
    ) -> Result<Self, RenderError> {
        Self::new_inner(scene, mesh, options, textures, SessionMode::State)
            .map_err(GpuFailure::into_error)
    }

    /// Interactive session forced onto the compact arena even when the state
    /// layout is the smaller candidate. For benchmarks that need the arena's
    /// cost on a scene admission would otherwise draw through the state path.
    pub fn new_interactive_arena(
        scene: &Scene,
        mesh: &'a Mesh,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
    ) -> Result<Self, RenderError> {
        Self::new_inner(scene, mesh, options, textures, SessionMode::ArenaForced)
            .map_err(GpuFailure::into_error)
    }

    fn new_inner(
        scene: &Scene,
        mesh: &'a Mesh,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
        mode: SessionMode,
    ) -> Result<Self, GpuFailure> {
        let interactive = mode != SessionMode::Offline;
        let gpu_translucent = mode == SessionMode::ArenaWboit;
        let setup_started = Instant::now();
        options.validate().map_err(GpuFailure::Unavailable)?;
        if interactive {
            // The compact shader has no per-quad camera-facing mode, so a
            // billboard would render with a fixed orientation. Refuse the
            // session with a count instead of drawing it wrong.
            let billboards = mesh
                .pages
                .iter()
                .flat_map(|page| page.quads.iter())
                .filter(|quad| quad.billboard != blockscope_mesh::BillboardMode::None)
                .count();
            if billboards > 0 {
                return Err(GpuFailure::Unavailable(RenderError::billboard_unsupported(
                    billboards,
                )));
            }
        }
        let camera = Camera::new(&scene.bounds, options).map_err(GpuFailure::Unavailable)?;
        let context = backend::shared_context()?;
        let device = &context.device;
        let queue = &context.queue;
        let _ = backend::take_error(&context.errors);

        let width = options.internal_width();
        let height = options.internal_height();
        let limits = device.limits();
        if width > limits.max_texture_dimension_2d || height > limits.max_texture_dimension_2d {
            return Err(GpuFailure::Unavailable(RenderError::unavailable(format!(
                "output {width}x{height} exceeds the GPU texture limit {}",
                limits.max_texture_dimension_2d
            ))));
        }
        let row_stride = backend::align_to(
            width as usize * 4,
            wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize,
        );
        let readback_bytes = row_stride as u64 * u64::from(height);
        if readback_bytes > limits.max_buffer_size {
            return Err(GpuFailure::Unavailable(RenderError::unavailable(format!(
                "readback needs {readback_bytes} bytes, GPU buffer limit is {}",
                limits.max_buffer_size
            ))));
        }

        let readback_buffer = backend::create_readback_buffer(device, readback_bytes);
        let (gpu_camera, frame_origin) =
            super::camera_uniform(scene, &camera).map_err(GpuFailure::Unavailable)?;
        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope gpu frame camera"),
            contents: bytemuck::bytes_of(&gpu_camera),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blockscope gpu frame camera bind group"),
            layout: &context.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        let atlas_started = Instant::now();
        let atlas_budget = super::budget::atlas_cache_budget(context.working_set_bytes);
        let atlas = atlas::get_or_build(
            device,
            queue,
            &context.bind_group_layout,
            textures,
            limits.max_texture_dimension_2d,
            atlas_budget,
        )
        .map_err(GpuFailure::Unavailable)?;
        let atlas_us = elapsed_us(atlas_started);

        let encode_started = Instant::now();
        let mut statistics = RenderStatistics {
            width: options.width,
            height: options.height,
            supersample: options.supersample,
            internal_width: width,
            internal_height: height,
            backend_used: crate::RenderBackend::Gpu,
            ..Default::default()
        };

        // Encode on the CPU first so admission uses the real arena sizes
        // instead of an estimate. Nothing is uploaded until the budget check
        // passes. The instanced WBOIT baseline also keeps translucent quads
        // resident as full records, so those bytes count against admission
        // too instead of being allocated after the check.
        let arena = interactive.then(|| encode_arena(mesh, options, frame_origin));
        // Occlusion graph for the interactive layouts, built once from the
        // scene. The mesh pages are grouped per region key so each resident
        // region can be matched with the pages it draws.
        let page_graph =
            interactive.then(|| cull::PageGraph::new(scene, cull::opaque_full_cube_predicate()));
        let pages_by_key = page_graph.as_ref().map(|_| {
            // Mesh page origins are block coordinates; the graph is keyed by
            // page index, so convert once here.
            let mut by_key: BTreeMap<[i32; 3], Vec<[i32; 3]>> = BTreeMap::new();
            for page in &mesh.pages {
                by_key
                    .entry(region_key(page.origin))
                    .or_default()
                    .push(cull::page_of(page.origin.map(i64::from)));
            }
            by_key
        });
        let mesh_pages: BTreeSet<[i32; 3]> =
            pages_by_key.as_ref().map_or_else(BTreeSet::new, |by_key| {
                by_key.values().flatten().copied().collect()
            });
        let opaque_bytes = match &arena {
            Some(arena) => arena.totals.compact_bytes + arena.totals.fallback_bytes,
            None => mesh
                .statistics
                .opaque_quads
                .saturating_add(mesh.statistics.cutout_quads)
                .saturating_mul(std::mem::size_of::<instance::GpuQuad>() as u64),
        };
        // A structured mesh also has a state-instanced candidate: one shared
        // geometry table, one record per block, one side entry per block,
        // plus the arena for quads no instance claims. Both byte counts are
        // known now; the smaller is the chosen layout.
        let state_candidate = arena.as_ref().and_then(|_| {
            (!mesh.states.is_empty()).then(|| {
                let table = state_table::StateTable::build(&mesh.states, options);
                let mut by_region: BTreeMap<[i32; 3], Vec<(usize, &blockscope_mesh::MeshPage)>> =
                    BTreeMap::new();
                for (index, page) in mesh.pages.iter().enumerate() {
                    by_region
                        .entry(region_key(page.origin))
                        .or_default()
                        .push((index, page));
                }
                let mut instances = Vec::new();
                let mut instance_bytes = 0u64;
                for (key, pages) in by_region {
                    let origin = region_origin(key);
                    let encoded = state_table::encode_instances(&table, &pages, origin);
                    instance_bytes += state_table::instance_layout_bytes(&table, &encoded);
                    instances.push(encoded);
                }
                // The state table is shared by every region and uploads once.
                let bytes = table.bytes() + instance_bytes;
                (table, instances, bytes)
            })
        });
        let translucent_resident = gpu_translucent && context.wboit_supported;
        // Encode the translucent layer on the CPU first as well, so admission
        // counts the real compact bytes instead of a 92-byte estimate.
        let translucent_arena =
            translucent_resident.then(|| encode_translucent_arena(mesh, options, frame_origin));
        let translucent_bytes = translucent_arena.as_ref().map_or(0, |arena| arena.bytes());
        let targets_bytes = super::budget::estimate_session_bytes(
            width,
            height,
            1,
            context.wboit_supported,
            0,
            0,
            atlas.bytes,
        );
        // The arena wins whenever it fits; the state layout is the fallback
        // for scenes the arena cannot hold. See `choose_layout`.
        let arena_fits = targets_bytes
            .saturating_add(opaque_bytes)
            .saturating_add(translucent_bytes)
            <= context.working_set_bytes;
        let layout_choice = state_candidate.as_ref().map(|(_, _, state_bytes)| {
            state_table::choose_layout(opaque_bytes, *state_bytes, arena_fits)
        });
        if let Some(choice) = layout_choice {
            statistics.arena_candidate_bytes = choice.arena_bytes;
            statistics.state_candidate_bytes = choice.state_bytes;
        }
        // The budget check must validate what will actually be uploaded, not
        // what admission preferred: a forced constructor can override the
        // choice.
        let use_state = state_candidate.is_some()
            && (mode == SessionMode::State
                || (mode != SessionMode::ArenaForced
                    && layout_choice.is_some_and(|choice| choice.state)));
        let state_bytes = state_candidate.as_ref().map_or(0, |(_, _, bytes)| *bytes);
        let resident_bytes =
            if use_state { state_bytes } else { opaque_bytes }.saturating_add(translucent_bytes);
        let required = targets_bytes.saturating_add(resident_bytes);
        if required > context.working_set_bytes {
            let layout = if use_state {
                "state layout"
            } else {
                "compact arena"
            };
            return Err(GpuFailure::Unavailable(RenderError::unavailable(format!(
                "{layout} needs {required} bytes, 60% VRAM budget is {}",
                context.working_set_bytes
            ))));
        }

        let targets = targets::create(&context, width, height, options.background)?;
        let gpu_translucent = match translucent_arena {
            Some(arena) => {
                if arena.bytes() > MAX_GPU_TRANSLUCENT_BYTES {
                    return Err(GpuFailure::Unavailable(RenderError::unavailable(format!(
                        "translucent arenas need {} bytes, over the {} byte resident limit",
                        arena.bytes(),
                        MAX_GPU_TRANSLUCENT_BYTES
                    ))));
                }
                Some(upload_translucent_arena(
                    device,
                    &context,
                    arena,
                    frame_origin,
                ))
            }
            None => None,
        };
        let translucent = if gpu_translucent.is_some() {
            None
        } else {
            Some(ResidentTranslucent::build(mesh, options.lighting))
        };

        // Report what is actually resident, not what admission preferred:
        // the forced constructors override the choice. `use_state` was
        // decided above, before the budget check.
        if layout_choice.is_some() {
            statistics.resident_layout = if use_state { "state" } else { "arena" }.to_string();
        }
        // Filled by whichever layout uploads, in resident-region order.
        let mut region_pages: Vec<Vec<[i32; 3]>> = Vec::new();
        let (
            batches,
            regions,
            fallback,
            region_uniforms,
            face_shade_bind_group,
            compact_quads,
            fallback_quads,
            resident_quads,
            state_regions,
            state_buffers,
        ) = if let (Some((table, instances, _)), true) = (state_candidate, use_state) {
            let (state_regions, fallback, region_uniforms, state_buffers) = upload_state(
                device,
                &context,
                &table,
                instances,
                mesh,
                options,
                frame_origin,
            )?;
            // `upload_state` walks the region keys of `mesh.pages` in sorted
            // order, the same order as `pages_by_key`.
            if let Some(by_key) = &pages_by_key {
                region_pages = by_key.values().cloned().collect();
            }
            let instance_count: u64 = state_regions
                .iter()
                .map(|region| {
                    region
                        .runs
                        .iter()
                        .map(|run| u64::from(run.count))
                        .sum::<u64>()
                })
                .sum();
            let fallback_count = fallback.as_ref().map_or(0, |batch| {
                batch
                    .ranges
                    .iter()
                    .map(|(_, count)| u64::from(*count))
                    .sum()
            });
            statistics.triangles = arena
                .as_ref()
                .map_or(0, |arena| (arena.totals.opaque + arena.totals.cutout) * 2);
            statistics.opaque_triangles = arena.as_ref().map_or(0, |arena| arena.totals.opaque * 2);
            statistics.cutout_triangles = arena.as_ref().map_or(0, |arena| arena.totals.cutout * 2);
            statistics.textured_triangles =
                arena.as_ref().map_or(0, |arena| arena.totals.textured * 2);
            let face_shade_bind_group =
                build_face_shade_bind_group(device, &context, options.lighting);
            (
                Vec::new(),
                None,
                fallback,
                Some(region_uniforms),
                Some(face_shade_bind_group),
                instance_count,
                fallback_count,
                instance_count + fallback_count,
                Some(state_regions),
                Some(state_buffers),
            )
        } else if let Some(arena) = arena {
            let totals = arena.totals;
            // Encoded regions carry their block origin; the key is that
            // origin in region units. Regions with no compact quads were
            // dropped, so the index order differs from `pages_by_key`.
            if let Some(by_key) = &pages_by_key {
                region_pages = arena
                    .regions
                    .iter()
                    .map(|region| {
                        let key = std::array::from_fn(|axis| {
                            region.origin[axis].div_euclid(REGION_BLOCKS[axis])
                        });
                        by_key.get(&key).cloned().unwrap_or_default()
                    })
                    .collect();
            }
            statistics.triangles = totals
                .opaque
                .saturating_add(totals.cutout)
                .saturating_mul(2);
            statistics.opaque_triangles = totals.opaque.saturating_mul(2);
            statistics.cutout_triangles = totals.cutout.saturating_mul(2);
            statistics.textured_triangles = totals.textured.saturating_mul(2);
            let compact = totals.compact;
            let fallback_count = totals.fallback;
            let quads = totals.quads;
            let (regions, fallback, region_uniforms) =
                upload_arena(device, &context, arena, frame_origin);
            let face_shade_bind_group =
                build_face_shade_bind_group(device, &context, options.lighting);
            (
                Vec::new(),
                Some(regions),
                fallback,
                Some(region_uniforms),
                Some(face_shade_bind_group),
                compact,
                fallback_count,
                quads,
                None,
                None,
            )
        } else {
            let mut batches = Vec::new();
            let mut scratch: Vec<instance::GpuQuad> = Vec::new();
            let mut resident_quads = 0u64;
            for page in &mesh.pages {
                instance::encode_page(page, None, options, frame_origin, &mut scratch);
                if scratch.len() >= MAX_INSTANCE_BYTES {
                    upload_batch(device, queue, &mut scratch, &mut batches, &mut statistics)?;
                    resident_quads += batches.last().map_or(0, |batch| u64::from(batch.count));
                }
            }
            if !scratch.is_empty() {
                upload_batch(device, queue, &mut scratch, &mut batches, &mut statistics)?;
                resident_quads += batches.last().map_or(0, |batch| u64::from(batch.count));
            }
            (
                batches,
                None,
                None,
                None,
                None,
                0,
                0,
                resident_quads,
                None,
                None,
            )
        };
        let encode_us = elapsed_us(encode_started);

        let mut setup_timings = GpuStageTimings {
            atlas_us,
            atlas_cache_hit: atlas.cache_hit,
            wboit_used: targets.wboit.is_some(),
            encode_us,
            ..Default::default()
        };
        setup_timings.setup_us = elapsed_us(setup_started);

        let uploaded_translucent_bytes = gpu_translucent.as_ref().map_or(0, |gpu| gpu.bytes);
        let (translucent_quads, translucent_fallback_quads) = gpu_translucent
            .as_ref()
            .map_or((0, 0), |gpu| (gpu.quads, gpu.fallback_quads));
        let timer = if interactive && context.timestamp_supported {
            Some(backend::FrameTimer::new(
                device,
                context.timestamp_period_ns,
            ))
        } else {
            None
        };
        Ok(Self {
            context,
            atlas,
            _mesh: mesh,
            bounds: scene.bounds,
            base_options: options.clone(),
            width,
            height,
            row_stride: row_stride as u32,
            readback_buffer,
            frame_origin,
            camera_buffer,
            camera_bind_group,
            targets,
            translucent,
            gpu_translucent,
            batches,
            regions,
            state_regions,
            state_buffers,
            fallback,
            region_uniforms,
            face_shade_bind_group,
            resident_quads,
            compact_quads,
            fallback_quads,
            resident_bytes: if use_state {
                state_bytes.saturating_add(uploaded_translucent_bytes)
            } else {
                opaque_bytes.saturating_add(uploaded_translucent_bytes)
            },
            translucent_bytes: uploaded_translucent_bytes,
            translucent_quads,
            translucent_fallback_quads,
            timer,
            layout_choice,
            page_graph,
            region_pages,
            mesh_pages,
            base_statistics: statistics,
            setup_timings,
            frames_rendered: 0,
        })
    }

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

    /// Draw one frame without reading it back. The result stays in
    /// [`Self::frame_texture`] until the next frame.
    pub fn render_frame_no_readback(
        &mut self,
        options: &RenderOptions,
    ) -> Result<RenderStatistics, RenderError> {
        self.draw_frame_inner(options)
            .map_err(GpuFailure::into_error)
    }

    /// Wait for submitted GPU work to finish. This is the conservative timing
    /// hook for callers that do not have timestamp queries enabled yet. When
    /// timestamps are active, this also reads the most recent frame's resolve.
    pub fn wait_for_gpu(&self) -> Result<(), RenderError> {
        self.context
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(|_| ())
            .map_err(|error| RenderError::gpu(format!("GPU wait failed: {error}")))?;
        self.read_timestamps()
    }

    /// Read the previous frame's timestamp resolve if one is pending. The
    /// resolve copy was submitted at the end of the last frame; polling until
    /// the device is idle guarantees it has completed.
    fn read_timestamps(&self) -> Result<(), RenderError> {
        let Some(timer) = &self.timer else {
            return Ok(());
        };
        if !timer.has_pending_resolve() {
            return Ok(());
        }
        self.context
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| RenderError::gpu(format!("GPU wait failed: {error}")))?;
        timer.read(&self.context.device).map_err(RenderError::gpu)
    }

    /// Read back the most recent frame using the session's base options.
    pub fn readback_frame(&self) -> Result<RenderOutput, RenderError> {
        self.readback_inner(&self.base_options)
            .map(|(rgba, _, _)| RenderOutput {
                width: self.base_options.width,
                height: self.base_options.height,
                rgba,
                statistics: self.base_statistics.clone(),
            })
            .map_err(GpuFailure::into_error)
    }

    /// Render one camera frame from the resident mesh.
    pub fn render_frame(&mut self, options: &RenderOptions) -> Result<RenderOutput, RenderError> {
        self.render_frame_inner(options)
            .map_err(GpuFailure::into_error)
    }

    fn render_frame_inner(&mut self, options: &RenderOptions) -> Result<RenderOutput, GpuFailure> {
        let mut statistics = self.draw_frame_inner(options)?;
        let (rgba, readback_us, resolve_us) = self.readback_inner(options)?;
        statistics.gpu.readback_us = readback_us;
        statistics.gpu.resolve_us = resolve_us;
        statistics.gpu.total_us = statistics
            .gpu
            .total_us
            .saturating_add(readback_us)
            .saturating_add(resolve_us);
        Ok(RenderOutput {
            width: options.width,
            height: options.height,
            rgba,
            statistics,
        })
    }

    fn draw_frame_inner(
        &mut self,
        options: &RenderOptions,
    ) -> Result<RenderStatistics, GpuFailure> {
        options.validate().map_err(GpuFailure::Unavailable)?;
        if options.internal_width() != self.width || options.internal_height() != self.height {
            return Err(GpuFailure::Unavailable(RenderError::invalid(
                "frame size must match the resident session",
            )));
        }
        if options.supersample != self.base_options.supersample {
            return Err(GpuFailure::Unavailable(RenderError::invalid(
                "frame supersample must match the resident session",
            )));
        }
        if options.lighting != self.base_options.lighting {
            return Err(GpuFailure::Unavailable(RenderError::invalid(
                "frame lighting must match the resident session",
            )));
        }
        // Collect the previous frame's GPU timestamps before this frame
        // overwrites the query set.
        self.read_timestamps().map_err(GpuFailure::Failed)?;

        let frame_started = Instant::now();
        let camera = Camera::new(&self.bounds, options).map_err(GpuFailure::Unavailable)?;
        let gpu_camera =
            super::camera_uniform_for_bounds_with_origin(&self.bounds, &camera, self.frame_origin)
                .map_err(GpuFailure::Unavailable)?;
        self.context
            .queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&gpu_camera));

        let device = &self.context.device;
        let queue = &self.context.queue;
        backend::clear_targets(
            device,
            queue,
            &self.targets.color_view,
            &self.targets.depth_view,
            options.background,
        );
        if let Some(wboit) = self.targets.wboit.as_ref() {
            backend::clear_wboit_targets(device, queue, &wboit.accum_view, &wboit.reveal_view);
        }

        let (depth_min, depth_max) = super::depth_range_bounds(&self.bounds, &camera);
        let viewport = Viewport::new(self.width, self.height, depth_min, depth_max);

        let draw_started = Instant::now();
        let page_cull = self.cull_pages(&camera, options);
        let (visible_quads, drawn_regions) = if self.state_regions.is_some() {
            self.draw_state_regions(&camera, options.texture_filter, page_cull.as_ref())
        } else if self.regions.is_some() {
            self.draw_regions(&camera, options.texture_filter, page_cull.as_ref())
        } else {
            for batch in &self.batches {
                backend::draw_instances(
                    device,
                    queue,
                    &self.targets.color_view,
                    &self.targets.depth_view,
                    &self.context.instance_pipeline,
                    self.atlas.bind_group(options.texture_filter),
                    &self.camera_bind_group,
                    &batch.buffer,
                    batch.count as usize,
                );
            }
            (self.resident_quads, self.batches.len() as u64)
        };
        let draw_us = elapsed_us(draw_started);
        if let Some(message) = backend::take_error(&self.context.errors) {
            atlas::clear_cache();
            return Err(GpuFailure::Failed(RenderError::gpu(format!(
                "GPU resident draw failed: {message}"
            ))));
        }

        let mut statistics = self.base_statistics.clone();
        let region_count = self
            .state_regions
            .as_ref()
            .map_or_else(|| self.regions.as_ref().map_or(0, Vec::len), Vec::len);
        if region_count > 0 {
            statistics.visible_quads = visible_quads;
            statistics.drawn_regions = drawn_regions;
            statistics.total_regions = region_count as u64;
        }
        if let Some(cull) = &page_cull {
            statistics.pages_total = cull.total;
            statistics.pages_frustum = cull.frustum.len() as u64;
            statistics.pages_drawn = cull.visible.len() as u64;
            statistics.pages_occluded = statistics
                .pages_frustum
                .saturating_sub(statistics.pages_drawn);
        }
        let project_started = Instant::now();
        let project_us;
        let translucent_us;
        // Bracket the translucent work with timestamp markers so the
        // frame span covers both passes. The markers are no-ops offline.
        if let Some(timer) = &self.timer {
            backend::write_timestamp_marker(
                &self.context.device,
                &self.context.queue,
                &self.targets.color_view,
                timer,
                backend::TIMESTAMP_TRANSLUCENT_BEGIN,
            );
        }
        if let Some(gpu) = &self.gpu_translucent {
            project_us = elapsed_us(project_started);
            let translucent_started = Instant::now();
            let Some(wboit) = self.targets.wboit.as_ref() else {
                return Err(GpuFailure::Failed(RenderError::gpu(
                    "instanced WBOIT is unavailable for this adapter",
                )));
            };
            let (Some(pipelines), Some(fallback_pipeline), Some(face_shade_bind_group)) = (
                self.context.compact_wboit_pipelines.as_ref(),
                self.context.instance_wboit_pipeline.as_ref(),
                self.face_shade_bind_group.as_ref(),
            ) else {
                return Err(GpuFailure::Failed(RenderError::gpu(
                    "compact WBOIT pipelines are unavailable",
                )));
            };
            let forward = camera.forward();
            let mut draws: Vec<(usize, Vec<backend::CompactRange>)> = Vec::new();
            let mut visible_translucent = 0u64;
            for (index, region) in gpu.regions.iter().enumerate() {
                if !region_visible(&region.bounds, &camera, self.width, self.height) {
                    continue;
                }
                let mut ranges = Vec::with_capacity(compact::COMPACT_FACE_GROUPS);
                for (group, &(first, count)) in region.ranges.iter().enumerate() {
                    if count == 0 || !instance::face_visible(group, forward) {
                        continue;
                    }
                    ranges.push(backend::CompactRange {
                        first,
                        count,
                        group,
                    });
                    visible_translucent = visible_translucent.saturating_add(u64::from(count));
                }
                if ranges.is_empty() {
                    continue;
                }
                draws.push((index, ranges));
            }
            let fallback_visible = gpu.fallback.as_ref().map_or(0u64, |fallback| {
                fallback
                    .ranges
                    .iter()
                    .enumerate()
                    .filter(|(group, (_, count))| {
                        *count != 0 && instance::face_visible(*group, forward)
                    })
                    .map(|(_, (_, count))| u64::from(*count))
                    .sum()
            });
            visible_translucent = visible_translucent.saturating_add(fallback_visible);
            // Translucent regions are counted alongside the opaque ones in
            // `visible_quads` and `drawn_regions` so the culling statistics
            // describe the whole frame, as the sorted path's do.
            statistics.visible_quads = statistics.visible_quads.saturating_add(visible_translucent);
            statistics.drawn_regions = statistics.drawn_regions.saturating_add(draws.len() as u64);
            statistics.total_regions = statistics
                .total_regions
                .saturating_add(gpu.regions.len() as u64);
            backend::draw_compact_regions_wboit(
                device,
                queue,
                &wboit.accum_view,
                &wboit.reveal_view,
                &self.targets.depth_view,
                self.atlas.bind_group(options.texture_filter),
                &self.camera_bind_group,
                &gpu.region_uniforms,
                face_shade_bind_group,
                &gpu.regions,
                &draws,
                pipelines,
                fallback_pipeline,
                gpu.fallback.as_ref(),
                forward,
            );
            backend::composite_wboit(
                device,
                queue,
                &self.targets.color_view,
                &self.context.wboit_composite_pipeline,
                &wboit.bind_group,
            );
            statistics.translucent_triangles = statistics
                .translucent_triangles
                .saturating_add(visible_translucent.saturating_mul(2));
            statistics.triangles = statistics
                .triangles
                .saturating_add(visible_translucent.saturating_mul(2));
            translucent_us = elapsed_us(translucent_started);
        } else if let Some(translucent) = &self.translucent {
            let mut triangles = Vec::new();
            translucent.project(&camera, &mut statistics, &mut triangles);
            let mut store = TranslucentStore::new(depth_min, depth_max);
            if let Err(error) = store.push_many(triangles) {
                return Err(draw::temp_storage_failure(error));
            }
            let parts = match store.finish() {
                Ok(parts) => parts,
                Err(error) => return Err(draw::temp_storage_failure(error)),
            };
            project_us = elapsed_us(project_started);

            let translucent_started = Instant::now();
            draw::draw_parts(
                &self.context,
                &self.atlas,
                &self.targets.color_view,
                &self.targets.depth_view,
                self.targets.wboit.as_ref(),
                &viewport,
                options.texture_filter,
                parts,
            )?;
            if let Some(wboit) = self.targets.wboit.as_ref() {
                backend::composite_wboit(
                    device,
                    queue,
                    &self.targets.color_view,
                    &self.context.wboit_composite_pipeline,
                    &wboit.bind_group,
                );
            }
            translucent_us = elapsed_us(translucent_started);
        } else {
            project_us = 0;
            translucent_us = 0;
        }
        if let Some(timer) = &self.timer {
            backend::write_timestamp_marker(
                device,
                queue,
                &self.targets.color_view,
                timer,
                backend::TIMESTAMP_TRANSLUCENT_END,
            );
            backend::resolve_timestamps(device, queue, timer);
        }
        if let Some(message) = backend::take_error(&self.context.errors) {
            atlas::clear_cache();
            return Err(GpuFailure::Failed(RenderError::gpu(format!(
                "GPU translucent draw failed: {message}"
            ))));
        }

        let mut timings = if self.frames_rendered == 0 {
            self.setup_timings.clone()
        } else {
            GpuStageTimings {
                wboit_used: self.setup_timings.wboit_used,
                ..Default::default()
            }
        };
        timings.project_us = project_us;
        timings.draw_us = draw_us;
        timings.translucent_us = translucent_us;
        timings.total_us = elapsed_us(frame_started);
        // GPU time comes from the previous frame's resolve, which was read at
        // the start of this frame. The first frame has no measurement yet.
        if let Some(timer) = &self.timer {
            timings.gpu_time_source = "timestamp".to_string();
            timings.gpu_opaque_us = timer.elapsed_us(
                backend::TIMESTAMP_OPAQUE_BEGIN,
                backend::TIMESTAMP_OPAQUE_END,
            );
            timings.gpu_translucent_us = timer.elapsed_us(
                backend::TIMESTAMP_TRANSLUCENT_BEGIN,
                backend::TIMESTAMP_TRANSLUCENT_END,
            );
            timings.gpu_frame_us = timer.elapsed_us(
                backend::TIMESTAMP_OPAQUE_BEGIN,
                backend::TIMESTAMP_TRANSLUCENT_END,
            );
        }
        self.frames_rendered += 1;
        statistics.gpu = timings;
        Ok(statistics)
    }

    /// Page culling for one frame over the pages the mesh drew geometry for.
    /// `None` without a page graph.
    ///
    /// The frustum test is the same projected-box test regions use, applied
    /// to each 16^3 page, so it is an intersects-viewport test as the search
    /// requires. A camera with neither target nor zoom frames the whole
    /// scene and skips occlusion: every frustum page is drawn.
    fn cull_pages(&self, camera: &Camera, options: &RenderOptions) -> Option<cull::PageCull> {
        let graph = self.page_graph.as_ref()?;
        let frustum = |page: [i32; 3]| {
            region_visible(&cull::page_bounds(page), camera, self.width, self.height)
        };
        let frustum_pages: BTreeSet<[i32; 3]> = self
            .mesh_pages
            .iter()
            .copied()
            .filter(|page| frustum(*page))
            .collect();
        let auto_fit = options.camera_target.is_none() && options.camera_zoom.is_none();
        if auto_fit {
            return Some(cull::PageCull {
                visible: frustum_pages.clone(),
                frustum: frustum_pages,
                total: self.mesh_pages.len() as u64,
            });
        }
        // A parallel ray enters through the region faces the camera looks
        // into. The camera's own page is added as a conservative root for
        // cameras inside a build: the orthographic image never shows the
        // far side of a closed enclosure, but costing one page costs less
        // than relying on that everywhere.
        let forward = camera.forward();
        let mut roots = graph.entry_pages(forward, &frustum);
        let target = options.camera_target.unwrap_or_else(|| {
            std::array::from_fn(|axis| {
                (self.bounds.min[axis] as f64 + self.bounds.max_exclusive[axis] as f64) * 0.5
            })
        });
        let distance = self.depth_span(camera).mul_add(0.5, f64::from(cull::PAGE));
        let camera_page = cull::camera_page(target, forward, distance);
        if graph.is_occupied(camera_page) && frustum(camera_page) {
            roots.push(camera_page);
        }
        let reachable = graph.visible_pages(&roots, &frustum);
        // Pages the graph does not know are never culled.
        let visible = frustum_pages
            .iter()
            .copied()
            .filter(|page| !graph.is_occupied(*page) || reachable.contains(page))
            .collect();
        Some(cull::PageCull {
            frustum: frustum_pages,
            visible,
            total: self.mesh_pages.len() as u64,
        })
    }

    /// Depth extent of the scene along the camera's view axis.
    fn depth_span(&self, camera: &Camera) -> f64 {
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for x in [
            self.bounds.min[0] as f64,
            self.bounds.max_exclusive[0] as f64,
        ] {
            for y in [
                self.bounds.min[1] as f64,
                self.bounds.max_exclusive[1] as f64,
            ] {
                for z in [
                    self.bounds.min[2] as f64,
                    self.bounds.max_exclusive[2] as f64,
                ] {
                    let depth = camera.project([x, y, z])[2];
                    min = min.min(depth);
                    max = max.max(depth);
                }
            }
        }
        max - min
    }

    /// Whether every page of resident region `index` is occluded. A region
    /// with no known pages, or any page the graph does not know, is drawn.
    fn region_occluded(&self, index: usize, cull: Option<&cull::PageCull>) -> bool {
        let Some(cull) = cull else {
            return false;
        };
        let Some(pages) = self.region_pages.get(index) else {
            return false;
        };
        !pages.is_empty() && pages.iter().all(|page| cull.is_occluded(*page))
    }

    /// Draw only regions inside the orthographic viewport, only face groups
    /// that can be front-facing, and skip regions whose every page the
    /// occlusion search rejected. Compact regions use one vertex buffer and
    /// one dynamic uniform offset per region, then one draw per visible face
    /// group. The fallback buffer is drawn once after the regions with the
    /// full-record pipeline. Returns `(visible_quads, drawn_regions)`.
    fn draw_regions(
        &self,
        camera: &Camera,
        texture_filter: blockscope_material::TextureFilter,
        cull: Option<&cull::PageCull>,
    ) -> (u64, u64) {
        let Some(regions) = &self.regions else {
            return (0, 0);
        };
        let Some(region_uniforms) = &self.region_uniforms else {
            return (0, 0);
        };
        let Some(face_shade_bind_group) = &self.face_shade_bind_group else {
            return (0, 0);
        };
        let forward = camera.forward();
        let mut visible_quads = 0u64;
        let mut drawn_regions = 0u64;

        // Collect visible ranges first so the pass records every draw into
        // one encoder. Each range carries its face group so the loop can
        // select the matching compact pipeline.
        type RegionDraw = (usize, Vec<backend::CompactRange>);
        let mut draws: Vec<RegionDraw> = Vec::new();
        for (index, region) in regions.iter().enumerate() {
            if !region_visible(&region.bounds, camera, self.width, self.height) {
                continue;
            }
            if self.region_occluded(index, cull) {
                continue;
            }
            let mut ranges = Vec::with_capacity(compact::COMPACT_FACE_GROUPS);
            for (group, &(first, count)) in region.compact_ranges.iter().enumerate() {
                if count == 0 || !instance::face_visible(group, forward) {
                    continue;
                }
                ranges.push(backend::CompactRange {
                    first,
                    count,
                    group,
                });
                visible_quads = visible_quads.saturating_add(u64::from(count));
            }
            if ranges.is_empty() {
                continue;
            }
            draws.push((index, ranges));
            drawn_regions += 1;
        }

        let fallback_visible = self.fallback.as_ref().map_or(0u64, |fallback| {
            fallback
                .ranges
                .iter()
                .enumerate()
                .filter(|(group, (_, count))| {
                    *count != 0 && instance::face_visible(*group, forward)
                })
                .map(|(_, (_, count))| u64::from(*count))
                .sum()
        });
        visible_quads = visible_quads.saturating_add(fallback_visible);
        if draws.is_empty() && fallback_visible == 0 {
            return (visible_quads, drawn_regions);
        }

        backend::draw_compact_regions(
            &self.context.device,
            &self.context.queue,
            &self.targets.color_view,
            &self.targets.depth_view,
            self.atlas.bind_group(texture_filter),
            &self.camera_bind_group,
            region_uniforms,
            face_shade_bind_group,
            regions,
            &draws,
            self.context.compact_pipelines.as_ref(),
            &self.context.instance_pipeline,
            self.fallback.as_ref(),
            forward,
            self.timer.as_ref(),
        );
        (visible_quads, drawn_regions)
    }

    /// Draw the block-state layout: frustum-visible regions only, skipping
    /// regions whose every page the occlusion search rejected; one draw per
    /// (region, state run, face group), then the fallback arena. Returns
    /// `(visible_quads, drawn_regions)` where visible quads counts every
    /// quad the runs could emit before the shader's per-quad rejection.
    fn draw_state_regions(
        &self,
        camera: &Camera,
        texture_filter: blockscope_material::TextureFilter,
        cull: Option<&cull::PageCull>,
    ) -> (u64, u64) {
        let Some(regions) = &self.state_regions else {
            return (0, 0);
        };
        let (Some(region_uniforms), Some(face_shade_bind_group), Some(state_buffers)) = (
            &self.region_uniforms,
            &self.face_shade_bind_group,
            &self.state_buffers,
        ) else {
            return (0, 0);
        };
        let forward = camera.forward();
        let mut visible_quads = 0u64;
        let mut drawn_regions = 0u64;
        let mut draws: Vec<(usize, Vec<backend::StateRun>)> = Vec::new();
        for (index, region) in regions.iter().enumerate() {
            if !region_visible(&region.bounds, camera, self.width, self.height) {
                continue;
            }
            if self.region_occluded(index, cull) {
                continue;
            }
            // Every run contributes all its quads; the shader rejects the
            // ones outside the pipeline's face group.
            for run in &region.runs {
                visible_quads = visible_quads.saturating_add(u64::from(run.count * run.quads));
            }
            draws.push((index, region.runs.clone()));
            drawn_regions += 1;
        }
        let fallback_visible = self.fallback.as_ref().map_or(0u64, |fallback| {
            fallback
                .ranges
                .iter()
                .enumerate()
                .filter(|(group, (_, count))| {
                    *count != 0 && instance::face_visible(*group, forward)
                })
                .map(|(_, (_, count))| u64::from(*count))
                .sum()
        });
        visible_quads = visible_quads.saturating_add(fallback_visible);
        if draws.is_empty() && fallback_visible == 0 {
            return (visible_quads, drawn_regions);
        }

        backend::draw_instanced_regions(
            &self.context.device,
            &self.context.queue,
            &self.targets.color_view,
            &self.targets.depth_view,
            self.atlas.bind_group(texture_filter),
            &self.camera_bind_group,
            &region_uniforms.bind_group,
            region_uniforms.stride,
            face_shade_bind_group,
            &state_buffers.bind_group,
            regions,
            &draws,
            self.context.instanced_pipelines.as_ref(),
            &self.context.instance_pipeline,
            self.fallback.as_ref(),
            forward,
            self.timer.as_ref(),
        );
        (visible_quads, drawn_regions)
    }

    fn readback_inner(&self, options: &RenderOptions) -> Result<(Vec<u8>, u64, u64), GpuFailure> {
        let device = &self.context.device;
        let queue = &self.context.queue;
        let readback_started = Instant::now();
        let mut resolve_us = 0;
        let rgba = backend::read_back(
            device,
            queue,
            &self.targets.color,
            &self.readback_buffer,
            self.width,
            self.height,
            self.row_stride,
            |readback| {
                let resolve_started = Instant::now();
                let rgba = resolve::resolve(
                    readback,
                    self.row_stride as usize,
                    self.width,
                    options.width,
                    options.height,
                    options.supersample,
                    worker_count(options.threads, options.height as usize),
                );
                resolve_us = elapsed_us(resolve_started);
                rgba
            },
        )?;
        let readback_us = elapsed_us(readback_started).saturating_sub(resolve_us);
        Ok((rgba, readback_us, resolve_us))
    }

    /// Render a sequence of cameras in order. This is the frame loop the video
    /// encoder consumes; each frame reuses the resident opaque/cutout buffers.
    pub fn render_frames<F>(
        &mut self,
        frames: &[RenderOptions],
        mut sink: F,
    ) -> Result<(), RenderError>
    where
        F: FnMut(usize, RenderOutput) -> Result<(), RenderError>,
    {
        for (index, frame) in frames.iter().enumerate() {
            let output = self.render_frame(frame)?;
            sink(index, output)?;
        }
        Ok(())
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

/// Encode the mesh into compact region arenas and one fallback arena.
///
/// Pages are grouped by region key. Within a region every qualifying quad is
/// encoded as a 32-byte `CompactQuad` laid out as six contiguous face-group
/// ranges; non-qualifying quads go to the fallback arena as full `GpuQuad`
/// Region key for a page origin. Pages are 16^3 blocks and regions are
/// `REGION_BLOCKS`, so the key is the page origin in region units.
fn region_key(page_origin: [i32; 3]) -> [i32; 3] {
    [
        page_origin[0].div_euclid(REGION_BLOCKS[0]),
        page_origin[1].div_euclid(REGION_BLOCKS[1]),
        page_origin[2].div_euclid(REGION_BLOCKS[2]),
    ]
}

/// Block origin of a region.
fn region_origin(key: [i32; 3]) -> [i32; 3] {
    [
        key[0] * REGION_BLOCKS[0],
        key[1] * REGION_BLOCKS[1],
        key[2] * REGION_BLOCKS[2],
    ]
}

/// Encode the mesh into compact region arenas and one fallback arena.
///
/// Pages are grouped by region key. Within a region every qualifying quad is
/// encoded as a 32-byte `CompactQuad` laid out as six contiguous face-group
/// ranges; non-qualifying quads go to the fallback arena as full `GpuQuad`
/// records.
fn encode_arena(mesh: &Mesh, options: &RenderOptions, frame_origin: [i32; 3]) -> EncodedArena {
    let mut pages_by_region: BTreeMap<[i32; 3], Vec<&blockscope_mesh::MeshPage>> = BTreeMap::new();
    for page in &mesh.pages {
        pages_by_region
            .entry(region_key(page.origin))
            .or_default()
            .push(page);
    }

    let mut regions = Vec::with_capacity(pages_by_region.len());
    let mut totals = RegionTotals::default();
    let mut fallback_groups: [Vec<instance::GpuQuad>; instance::FACE_GROUP_COUNT] =
        std::array::from_fn(|_| Vec::new());

    for (key, pages) in pages_by_region {
        let region_origin = region_origin(key);
        let mut groups: [Vec<compact::CompactQuad>; compact::COMPACT_FACE_GROUPS] =
            std::array::from_fn(|_| Vec::new());
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];

        for page in pages {
            for quad in &page.quads {
                if quad.layer == RenderLayer::Translucent {
                    continue;
                }
                match quad.layer {
                    RenderLayer::Opaque => totals.opaque += 1,
                    RenderLayer::Cutout => totals.cutout += 1,
                    RenderLayer::Translucent => {}
                }
                if quad.texture != NO_TEXTURE {
                    totals.textured += 1;
                }
                totals.quads += 1;
                for position in page.quad_positions(quad) {
                    for axis in 0..3 {
                        let world = f64::from(page.origin[axis]) + f64::from(position[axis]);
                        min[axis] = min[axis].min(world);
                        max[axis] = max[axis].max(world);
                    }
                }
                match compact::qualify(page, quad, region_origin, options) {
                    Some(record) => {
                        groups[compact::face_group(record)].push(record);
                        totals.compact += 1;
                    }
                    None => {
                        let normal = page.quad_normal(quad);
                        fallback_groups[instance::face_group_from_normal(normal)].push(
                            instance::encode_quad(
                                quad,
                                page,
                                normal,
                                instance::page_offset(page.origin, frame_origin),
                                options,
                            ),
                        );
                        totals.fallback += 1;
                    }
                }
            }
        }

        let total: usize = groups.iter().map(Vec::len).sum();
        if total == 0 {
            continue;
        }

        let min_i = std::array::from_fn(|axis| min[axis].floor() as i64);
        let mut max_i = std::array::from_fn(|axis| max[axis].ceil() as i64);
        for axis in 0..3 {
            max_i[axis] = max_i[axis].max(min_i[axis].saturating_add(1));
        }

        let mut records = Vec::with_capacity(total);
        let mut compact_ranges = [(0u32, 0u32); compact::COMPACT_FACE_GROUPS];
        for (group, mut group_records) in groups.into_iter().enumerate() {
            let start = records.len() as u32;
            records.append(&mut group_records);
            compact_ranges[group] = (start, records.len() as u32 - start);
        }
        regions.push(EncodedRegion {
            origin: region_origin,
            bounds: Bounds {
                min: min_i,
                max_exclusive: max_i,
            },
            records,
            compact_ranges,
        });
    }

    totals.compact_bytes = regions
        .iter()
        .map(|region| region.records.len() * std::mem::size_of::<compact::CompactQuad>())
        .sum::<usize>() as u64;

    let mut fallback = Vec::new();
    let mut fallback_ranges = [(0u32, 0u32); instance::FACE_GROUP_COUNT];
    for (group, mut group_records) in fallback_groups.into_iter().enumerate() {
        let start = fallback.len() as u32;
        fallback.append(&mut group_records);
        fallback_ranges[group] = (start, fallback.len() as u32 - start);
    }
    totals.fallback_bytes = (fallback.len() * std::mem::size_of::<instance::GpuQuad>()) as u64;

    EncodedArena {
        regions,
        fallback,
        fallback_ranges,
        totals,
    }
}

/// Upload the encoded arenas. Region origins go into one uniform buffer so
/// the draw loop can address them with dynamic offsets. Each slot is padded
/// to the device's `min_uniform_buffer_offset_alignment`, which is 64 on
/// D3D12 and 256 on Vulkan; a 16-byte stride fails validation on the second
/// region.
fn upload_arena(
    device: &wgpu::Device,
    context: &backend::GpuContext,
    arena: EncodedArena,
    frame_origin: [i32; 3],
) -> (Vec<ResidentRegion>, Option<FallbackBatch>, RegionUniforms) {
    let region_count = arena.regions.len();
    let mut origins: Vec<[f32; 4]> = Vec::with_capacity(region_count.max(1));
    let regions = arena
        .regions
        .into_iter()
        .map(|encoded| {
            origins.push([
                (encoded.origin[0] - frame_origin[0]) as f32,
                (encoded.origin[1] - frame_origin[1]) as f32,
                (encoded.origin[2] - frame_origin[2]) as f32,
                0.0,
            ]);
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("blockscope gpu region compact instances"),
                contents: bytemuck::cast_slice(&encoded.records),
                usage: wgpu::BufferUsages::VERTEX,
            });
            ResidentRegion {
                bounds: encoded.bounds,
                compact: buffer,
                compact_ranges: encoded.compact_ranges,
            }
        })
        .collect();

    let fallback = (!arena.fallback.is_empty()).then(|| {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope gpu fallback instances"),
            contents: bytemuck::cast_slice(&arena.fallback),
            usage: wgpu::BufferUsages::VERTEX,
        });
        FallbackBatch {
            buffer,
            ranges: arena.fallback_ranges,
        }
    });

    // Bind at least one slot even when no region qualified, so the bind
    let region_uniforms =
        build_region_uniforms(device, context, &origins, "blockscope gpu region origins");
    (regions, fallback, region_uniforms)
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
    let origin_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: &bytes,
        usage: wgpu::BufferUsages::UNIFORM,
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

/// Upload the block-state layout: one instance buffer per region with its
/// state runs, the shared state table, region origin uniforms, and the
/// fallback arena for quads no instance claimed.
fn upload_state(
    device: &wgpu::Device,
    context: &backend::GpuContext,
    table: &state_table::StateTable,
    mut instances: Vec<state_table::EncodedInstances>,
    mesh: &Mesh,
    options: &RenderOptions,
    frame_origin: [i32; 3],
) -> Result<
    (
        Vec<StateRegion>,
        Option<FallbackBatch>,
        RegionUniforms,
        state_table::StateTableBuffers,
    ),
    GpuFailure,
> {
    // Region keys in the same order encode_instances grouped them: sorted
    // by key, as a BTreeMap would iterate.
    let mut keys: BTreeMap<[i32; 3], Vec<&blockscope_mesh::MeshPage>> = BTreeMap::new();
    for page in &mesh.pages {
        keys.entry(region_key(page.origin)).or_default().push(page);
    }
    if keys.len() != instances.len() {
        return Err(GpuFailure::Failed(RenderError::gpu(format!(
            "state layout: {} regions but {} instance groups",
            keys.len(),
            instances.len()
        ))));
    }

    let mut regions = Vec::with_capacity(instances.len());
    let mut origins: Vec<[f32; 4]> = Vec::with_capacity(instances.len().max(1));
    let mut fallback_records: Vec<instance::GpuQuad> = Vec::new();
    let mut fallback_ranges = [(0u32, 0u32); instance::FACE_GROUP_COUNT];
    let mut fallback_groups: [Vec<instance::GpuQuad>; instance::FACE_GROUP_COUNT] =
        std::array::from_fn(|_| Vec::new());

    for ((key, pages), encoded) in keys.into_iter().zip(instances.iter_mut()) {
        let origin = region_origin(key);
        origins.push([
            (origin[0] - frame_origin[0]) as f32,
            (origin[1] - frame_origin[1]) as f32,
            (origin[2] - frame_origin[2]) as f32,
            0.0,
        ]);
        // Bounds from the instance positions: every instance is a unit cube
        // at its block position, possibly with model quads extending past
        // the cell, so pad by one block on each side.
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for page in &pages {
            for instance in &page.instances {
                for axis in 0..3 {
                    let block = f64::from(page.origin[axis] + instance.position[axis]);
                    min[axis] = min[axis].min(block - 1.0);
                    max[axis] = max[axis].max(block + 2.0);
                }
            }
        }
        let min_i = std::array::from_fn(|axis| min[axis].floor() as i64);
        let max_i = std::array::from_fn(|axis| max[axis].ceil() as i64);

        // Runs of consecutive records with the same state become one draw of
        // `sum(visible quads)` invocations. WebGPU has no per-instance divisor,
        // so the vertex buffer holds one 16-byte record per (block, visible
        // quad) pair, with the visible quad's model index stored in the
        // record's unused `position.w`. Culled faces get no record, which is
        // what keeps a solid cube from paying for its interior faces.
        let mut expanded: Vec<state_table::InstanceRecord> = Vec::new();
        let mut runs: Vec<backend::StateRun> = Vec::new();
        let mut index = 0u32;
        while (index as usize) < encoded.records.len() {
            let state_id = encoded.records[index as usize].state_id;
            let state_count = table
                .range(state_id)
                .map_or(1, |range| u32::from(range.count).max(1));
            let first = expanded.len() as u32;
            while (index as usize) < encoded.records.len()
                && encoded.records[index as usize].state_id == state_id
            {
                let mut record = encoded.records[index as usize];
                for quad in 0..state_count {
                    if !encoded.side.visible(record.side_offset, quad as u8) {
                        continue;
                    }
                    record.position[3] = quad as i16;
                    expanded.push(record);
                }
                index += 1;
            }
            if !expanded[first as usize..].is_empty() {
                runs.push(backend::StateRun {
                    first,
                    count: (expanded.len() as u32) - first,
                    quads: 1,
                });
            }
        }
        encoded.records = expanded;

        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope gpu region instances"),
            contents: bytemuck::cast_slice(&encoded.records),
            usage: wgpu::BufferUsages::VERTEX,
        });
        regions.push(StateRegion {
            bounds: Bounds {
                min: min_i,
                max_exclusive: max_i,
            },
            instances: buffer,
            runs,
        });

        // Quads no instance claimed go to the fallback arena.
        for &(page_index, quad_index) in &encoded.arena_quads {
            let page = &mesh.pages[page_index];
            let Some(quad) = page.quads.get(quad_index as usize) else {
                continue;
            };
            if quad.layer == RenderLayer::Translucent {
                continue;
            }
            let normal = page.quad_normal(quad);
            fallback_groups[instance::face_group_from_normal(normal)].push(instance::encode_quad(
                quad,
                page,
                normal,
                instance::page_offset(page.origin, frame_origin),
                options,
            ));
        }
    }
    for (group, mut records) in fallback_groups.into_iter().enumerate() {
        let start = fallback_records.len() as u32;
        fallback_records.append(&mut records);
        fallback_ranges[group] = (start, fallback_records.len() as u32 - start);
    }
    // A large arena_only population (textured models with float-position
    // quads) can push the fallback past the device's buffer limit. Refuse
    // with a diagnostic instead of panicking inside mapped_at_creation.
    let fallback = if fallback_records.is_empty() {
        None
    } else {
        let bytes: &[u8] = bytemuck::cast_slice(&fallback_records);
        if bytes.len() as u64 > device.limits().max_buffer_size {
            return Err(GpuFailure::Unavailable(RenderError::unavailable(format!(
                "state layout fallback needs {} bytes, GPU buffer limit is {}",
                bytes.len(),
                device.limits().max_buffer_size
            ))));
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope gpu fallback instances"),
            contents: bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        Some(FallbackBatch {
            buffer,
            ranges: fallback_ranges,
        })
    };

    let state_buffers = state_table::upload(device, context, table, &mut instances);
    let region_uniforms =
        build_region_uniforms(device, context, &origins, "blockscope gpu region origins");
    Ok((regions, fallback, region_uniforms, state_buffers))
}

/// Bind the six-entry face shade table for the session's lighting profile.
fn build_face_shade_bind_group(
    device: &wgpu::Device,
    context: &backend::GpuContext,
    lighting: LightingProfile,
) -> wgpu::BindGroup {
    let shades = compact::FaceShades::new(lighting);
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("blockscope gpu face shades"),
        contents: bytemuck::bytes_of(&shades),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("blockscope gpu face shade bind group"),
        layout: &context.face_shade_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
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

/// Encode the translucent layer into compact region arenas and one fallback
/// arena, with the same grouping as [`encode_arena`].
///
/// Region keys and origins are shared with the opaque arena so both passes
/// address the same spatial grouping. Only translucent quads are visited;
/// the region bounds therefore describe the translucent geometry alone.
fn encode_translucent_arena(
    mesh: &Mesh,
    options: &RenderOptions,
    frame_origin: [i32; 3],
) -> EncodedTranslucentArena {
    let mut pages_by_region: BTreeMap<[i32; 3], Vec<&blockscope_mesh::MeshPage>> = BTreeMap::new();
    for page in &mesh.pages {
        pages_by_region
            .entry(region_key(page.origin))
            .or_default()
            .push(page);
    }

    let mut regions = Vec::new();
    let mut quads = 0u64;
    let mut fallback_groups: [Vec<instance::GpuQuad>; instance::FACE_GROUP_COUNT] =
        std::array::from_fn(|_| Vec::new());

    for (key, pages) in pages_by_region {
        let region_origin = region_origin(key);
        let mut groups: [Vec<compact::CompactQuad>; compact::COMPACT_FACE_GROUPS] =
            std::array::from_fn(|_| Vec::new());
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];

        for page in pages {
            for quad in &page.quads {
                if quad.layer != RenderLayer::Translucent {
                    continue;
                }
                for position in page.quad_positions(quad) {
                    for axis in 0..3 {
                        let world = f64::from(page.origin[axis]) + f64::from(position[axis]);
                        min[axis] = min[axis].min(world);
                        max[axis] = max[axis].max(world);
                    }
                }
                match compact::qualify(page, quad, region_origin, options) {
                    Some(record) => {
                        groups[compact::face_group(record)].push(record);
                    }
                    None => {
                        let normal = page.quad_normal(quad);
                        fallback_groups[instance::face_group_from_normal(normal)].push(
                            instance::encode_quad(
                                quad,
                                page,
                                normal,
                                instance::page_offset(page.origin, frame_origin),
                                options,
                            ),
                        );
                    }
                }
            }
        }

        let total: usize = groups.iter().map(Vec::len).sum();
        if total == 0 {
            continue;
        }

        let min_i = std::array::from_fn(|axis| min[axis].floor() as i64);
        let mut max_i = std::array::from_fn(|axis| max[axis].ceil() as i64);
        for axis in 0..3 {
            max_i[axis] = max_i[axis].max(min_i[axis].saturating_add(1));
        }

        let mut records = Vec::with_capacity(total);
        let mut compact_ranges = [(0u32, 0u32); compact::COMPACT_FACE_GROUPS];
        for (group, mut group_records) in groups.into_iter().enumerate() {
            let start = records.len() as u32;
            records.append(&mut group_records);
            compact_ranges[group] = (start, records.len() as u32 - start);
        }
        quads += total as u64;
        regions.push(EncodedRegion {
            origin: region_origin,
            bounds: Bounds {
                min: min_i,
                max_exclusive: max_i,
            },
            records,
            compact_ranges,
        });
    }

    let mut fallback = Vec::new();
    let mut fallback_ranges = [(0u32, 0u32); instance::FACE_GROUP_COUNT];
    for (group, mut group_records) in fallback_groups.into_iter().enumerate() {
        let start = fallback.len() as u32;
        fallback.append(&mut group_records);
        fallback_ranges[group] = (start, fallback.len() as u32 - start);
    }

    EncodedTranslucentArena {
        regions,
        fallback_quads: fallback.len() as u64,
        fallback,
        fallback_ranges,
        quads,
    }
}

/// Upload the encoded translucent arenas. The region origins get their own
/// uniform buffer because the dynamic offset is indexed by translucent
/// region, not by opaque region.
fn upload_translucent_arena(
    device: &wgpu::Device,
    context: &backend::GpuContext,
    arena: EncodedTranslucentArena,
    frame_origin: [i32; 3],
) -> GpuTranslucentResident {
    // Read the totals before the regions are moved into buffers.
    let bytes = arena.bytes();
    let mut origins: Vec<[f32; 4]> = Vec::with_capacity(arena.regions.len().max(1));
    let regions = arena
        .regions
        .into_iter()
        .map(|encoded| {
            origins.push([
                (encoded.origin[0] - frame_origin[0]) as f32,
                (encoded.origin[1] - frame_origin[1]) as f32,
                (encoded.origin[2] - frame_origin[2]) as f32,
                0.0,
            ]);
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("blockscope gpu translucent compact instances"),
                contents: bytemuck::cast_slice(&encoded.records),
                usage: wgpu::BufferUsages::VERTEX,
            });
            TranslucentRegion {
                bounds: encoded.bounds,
                buffer,
                ranges: encoded.compact_ranges,
            }
        })
        .collect();

    let fallback = (!arena.fallback.is_empty()).then(|| {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope gpu translucent fallback instances"),
            contents: bytemuck::cast_slice(&arena.fallback),
            usage: wgpu::BufferUsages::VERTEX,
        });
        FallbackBatch {
            buffer,
            ranges: arena.fallback_ranges,
        }
    });

    let region_uniforms = build_region_uniforms(
        device,
        context,
        &origins,
        "blockscope gpu translucent region origins",
    );
    GpuTranslucentResident {
        region_uniforms,
        regions,
        fallback,
        quads: arena.quads,
        fallback_quads: arena.fallback_quads,
        bytes,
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
