use crate::{RenderError, RenderOptions, RenderOutput};
use blockscope_material::TextureSet;
use blockscope_mesh::Mesh;
use blockscope_scene::Scene;

#[cfg(feature = "gpu")]
mod atlas;
#[cfg(feature = "gpu")]
mod backend;
#[cfg(feature = "gpu")]
mod block_visibility;
#[cfg(feature = "gpu")]
mod budget;
#[cfg(feature = "gpu")]
mod compact;
#[cfg(all(feature = "gpu", test))]
#[path = "probes/compute_probe.rs"]
mod compute_probe;
#[cfg(feature = "gpu")]
mod cull;
#[cfg(all(feature = "gpu", test))]
#[path = "probes/cull_probe.rs"]
mod cull_probe;
#[cfg(feature = "gpu")]
mod draw;
#[cfg(all(feature = "gpu", test))]
#[path = "probes/draw_call_probe.rs"]
mod draw_call_probe;
#[cfg(feature = "gpu")]
mod frame;
#[cfg(feature = "gpu")]
mod indexed;
#[cfg(feature = "gpu")]
mod instance;
#[cfg(all(feature = "gpu", test))]
#[path = "probes/occlusion_probe.rs"]
mod occlusion_probe;
#[cfg(all(feature = "gpu", test))]
#[path = "probes/overlap_probe.rs"]
mod overlap_probe;
#[cfg(feature = "gpu")]
mod present;
#[cfg(all(feature = "gpu", test))]
#[path = "probes/record_compress_probe.rs"]
mod record_compress_probe;
#[cfg(feature = "gpu")]
mod residency;
#[cfg(feature = "gpu")]
pub use residency::{ResidencyLayerUpload, ResidencyUploadDiagnostics};
#[cfg(feature = "gpu")]
#[path = "residency/alloc.rs"]
mod residency_alloc;
#[cfg(feature = "gpu")]
#[path = "residency/cache.rs"]
mod residency_cache;
#[cfg(feature = "gpu")]
#[path = "residency/encode.rs"]
mod residency_encode;
#[cfg(feature = "gpu")]
#[path = "residency/fallback.rs"]
mod residency_fallback;
#[cfg(feature = "gpu")]
#[path = "residency/segments.rs"]
mod residency_segments;
#[cfg(feature = "gpu")]
#[path = "residency/select.rs"]
mod residency_select;
#[cfg(feature = "gpu")]
#[path = "residency/setup.rs"]
mod residency_setup;
#[cfg(feature = "gpu")]
#[path = "residency/storage.rs"]
mod residency_storage;
#[cfg(feature = "gpu")]
#[path = "residency/wboit.rs"]
mod residency_wboit;
#[cfg(feature = "gpu")]
mod resolve;
#[cfg(feature = "gpu")]
mod session;
// The table is consumed by the instance encoder and draw loop in the next
// slices. Until then only the unit tests construct one.
#[cfg(feature = "gpu")]
#[allow(dead_code)]
mod state_table;
#[cfg(feature = "gpu")]
mod targets;
#[cfg(feature = "gpu")]
mod translucent;
#[cfg(feature = "gpu")]
pub(super) use translucent::ParallelOrder;
#[cfg(all(feature = "gpu", test))]
#[path = "probes/unpack_probe.rs"]
mod unpack_probe;
#[cfg(all(feature = "gpu", test))]
#[path = "probes/upload_probe.rs"]
mod upload_probe;
#[cfg(feature = "gpu")]
mod vertex;

/// The diagnostic's record-class audit reaches production `qualify` through
/// this crate-internal wrapper, so neither `qualify` nor the private
/// `CompactQuad` it returns has to widen.
#[cfg(all(feature = "gpu", feature = "diagnostics"))]
pub(crate) use cull::production_wall_summary;

#[cfg(all(feature = "gpu", feature = "diagnostics"))]
pub(crate) fn compact_qualifies(
    page: &blockscope_mesh::MeshPage,
    quad: &blockscope_mesh::Quad,
    region_origin: [i32; 3],
    options: &RenderOptions,
) -> bool {
    compact::qualify(page, quad, region_origin, options).is_some()
}

/// Whether a face group can contain a front-facing quad, from production's own
/// rule, so the diagnostic's mirror can be compared against it.
#[cfg(all(feature = "gpu", feature = "diagnostics"))]
pub(crate) fn production_face_visible(group: usize, forward: [f64; 3]) -> bool {
    instance::face_visible(group, forward)
}

/// The pages production's page graph would cull for `camera`, over the pages
/// `drawable` names. Returns `(visible, occluded)` page sets.
///
/// `auto_fit` is false here on purpose: an auto-fit camera makes production keep
/// every frustum page, which would make the comparison vacuous.
#[cfg(all(feature = "gpu", feature = "diagnostics"))]
pub(crate) fn production_page_cull(
    scene: &Scene,
    camera: &crate::Camera,
    bounds: &blockscope_scene::Bounds,
    drawable: &std::collections::BTreeSet<[i32; 3]>,
    width: u32,
    height: u32,
) -> (Vec<[i32; 3]>, Vec<[i32; 3]>) {
    let graph = cull::PageGraph::new(scene, cull::opaque_full_cube_predicate());
    let target = camera.center();
    let intersects = |page: [i32; 3]| {
        residency_encode::page_visible(cull::page_origin(page), camera, width, height)
    };
    let result = cull::page_cull(&graph, camera, target, bounds, false, drawable, &intersects);
    let vis = result.visible.iter().copied().collect();
    let occluded = result
        .frustum
        .iter()
        .copied()
        .filter(|page| result.is_occluded(*page))
        .collect();
    (vis, occluded)
}

#[cfg(feature = "gpu")]
pub use frame::{GpuFrameSession, LayoutDecision};
#[cfg(feature = "gpu")]
pub use present::{GpuPresenter, PresentationTimings};
#[cfg(feature = "gpu")]
pub use residency::PageResidencySession;
#[cfg(feature = "gpu")]
mod navigation;
#[cfg(test)]
#[path = "../../../tests/support/mod.rs"]
mod support;
#[cfg(feature = "gpu")]
pub use navigation::{NavigationDetail, NavigationScene, NavigationSession};
#[cfg(feature = "gpu")]
pub use residency_cache::host_cache_budget;
#[cfg(feature = "gpu")]
pub use residency_segments::{StreamSegmentLayer, StreamSegments};
#[cfg(feature = "gpu")]
pub use session::GpuRenderSession;

/// Machine-level GPU facts used by the backend policy before a session exists.
#[cfg(feature = "gpu")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AdapterProfile {
    pub(super) software: bool,
    pub(super) working_set_bytes: u64,
    pub(super) vram_bytes: u64,
    pub(super) vram_source: budget::VramSource,
    pub(super) adapter_name: String,
    pub(super) device_type: wgpu::DeviceType,
    pub(super) wboit_supported: bool,
}

/// Public, serializable-looking diagnostics for the selected adapter.
#[cfg(feature = "gpu")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuAdapterInfo {
    pub name: String,
    pub device_type: String,
    pub vram_bytes: u64,
    pub working_set_bytes: u64,
    pub vram_source: &'static str,
    pub wboit_supported: bool,
    pub software: bool,
}

#[cfg(feature = "gpu")]
pub(super) fn adapter_profile() -> Option<AdapterProfile> {
    backend::adapter_profile()
}

#[cfg(feature = "gpu")]
pub(super) fn adapter_info() -> Option<GpuAdapterInfo> {
    adapter_profile().map(|profile| GpuAdapterInfo {
        name: profile.adapter_name,
        device_type: format!("{:?}", profile.device_type),
        vram_bytes: profile.vram_bytes,
        working_set_bytes: profile.working_set_bytes,
        vram_source: profile.vram_source.as_str(),
        wboit_supported: profile.wboit_supported,
        software: profile.software,
    })
}

#[cfg(feature = "gpu")]
pub(super) fn context_initialized() -> bool {
    backend::context_initialized()
}

#[cfg(feature = "gpu")]
pub(super) fn estimate_session_bytes(
    width: u32,
    height: u32,
    views: usize,
    wboit: bool,
    atlas_bytes: u64,
) -> u64 {
    budget::estimate_session_bytes(
        width,
        height,
        views,
        wboit,
        backend::MAX_INSTANCE_BATCH_BYTES,
        session::STAGING_SLOTS_U64,
        atlas_bytes,
    )
}

/// 60 percent of adapter VRAM when the `gpu` feature is compiled and an
/// adapter exists. Used by the CLI to batch multi-view targets.
#[cfg(feature = "gpu")]
pub fn working_set_bytes() -> Option<u64> {
    adapter_profile().map(|profile| profile.working_set_bytes)
}

/// Distinguishes a capability or initialization failure (Auto may fall back to
/// the CPU) from a failure after rendering started (propagate the error).
#[allow(dead_code)]
pub(super) enum GpuFailure {
    Unavailable(RenderError),
    Failed(RenderError),
}

impl GpuFailure {
    pub(super) fn into_error(self) -> RenderError {
        match self {
            Self::Unavailable(error) | Self::Failed(error) => error,
        }
    }
}

#[cfg(feature = "gpu")]
pub(super) fn depth_range(scene: &Scene, camera: &crate::Camera) -> (f64, f64) {
    depth_range_bounds(&scene.bounds, camera)
}

#[cfg(feature = "gpu")]
pub(super) fn depth_range_bounds(
    bounds: &blockscope_scene::Bounds,
    camera: &crate::Camera,
) -> (f64, f64) {
    let min = bounds.min;
    let max = bounds.max_exclusive;
    let mut near = f64::INFINITY;
    let mut far = f64::NEG_INFINITY;
    for x in [min[0], max[0]] {
        for y in [min[1], max[1]] {
            for z in [min[2], max[2]] {
                let depth = camera.project([x as f64, y as f64, z as f64])[2];
                near = near.min(depth);
                far = far.max(depth);
            }
        }
    }
    (near, far)
}

#[cfg(feature = "gpu")]
pub(super) fn camera_uniform(
    scene: &Scene,
    camera: &crate::Camera,
) -> Result<(crate::camera::GpuCamera, [i32; 3]), RenderError> {
    camera_uniform_for_bounds(&scene.bounds, camera)
}

#[cfg(feature = "gpu")]
pub(super) fn camera_uniform_for_bounds(
    bounds: &blockscope_scene::Bounds,
    camera: &crate::Camera,
) -> Result<(crate::camera::GpuCamera, [i32; 3]), RenderError> {
    let origin = camera.frame_origin().ok_or_else(|| {
        RenderError::unavailable("scene center does not fit the GPU frame origin")
    })?;
    let uniform = camera_uniform_for_bounds_with_origin(bounds, camera, origin)?;
    Ok((uniform, origin))
}

#[cfg(feature = "gpu")]
pub(super) fn camera_uniform_for_bounds_with_origin(
    bounds: &blockscope_scene::Bounds,
    camera: &crate::Camera,
    origin: [i32; 3],
) -> Result<crate::camera::GpuCamera, RenderError> {
    let (near, far) = depth_range_bounds(bounds, camera);
    camera.gpu_camera(origin, near, far).ok_or_else(|| {
        RenderError::unavailable(format!(
            "scene span exceeds the f32-safe GPU limit of {} blocks",
            crate::camera::GPU_SAFE_SPAN
        ))
    })
}

#[cfg(feature = "gpu")]
pub(super) fn try_render(
    scene: &Scene,
    mesh: &Mesh,
    camera: &crate::Camera,
    options: &RenderOptions,
    textures: Option<&TextureSet>,
) -> Result<RenderOutput, GpuFailure> {
    backend::render(scene, mesh, camera, options, textures)
}

#[cfg(not(feature = "gpu"))]
pub(super) fn try_render(
    _scene: &Scene,
    _mesh: &Mesh,
    _camera: &crate::Camera,
    _options: &RenderOptions,
    _textures: Option<&TextureSet>,
) -> Result<RenderOutput, GpuFailure> {
    Err(GpuFailure::Unavailable(RenderError::unavailable(
        "GPU backend is not enabled in this build",
    )))
}
