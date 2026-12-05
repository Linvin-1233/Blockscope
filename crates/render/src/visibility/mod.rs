//! Cost-attribution diagnostics: where a scene's interactive cost lives.
//!
//! This module is compiled only with the `diagnostics` cargo feature, so a
//! normal build of `blockscope-render` exposes the same public API it always
//! has. It reads production internals through `pub(crate)`: a diagnostic needs
//! to observe production state, and that does not make those internals a stable
//! external contract.
//!
//! Spec: `tasks/cost-attribution-diagnostic-spec.md`.
//! Plan: `tasks/cost-attribution-diagnostic-plan.md`.

mod aggregate;
mod attribution;
mod audit;
mod census;
mod coverage;
mod depth;
mod grid;
mod memory;
mod parity;
mod pyramid;
mod records;
mod waste;

pub use aggregate::{
    Granularity, LadderRow, Visibility, Waterfall, WaterfallStage, coverage_gap, ladder,
    require_a_meshed_scene, visibility, waterfall, waterfall_submitted, waterfall_total,
};
pub use attribution::{
    AreaBuckets, Cell, FACE_GROUP_COUNT, QuadSlot, RecordClasses, attribute, attribute_areas,
    attribute_with_classes, face_group, face_visible, is_compact_eligible,
};
pub use audit::{AuditReport, audit};
#[cfg(feature = "gpu")]
pub use census::production_census;
pub use census::{PAGE, WallCensus, wall_census};
pub use coverage::{Coverage, CoverageOptions, DepthPrecision, OccluderSet, ray_box_interval};
pub use depth::{DepthBin, DepthDistribution, depth_distribution, world_axis_distribution};
pub use grid::{FLAG_CUTOUT, FLAG_NON_AIR, FLAG_OPAQUE, FLAG_TRANSLUCENT, FLAG_UNKNOWN, Grid};
pub use memory::{
    Availability, CELL_BYTES, Checkpoint, DEFAULT_MAX_CELLS, DiagnosticMemory, MemoryReport,
    ProcessMemory, logical_bits_bytes, logical_bytes_of, probe_process_memory,
};
pub use parity::{BranchProbe, branch_probes};
#[cfg(feature = "gpu")]
pub use parity::{
    ClassifierParity, ParityStatus, face_group_parity, record_class_parity, visibility_parity,
};
pub use pyramid::{MaterialClass, OPAQUE_PLACEHOLDER, Pyramid, PyramidLevel, VisualRule, pyramid};
pub use records::{COMPACT_BYTES, FALLBACK_BYTES, RecordReport, record_report};
pub use waste::{PageWaste, Spread, page_waste};
