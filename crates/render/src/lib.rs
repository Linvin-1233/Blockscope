//! Color-block rasterizer and PNG output.

mod backend;
pub mod band;
mod camera;
mod depth;
mod error;
#[cfg(test)]
#[path = "../../litematic/tests/support/mod.rs"]
mod nbt;
#[cfg(any(feature = "gpu", feature = "diagnostics"))]
mod occluder;
mod options;
mod png;
#[cfg(test)]
mod pull_tests;
#[cfg(test)]
mod raster_reference;
mod rasterizer;
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;
pub mod terminal;
#[cfg(feature = "diagnostics")]
mod visibility;

pub use backend::RenderBackend;
pub use blockscope_material::TextureFilter;
pub use camera::Camera;
pub use error::{RenderError, RenderErrorCode};
pub use options::{Background, LightingProfile, RenderOptions, RenderPrecision};
pub use png::write_png;
#[cfg(feature = "gpu")]
pub use rasterizer::GpuAdapterInfo;
#[cfg(feature = "gpu")]
pub use rasterizer::GpuFrameSession;
#[cfg(feature = "gpu")]
pub use rasterizer::GpuPresenter;
#[cfg(feature = "gpu")]
pub use rasterizer::GpuRenderSession;
#[cfg(feature = "gpu")]
pub use rasterizer::LayoutDecision;
#[cfg(feature = "gpu")]
pub use rasterizer::PresentationTimings;
#[cfg(feature = "gpu")]
pub use rasterizer::host_cache_budget;
pub use rasterizer::{
    BackendDecision, BackendPolicyInput, BatchedRenderer, GpuAdapterKind, GpuStageTimings,
    RenderOutput, RenderStatistics, StreamingRenderer, TileProgress, decide_backend, render_mesh,
    render_mesh_with_progress, render_mesh_with_textures, render_mesh_with_textures_and_progress,
    select_backend, uses_entity_texture_passes, uses_portal_effect, will_stream,
};
#[cfg(feature = "gpu")]
pub use rasterizer::{NavigationDetail, NavigationScene, NavigationSession, PageResidencySession};
#[cfg(feature = "gpu")]
pub use rasterizer::{ResidencyLayerUpload, ResidencyUploadDiagnostics};
#[cfg(feature = "gpu")]
pub use rasterizer::{StreamSegmentLayer, StreamSegments};
#[cfg(feature = "gpu")]
pub use rasterizer::{gpu_adapter_info, gpu_working_set_bytes};
pub use terminal::{
    TerminalOptions, TerminalProtocol, cell_footprint, detect_terminal_pixels,
    detect_terminal_protocol, detect_terminal_size, encode_halfblocks, encode_iterm2,
    encode_iterm2_png, encode_kitty, encode_kitty_png, encode_sixel, encode_terminal,
    fit_terminal_cells, render_to_terminal,
};
#[cfg(all(feature = "gpu", feature = "diagnostics"))]
pub use visibility::production_census;
#[cfg(feature = "diagnostics")]
pub use visibility::{
    AreaBuckets, AuditReport, Availability, BranchProbe, CELL_BYTES, COMPACT_BYTES, Cell,
    Checkpoint, Coverage, CoverageOptions, DEFAULT_MAX_CELLS, DepthBin, DepthDistribution,
    DepthPrecision, DiagnosticMemory, FACE_GROUP_COUNT, FALLBACK_BYTES, FLAG_CUTOUT, FLAG_NON_AIR,
    FLAG_OPAQUE, FLAG_TRANSLUCENT, FLAG_UNKNOWN, Granularity, Grid, LadderRow, MaterialClass,
    MemoryReport, OPAQUE_PLACEHOLDER, OccluderSet, PAGE, PageWaste, ProcessMemory, Pyramid,
    PyramidLevel, QuadSlot, RecordClasses, RecordReport, Spread, Visibility, VisualRule,
    WallCensus, Waterfall, WaterfallStage, attribute, attribute_areas, attribute_with_classes,
    audit, branch_probes, coverage_gap, depth_distribution, face_group, face_visible,
    is_compact_eligible, ladder, logical_bits_bytes, logical_bytes_of, page_waste,
    probe_process_memory, pyramid, ray_box_interval, record_report, require_a_meshed_scene,
    visibility, wall_census, waterfall, waterfall_submitted, waterfall_total,
    world_axis_distribution,
};
#[cfg(all(feature = "gpu", feature = "diagnostics"))]
pub use visibility::{
    ClassifierParity, ParityStatus, face_group_parity, record_class_parity, visibility_parity,
};

pub const CRATE_NAME: &str = "blockscope-render";
