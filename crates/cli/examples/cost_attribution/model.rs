/// A section's result. Four states, because "we did not run it", "it does not
/// apply", "it was skipped for a reason" and "the number is zero" are different
/// facts and a bare `0` cannot carry them.
#[derive(Debug, Clone)]
pub(super) enum Outcome<T> {
    Measured(T),
    NotApplicable(&'static str),
    Skipped(&'static str),
    NotRun,
}

/// The configuration that actually ran. Recorded rather than assumed, so a
/// result can be reproduced from the report alone.
#[derive(Debug, Clone)]
pub(super) struct ExecutedConfig {
    pub(super) scene: String,
    pub(super) material_source: &'static str,
    pub(super) yaw: f32,
    pub(super) elevation: f32,
    pub(super) camera_fit: &'static str,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) sample_spacing: f64,
    pub(super) sub_samples: usize,
    pub(super) occluder_set: &'static str,
    pub(super) depth_precision: &'static str,
    pub(super) max_cells: usize,
    pub(super) cell_budget_bytes: u64,
}

/// Production's own wall-page census, with the agreement verdict decided once in
/// execution rather than by whichever formatter renders it.
#[derive(Debug, Clone, Copy)]
pub(super) struct ProductionCensus {
    pub(super) pages: u64,
    pub(super) walls: u64,
    pub(super) agrees: bool,
}

/// The census section as a value, so both formatters read the same numbers. It
/// carries every figure the section reports, so the printer needs no grid, no
/// scene and no statistics.
#[derive(Debug, Clone)]
pub(super) struct CensusSection {
    pub(super) grid_min: [i64; 3],
    pub(super) grid_size: [i64; 3],
    pub(super) regions: u64,
    pub(super) quads: u64,
    pub(super) opaque_quads: u64,
    pub(super) cutout_quads: u64,
    pub(super) translucent_quads: u64,
    pub(super) blocks_visited: u64,
    pub(super) unknown_blocks: u64,
    pub(super) pages: u64,
    pub(super) walls: u64,
    pub(super) wall_fraction: f64,
    pub(super) opaque_blocks: u64,
    pub(super) non_air_blocks: u64,
    pub(super) production: Option<ProductionCensus>,
}

/// The waterfall section as a value: the stages plus the two figures that the
/// Markdown table, the JSON and the checks all read. They are computed once
/// here, so no formatter derives them a second time.
pub(super) struct WaterfallSection {
    pub(super) fall: blockscope_render::Waterfall,
    pub(super) total: u64,
    pub(super) submitted: u64,
}

/// One conservation or consistency verdict. Decided once in execution, so the
/// printer renders a verdict it was given instead of deriving one.
#[derive(Debug, Clone)]
pub(super) struct CheckRow {
    pub(super) label: &'static str,
    pub(super) ok: bool,
    pub(super) detail: String,
}

/// The checks section as a value.
#[derive(Debug, Clone)]
pub(super) struct Checks {
    pub(super) rows: Vec<CheckRow>,
}

/// The single owner of every computed result. Execution fills it once; the
/// Markdown and the JSON formatter both read this one instance, so no figure is
/// produced twice and no printer can recompute one.
pub(super) struct Sections {
    pub(super) census: Outcome<CensusSection>,
    pub(super) waterfall: Outcome<WaterfallSection>,
    pub(super) ladder: Outcome<Vec<blockscope_render::LadderRow>>,
    pub(super) sensitivity: Outcome<Vec<SensitivityRow>>,
    pub(super) parity: Outcome<ParityValue>,
    pub(super) checks: Checks,
}

/// The reporting-path cross-check, as counts.
#[cfg(feature = "gpu")]
#[derive(Debug, Clone)]
pub(super) struct ReportingPath {
    pub(super) report_compact_quads: u64,
    pub(super) production_compact_quads: u64,
}

/// The parity section as a value. It reuses the render crate's own
/// `ClassifierParity` and `BranchProbe` rather than copying their fields, and
/// it holds no grid, no scene and no camera.
#[cfg(feature = "gpu")]
#[derive(Debug)]
pub(super) struct ParitySection {
    pub(super) record: blockscope_render::ClassifierParity,
    pub(super) face: blockscope_render::ClassifierParity,
    pub(super) visibility: blockscope_render::ClassifierParity,
    /// The compact-quad count the report's own byte rows were built from.
    pub(super) report_compact_quads: u64,
    /// The same count as production's classifier produced it.
    pub(super) production_compact_quads: u64,
    /// Whether the two counts agree, which is the reporting-path cross-check.
    pub(super) reporting_uses_production: bool,
    /// An independent parity proof for the reporting path. It does not apply
    /// when the report's own byte rows were classified by production
    /// `compact::qualify`, because the comparison would be against itself. That
    /// is the recorded not-applicable result: not a skip, and not an unrun
    /// section.
    pub(super) independent_proof: Outcome<ReportingPath>,
    /// The zoom the visibility comparison ran at.
    pub(super) visibility_zoom: f64,
    pub(super) probes: Vec<blockscope_render::BranchProbe>,
}

/// Without the `gpu` feature there is no production classifier to compare
/// against, so the section has no value at all and its outcome is
/// `NotApplicable` rather than `Skipped` or `NotRun`.
#[cfg(feature = "gpu")]
pub(super) type ParityValue = ParitySection;

#[cfg(not(feature = "gpu"))]
pub(super) type ParityValue = ();

/// Predicate sensitivity: the same scene, mesh, camera, grid attribution and
/// granularity under three occluder sets.
///
/// Only the first is the production predicate. The other two are counterfactual
/// probes, and the report says so on every row.
/// One predicate's sensitivity result. This is data, produced once by execution
/// and consumed by both formatters; the `Waterfall` fields are not copied
/// because the summary below is all the section reports.
#[derive(Debug, Clone)]
pub(super) struct SensitivityRow {
    pub(super) predicate: &'static str,
    pub(super) counterfactual: bool,
    pub(super) occluder_blocks: u64,
    pub(super) visible_blocks: u64,
    pub(super) occlusion_dropped: u64,
    pub(super) submitted: u64,
    pub(super) conserved: bool,
}
