//! Minimal cost-attribution driver: load a scene, attribute it, and print the
//! drop-reason waterfall and the granularity ladder.
//!
//! This example exists to verify the diagnostic and to show its numbers. It is
//! **not** the diagnostic's interface: flags, JSON output, section filtering,
//! the textured variant, and the resolution sweep belong to a later slice.
//!
//! ```text
//! cargo run --release -p blockscope-cli --features diagnostics \
//!   --example cost_attribution -- fixtures/private/000001.litematic
//! ```
//!
//! Exit codes: 0 when the report is produced, 1 on a load, grid, attribution,
//! camera, coverage, area, or empty-scene failure.

use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
use blockscope_render::{
    Camera, Coverage, CoverageOptions, Granularity, RenderOptions, attribute_areas,
    attribute_with_classes, coverage_gap, depth_distribution, ladder, page_waste, record_report,
    require_a_meshed_scene, visibility, waterfall, waterfall_submitted, waterfall_total,
    world_axis_distribution,
};
use blockscope_scene::Scene;

/// The camera this driver reports on. The resolution sweep and the camera
/// sweep are later work; one fixed camera keeps the output comparable.
/// The sections the report can produce, in report order.
const SECTIONS: [&str; 12] = [
    "census",
    "waterfall",
    "ladder",
    "records",
    "pyramid",
    "depth",
    "waste",
    "memory",
    "sensitivity",
    "parity",
    "rules",
    "attribution",
];

/// Parsed and validated configuration. No computation lives here.
#[derive(Debug)]
struct Config {
    file: String,
    /// `None` means every section.
    sections: Option<std::collections::BTreeSet<&'static str>>,
    max_cells: usize,
    json: bool,
}

impl Config {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut file: Option<String> = None;
        let mut sections = std::collections::BTreeSet::new();
        let mut max_cells = blockscope_render::DEFAULT_MAX_CELLS;
        let mut json = false;
        let mut index = 0;
        while index < args.len() {
            let argument = &args[index];
            match argument.as_str() {
                "--section" => {
                    let value = args
                        .get(index + 1)
                        .ok_or_else(|| "--section needs a value".to_string())?;
                    for name in value.split(',') {
                        let name = name.trim();
                        let matched =
                            SECTIONS
                                .iter()
                                .find(|known| **known == name)
                                .ok_or_else(|| {
                                    format!(
                                        "unknown section {name:?}; known sections are {SECTIONS:?}"
                                    )
                                })?;
                        sections.insert(*matched);
                    }
                    index += 2;
                }
                "--max-cells" => {
                    let value = args
                        .get(index + 1)
                        .ok_or_else(|| "--max-cells needs a value".to_string())?;
                    max_cells = value
                        .parse::<usize>()
                        .map_err(|error| format!("--max-cells: {error}"))?;
                    if max_cells == 0 {
                        return Err("--max-cells must be positive".to_string());
                    }
                    index += 2;
                }
                "--json" => {
                    json = true;
                    index += 1;
                }
                other if other.starts_with("--") => {
                    return Err(format!("unknown argument {other:?}"));
                }
                other => {
                    if file.is_some() {
                        return Err(format!("unexpected second path {other:?}"));
                    }
                    file = Some(other.to_string());
                    index += 1;
                }
            }
        }
        Ok(Self {
            file: file.ok_or_else(|| {
                "usage: cost_attribution <file.litematic> [--section a,b] [--max-cells N]"
                    .to_string()
            })?,
            max_cells,
            json,
            sections: (!sections.is_empty()).then_some(sections),
        })
    }

    /// Whether a section is in scope. This controls execution and printing only:
    /// it never changes a section's numbers.
    fn wants(&self, section: &str) -> bool {
        match &self.sections {
            None => true,
            Some(sections) => sections.contains(section),
        }
    }
}

/// The camera this driver reports on. The camera and resolution sweeps are a
/// later slice; one fixed camera keeps these rows comparable between runs.
const YAW: f32 = 45.0;
const ELEVATION: f32 = 30.0;
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
/// Triangles per second the reference card sustains, from
/// `tasks/3d-interactive-engine-feasibility.md`. An order of magnitude, not a
/// promise: the residency rows in `docs/performance-interactive.md` are not
/// linear in quads.
const TRIANGLES_PER_SECOND: f64 = 300e6;
/// The 4 GB reference card's working set.
const WORKING_SET_BYTES: u64 = 2_358 * 1024 * 1024;
/// Coarse pyramid levels to build. Level 1 is 2 blocks per cell.
const PYRAMID_LEVELS: u32 = 3;

/// A section's result. Four states, because "we did not run it", "it does not
/// apply", "it was skipped for a reason" and "the number is zero" are different
/// facts and a bare `0` cannot carry them.
#[derive(Debug, Clone)]
enum Outcome<T> {
    Measured(T),
    NotApplicable(&'static str),
    Skipped(&'static str),
    NotRun,
}

impl<T> Outcome<T> {
    /// One JSON shape for every section: a status and, only when measured, a
    /// value. A reader never has to guess whether `0` means zero or absence.
    fn to_json(&self, body: impl Fn(&T) -> serde_json::Value) -> serde_json::Value {
        match self {
            Self::Measured(value) => serde_json::json!({
                "status": "measured",
                "value": body(value),
            }),
            Self::NotApplicable(reason) => serde_json::json!({
                "status": "not-applicable",
                "reason": reason,
            }),
            Self::Skipped(reason) => serde_json::json!({
                "status": "skipped",
                "reason": reason,
            }),
            Self::NotRun => serde_json::json!({ "status": "not-run" }),
        }
    }
}

/// The configuration that actually ran. Recorded rather than assumed, so a
/// result can be reproduced from the report alone.
#[derive(Debug, Clone)]
struct ExecutedConfig {
    scene: String,
    material_source: &'static str,
    yaw: f32,
    elevation: f32,
    camera_fit: &'static str,
    width: u32,
    height: u32,
    sample_spacing: f64,
    sub_samples: usize,
    occluder_set: &'static str,
    depth_precision: &'static str,
    max_cells: usize,
    cell_budget_bytes: u64,
}

impl ExecutedConfig {
    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "scene": self.scene,
            "materialSource": self.material_source,
            "camera": {
                "yaw": self.yaw,
                "elevation": self.elevation,
                "fit": self.camera_fit,
                "width": self.width,
                "height": self.height,
            },
            "coverage": {
                "sampleSpacing": self.sample_spacing,
                "subSamples": self.sub_samples,
                "depthPrecision": self.depth_precision,
            },
            "occluderSet": self.occluder_set,
            "cellBudget": {
                "maxCells": self.max_cells,
                "bytes": self.cell_budget_bytes,
            },
        })
    }
}

/// Production's own wall-page census, with the agreement verdict decided once in
/// execution rather than by whichever formatter renders it.
#[derive(Debug, Clone, Copy)]
struct ProductionCensus {
    pages: u64,
    walls: u64,
    agrees: bool,
}

/// The census section as a value, so both formatters read the same numbers. It
/// carries every figure the section reports, so the printer needs no grid, no
/// scene and no statistics.
#[derive(Debug, Clone)]
struct CensusSection {
    grid_min: [i64; 3],
    grid_size: [i64; 3],
    regions: u64,
    quads: u64,
    opaque_quads: u64,
    cutout_quads: u64,
    translucent_quads: u64,
    blocks_visited: u64,
    unknown_blocks: u64,
    pages: u64,
    walls: u64,
    wall_fraction: f64,
    opaque_blocks: u64,
    non_air_blocks: u64,
    production: Option<ProductionCensus>,
}

impl CensusSection {
    fn to_json(&self) -> serde_json::Value {
        let production = match self.production {
            Some(production) => serde_json::json!({
                "pages": production.pages,
                "walls": production.walls,
                "agrees": production.agrees,
            }),
            None => serde_json::json!({ "status": "unavailable" }),
        };
        serde_json::json!({
            "grid": { "min": self.grid_min, "size": self.grid_size },
            "regions": self.regions,
            "quads": self.quads,
            "opaqueQuads": self.opaque_quads,
            "cutoutQuads": self.cutout_quads,
            "translucentQuads": self.translucent_quads,
            "blocksVisited": self.blocks_visited,
            "unknownBlocks": self.unknown_blocks,
            "pages": self.pages,
            "walls": self.walls,
            "wallFraction": self.wall_fraction,
            "opaqueBlocks": self.opaque_blocks,
            "nonAirBlocks": self.non_air_blocks,
            "production": production,
        })
    }
}

/// The waterfall section as a value: the stages plus the two figures that the
/// Markdown table, the JSON and the checks all read. They are computed once
/// here, so no formatter derives them a second time.
struct WaterfallSection {
    fall: blockscope_render::Waterfall,
    total: u64,
    submitted: u64,
}

/// One conservation or consistency verdict. Decided once in execution, so the
/// printer renders a verdict it was given instead of deriving one.
#[derive(Debug, Clone)]
struct CheckRow {
    label: &'static str,
    ok: bool,
    detail: String,
}

/// The checks section as a value.
#[derive(Debug, Clone)]
struct Checks {
    rows: Vec<CheckRow>,
}

/// The single owner of every computed result. Execution fills it once; the
/// Markdown and the JSON formatter both read this one instance, so no figure is
/// produced twice and no printer can recompute one.
struct Sections {
    census: Outcome<CensusSection>,
    waterfall: Outcome<WaterfallSection>,
    ladder: Outcome<Vec<blockscope_render::LadderRow>>,
    sensitivity: Outcome<Vec<SensitivityRow>>,
    parity: Outcome<ParityValue>,
    checks: Checks,
}

/// Execution: the census, computed once. Nothing else in the report reads it, so
/// `--section` may skip this computation without changing another section.
fn run_census(
    grid: &blockscope_render::Grid,
    scene: &Scene,
    statistics: &blockscope_mesh::MeshStatistics,
) -> CensusSection {
    let census = blockscope_render::wall_census(grid);
    #[cfg(feature = "gpu")]
    let production_counts = Some(blockscope_render::production_census(scene));
    #[cfg(not(feature = "gpu"))]
    let production_counts: Option<(u64, u64)> = None;
    CensusSection {
        grid_min: grid.min(),
        grid_size: grid.size(),
        regions: scene.regions.len() as u64,
        quads: statistics.quads,
        opaque_quads: statistics.opaque_quads,
        cutout_quads: statistics.cutout_quads,
        translucent_quads: statistics.translucent_quads,
        blocks_visited: statistics.blocks_visited,
        unknown_blocks: statistics.unknown_blocks,
        pages: census.pages,
        walls: census.walls,
        wall_fraction: census.wall_fraction(),
        opaque_blocks: census.opaque_blocks,
        non_air_blocks: census.non_air_blocks,
        production: production_counts.map(|(pages, walls)| ProductionCensus {
            pages,
            walls,
            agrees: pages == census.pages && walls == census.walls,
        }),
    }
}

/// Execution: the waterfall, computed once, with the two figures every reader
/// needs already resolved.
fn run_waterfall(
    grid: &blockscope_render::Grid,
    seen: &blockscope_render::Visibility,
    areas: &blockscope_render::AreaBuckets,
    forward: [f64; 3],
) -> WaterfallSection {
    let fall = waterfall(grid, seen, areas, forward);
    WaterfallSection {
        total: waterfall_total(&fall),
        submitted: waterfall_submitted(&fall),
        fall,
    }
}

/// Execution: decide every check once. The comparisons live here rather than in
/// the printer, so a report cannot be rendered from a verdict that was never
/// computed against the same results the other sections read.
fn run_checks(
    waterfall: &WaterfallSection,
    ladder: &[blockscope_render::LadderRow],
    statistics: &blockscope_mesh::MeshStatistics,
    records: &blockscope_render::RecordReport,
    waste: &blockscope_render::PageWaste,
    memory: &blockscope_render::MemoryReport,
) -> Checks {
    let mut rows = Vec::new();
    let total = waterfall.total;
    let submitted = waterfall.submitted;
    let dropped: u64 = waterfall
        .fall
        .stages
        .iter()
        .map(|stage| stage.quads_dropped)
        .sum();
    rows.push(CheckRow {
        label: "dropped plus submitted equals the quad total",
        ok: dropped + submitted == total,
        detail: format!(
            "{dropped} + {submitted} = {} against {total}",
            dropped + submitted
        ),
    });
    rows.push(CheckRow {
        label: "the quad total equals MeshStatistics",
        ok: total == statistics.quads,
        detail: format!("{total} against {}", statistics.quads),
    });
    if let Some(row) = ladder
        .iter()
        .find(|row| row.granularity == Granularity::Block)
    {
        rows.push(CheckRow {
            label: "the block rung equals the waterfall submitted count",
            ok: row.submitted_quads == submitted,
            detail: format!("{} against {submitted}", row.submitted_quads),
        });
    }
    rows.push(CheckRow {
        label: "no rung submits fewer than the block rung",
        ok: ladder.iter().all(|row| row.submitted_quads >= submitted),
        detail: "a coarser unit submits every record it holds, not only its visible blocks"
            .to_string(),
    });
    rows.push(CheckRow {
        label: "record scene bytes equal the per-page occupancy total",
        ok: records.scene_bytes == waste.occupancy.total,
        detail: format!("{} against {}", records.scene_bytes, waste.occupancy.total),
    });
    rows.push(CheckRow {
        label: "record class split partitions every quad",
        ok: records.compact_quads + records.fallback_quads == total,
        detail: format!(
            "{} + {} = {} against {total}",
            records.compact_quads,
            records.fallback_quads,
            records.compact_quads + records.fallback_quads
        ),
    });
    if let Some(last) = memory.checkpoints.last() {
        rows.push(CheckRow {
            label: "the cell array fits its allocation budget",
            ok: last.diagnostic.cells <= memory.cell_budget_bytes,
            detail: format!(
                "{} against {} B",
                last.diagnostic.cells, memory.cell_budget_bytes
            ),
        });
    }
    Checks { rows }
}

fn waterfall_to_json(section: &WaterfallSection) -> serde_json::Value {
    serde_json::json!({
        "stages": section
            .fall
            .stages
            .iter()
            .map(|stage| serde_json::json!({
                "stage": stage.label,
                "quadsRemaining": stage.quads_remaining,
                "quadsDropped": stage.quads_dropped,
                "trianglesSaved": stage.triangles_saved,
                "cumulativeMicros": stage.cumulative_micros,
                "incrementalMicros": stage.incremental_micros,
            }))
            .collect::<Vec<_>>(),
        "totalQuads": section.total,
        "submittedQuads": section.submitted,
        "submittedByArea": {
            "belowQuarterPixel": section.fall.submitted_by_area[0],
            "belowOnePixel": section.fall.submitted_by_area[1],
            "atOrAboveOnePixel": section.fall.submitted_by_area[2],
        },
        "submittedByLayer": {
            "opaque": section.fall.submitted_by_layer[0],
            "cutout": section.fall.submitted_by_layer[1],
            "translucent": section.fall.submitted_by_layer[2],
        },
    })
}

fn ladder_to_json(rows: &[blockscope_render::LadderRow]) -> serde_json::Value {
    serde_json::json!(
        rows.iter()
            .map(|row| serde_json::json!({
                "granularity": row.granularity.label(),
                "visibleUnits": row.visible_units,
                "submittedQuads": row.submitted_quads,
                "submittedTriangles": row.submitted_triangles,
                "drawCallsCompact": row.draw_calls_compact,
                "drawCallsFallback": row.draw_calls_fallback,
                "stateChangesCompact": row.state_changes_compact,
                "residentBytes": row.resident_bytes,
                "cullingMicros": row.culling_micros,
            }))
            .collect::<Vec<_>>()
    )
}

/// The reporting-path cross-check, as counts.
#[cfg(feature = "gpu")]
#[derive(Debug, Clone)]
struct ReportingPath {
    report_compact_quads: u64,
    production_compact_quads: u64,
}

/// The parity section as a value. It reuses the render crate's own
/// `ClassifierParity` and `BranchProbe` rather than copying their fields, and
/// it holds no grid, no scene and no camera.
#[cfg(feature = "gpu")]
#[derive(Debug)]
struct ParitySection {
    record: blockscope_render::ClassifierParity,
    face: blockscope_render::ClassifierParity,
    visibility: blockscope_render::ClassifierParity,
    /// The compact-quad count the report's own byte rows were built from.
    report_compact_quads: u64,
    /// The same count as production's classifier produced it.
    production_compact_quads: u64,
    /// Whether the two counts agree, which is the reporting-path cross-check.
    reporting_uses_production: bool,
    /// An independent parity proof for the reporting path. It does not apply
    /// when the report's own byte rows were classified by production
    /// `compact::qualify`, because the comparison would be against itself. That
    /// is the recorded not-applicable result: not a skip, and not an unrun
    /// section.
    independent_proof: Outcome<ReportingPath>,
    /// The zoom the visibility comparison ran at.
    visibility_zoom: f64,
    probes: Vec<blockscope_render::BranchProbe>,
}

/// Without the `gpu` feature there is no production classifier to compare
/// against, so the section has no value at all and its outcome is
/// `NotApplicable` rather than `Skipped` or `NotRun`.
#[cfg(feature = "gpu")]
type ParityValue = ParitySection;
#[cfg(not(feature = "gpu"))]
type ParityValue = ();

/// Execution: every parity comparison, the zoom camera included. The printer
/// used to run all of this itself, which is why a `--json` run reported the
/// section as not run.
#[cfg(feature = "gpu")]
fn run_parity(
    grid: &blockscope_render::Grid,
    scene: &Scene,
    options: &RenderOptions,
    records: &blockscope_render::RecordReport,
    threads: u32,
) -> Result<ParitySection, String> {
    use blockscope_render::{face_group_parity, record_class_parity, visibility_parity};

    let record = record_class_parity(scene, options, threads)?;
    let face = face_group_parity();
    // Production's page graph culls nothing on an auto-fit camera, so the
    // visibility comparison uses a zoomed camera where it actually decides.
    let visibility_zoom = 4.0;
    let zoom_options = RenderOptions {
        camera_zoom: Some(visibility_zoom),
        ..options.clone()
    };
    let zoom_camera =
        Camera::new(&scene.bounds, &zoom_options).map_err(|error| error.to_string())?;
    let visibility = visibility_parity(grid, scene, &zoom_camera, &scene.bounds, WIDTH, HEIGHT);
    let production_compact_quads = record.tp + record.false_negatives;
    let reporting_uses_production = records.compact_quads == production_compact_quads;
    let independent_proof = if reporting_uses_production {
        Outcome::NotApplicable(
            "the report's byte rows were built by production compact::qualify, so a comparison would be against itself",
        )
    } else {
        Outcome::Measured(ReportingPath {
            report_compact_quads: records.compact_quads,
            production_compact_quads,
        })
    };
    Ok(ParitySection {
        report_compact_quads: records.compact_quads,
        production_compact_quads,
        reporting_uses_production,
        independent_proof,
        record,
        face,
        visibility,
        visibility_zoom,
        probes: blockscope_render::branch_probes(threads)?,
    })
}

/// Execution: the parity outcome for this configuration. Nothing else in the
/// report reads parity, so an excluded run skips the computation.
#[cfg(feature = "gpu")]
fn parity_outcome(
    config: &Config,
    grid: &blockscope_render::Grid,
    scene: &Scene,
    options: &RenderOptions,
    records: &blockscope_render::RecordReport,
    threads: u32,
) -> Result<Outcome<ParityValue>, String> {
    if !config.wants("parity") {
        return Ok(Outcome::Skipped("excluded by --section"));
    }
    Ok(Outcome::Measured(run_parity(
        grid, scene, options, records, threads,
    )?))
}

#[cfg(not(feature = "gpu"))]
fn parity_outcome(
    _config: &Config,
    _grid: &blockscope_render::Grid,
    _scene: &Scene,
    _options: &RenderOptions,
    _records: &blockscope_render::RecordReport,
    _threads: u32,
) -> Result<Outcome<ParityValue>, String> {
    Ok(Outcome::NotApplicable("requires the gpu feature"))
}

/// Reporting: one row, with the classification kept as it was decided. A
/// `NotComparable` row stays not comparable: it is never flattened into a pass,
/// a failure, or a not-applicable section.
#[cfg(feature = "gpu")]
fn parity_row_to_json(parity: &blockscope_render::ClassifierParity) -> serde_json::Value {
    use blockscope_render::ParityStatus;
    let (verdict, reason) = match parity.status {
        ParityStatus::Holds => ("holds", None),
        ParityStatus::Violated => ("violated", None),
        ParityStatus::NotComparable(reason) => ("not-comparable", Some(reason)),
    };
    let by_layer = parity.by_layer.map(|layers| {
        layers
            .iter()
            .enumerate()
            .map(|(index, (tp, fp, tn, false_negatives))| {
                let layer = ["opaque", "cutout", "translucent"][index];
                serde_json::json!({
                    "layer": layer,
                    "tp": tp,
                    "fp": fp,
                    "tn": tn,
                    "falseNegatives": false_negatives,
                })
            })
            .collect::<Vec<_>>()
    });
    serde_json::json!({
        "classifier": parity.classifier,
        "positive": parity.positive,
        "rule": parity.rule,
        "decisions": parity.decisions,
        "tp": parity.tp,
        "fp": parity.fp,
        "tn": parity.tn,
        "falseNegatives": parity.false_negatives,
        "rawDifferences": parity.raw_differences,
        "byLayer": by_layer,
        "oneDirectionalOk": parity.one_directional_ok,
        "verdict": verdict,
        "verdictReason": reason,
        "isGate": parity.status.is_gate(),
    })
}

#[cfg(feature = "gpu")]
fn parity_to_json(section: &ParitySection) -> serde_json::Value {
    serde_json::json!({
        "rows": {
            "recordClass": parity_row_to_json(&section.record),
            "faceGroup": parity_row_to_json(&section.face),
            "visibility": parity_row_to_json(&section.visibility),
        },
        "reportingPath": {
            "reportCompactQuads": section.report_compact_quads,
            "productionCompactQuads": section.production_compact_quads,
            "usesProduction": section.reporting_uses_production,
        },
        "independentReportingPathProof": section.independent_proof.to_json(|counts| {
            serde_json::json!({
                "reportCompactQuads": counts.report_compact_quads,
                "productionCompactQuads": counts.production_compact_quads,
            })
        }),
        "visibilityZoom": section.visibility_zoom,
        "branchProbes": section
            .probes
            .iter()
            .map(|probe| serde_json::json!({
                "block": probe.block,
                "opaque": probe.opaque,
                "expectedOpaque": probe.expected_opaque,
                "layer": probe.layer,
                "expectedLayer": probe.expected_layer,
                "fluid": probe.fluid,
                "quads": probe.quads,
                "layers": probe.layers,
                "ok": probe.ok,
            }))
            .collect::<Vec<_>>(),
    })
}

#[cfg(not(feature = "gpu"))]
fn parity_to_json(_: &()) -> serde_json::Value {
    serde_json::json!({})
}

/// Reporting: a section that is printed but has no structured execution path
/// yet. `not-run` is a different fact from `skipped`: nothing decided to skip
/// these, they simply are not computed into the report value, so a consumer
/// cannot read a number for them and must not read the absence as a zero.
fn not_yet_structured() -> serde_json::Value {
    Outcome::<()>::NotRun.to_json(|_| serde_json::json!({}))
}

/// Reporting: apply the output scope. A section `--section` excludes is reported
/// as skipped, exactly as the census is, so a JSON consumer sees the same scope
/// the Markdown prints. This filters presentation only: the waterfall and the
/// ladder stay computed when excluded, because the checks read them.
fn scoped<T>(
    wanted: bool,
    outcome: &Outcome<T>,
    body: impl Fn(&T) -> serde_json::Value,
) -> serde_json::Value {
    if wanted {
        outcome.to_json(body)
    } else {
        Outcome::<T>::Skipped("excluded by --section").to_json(body)
    }
}

fn main() {
    std::process::exit(exit_code(run()));
}

/// The example's exit contract: 0 when the report is produced, 1 on any
/// load, grid, attribution, camera, coverage, area, or empty-scene failure.
fn exit_code(result: Result<(), String>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
    }
}

fn run() -> Result<(), String> {
    let started = std::time::Instant::now();
    let mut checkpoints: Vec<blockscope_render::Checkpoint> = Vec::new();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = Config::parse(&args)?;

    let scene = load(&config.file)?;
    checkpoints.push(checkpoint("after parse", &started, 0, 0, 0));
    let mut grid = blockscope_render::Grid::new_with_limit(&scene, config.max_cells)
        .map_err(|error| format!("cannot build the occluder grid: {error}"))?;
    checkpoints.push(checkpoint(
        "after grid",
        &started,
        grid.logical_bytes(),
        0,
        0,
    ));
    let threads = std::thread::available_parallelism()
        .map(|value| value.get() as u32)
        .unwrap_or(1);
    let options = RenderOptions {
        width: WIDTH,
        height: HEIGHT,
        yaw: YAW,
        elevation: ELEVATION,
        supersample: 1,
        ..Default::default()
    };
    // Production `compact::qualify` is the authority on the record class, so it
    // is used whenever the gpu feature makes it reachable.
    #[cfg(feature = "gpu")]
    let classes = blockscope_render::RecordClasses::Production(options.clone());
    #[cfg(not(feature = "gpu"))]
    let classes = blockscope_render::RecordClasses::Approximate;

    let statistics = attribute_with_classes(&mut grid, &scene, threads, &classes)?;
    require_a_meshed_scene(&statistics)?;
    checkpoints.push(checkpoint(
        "after attribution",
        &started,
        grid.logical_bytes(),
        0,
        0,
    ));

    let camera = Camera::new(&scene.bounds, &options).map_err(|error| error.to_string())?;
    let coverage = Coverage::new(&grid, &camera, CoverageOptions::VALIDATED)?;
    let areas = attribute_areas(&grid, &scene, &camera, threads)?;
    let seen = visibility(&grid, &coverage, f64::from(WIDTH), f64::from(HEIGHT));
    checkpoints.push(checkpoint(
        "after visibility",
        &started,
        grid.logical_bytes(),
        coverage.logical_bytes(),
        seen.logical_bytes(),
    ));
    let depth = depth_distribution(&grid, &seen, &camera, 16);
    let world = world_axis_distribution(&grid, &seen, &camera, 16, None);
    let waste = page_waste(&grid, &seen, camera.forward());
    let records = record_report(&grid, &seen, camera.forward(), classes.is_production());
    let mut pyramids: Vec<blockscope_render::Pyramid> = Vec::new();
    for rule in blockscope_render::VisualRule::ALL {
        pyramids.push(blockscope_render::pyramid(
            &scene,
            rule,
            PYRAMID_LEVELS,
            &camera,
            (f64::from(WIDTH), f64::from(HEIGHT)),
            threads,
        )?);
        checkpoints.push(checkpoint(
            match rule {
                blockscope_render::VisualRule::Majority => "after pyramid majority",
                blockscope_render::VisualRule::OpaqueMajority => "after pyramid opaque-maj",
                blockscope_render::VisualRule::MaterialClass => "after pyramid material",
            },
            &started,
            grid.logical_bytes(),
            coverage.logical_bytes(),
            seen.logical_bytes(),
        ));
    }
    let memory = blockscope_render::MemoryReport::new(config.max_cells, checkpoints);

    let executed = ExecutedConfig {
        scene: config.file.clone(),
        material_source: "colour catalogue",
        yaw: YAW,
        elevation: ELEVATION,
        camera_fit: "auto-fit (no target, no zoom)",
        width: WIDTH,
        height: HEIGHT,
        sample_spacing: CoverageOptions::VALIDATED.sample_spacing,
        sub_samples: CoverageOptions::VALIDATED.sub_samples,
        occluder_set: "opaque (production predicate)",
        depth_precision: "f32",
        max_cells: config.max_cells,
        cell_budget_bytes: memory.cell_budget_bytes,
    };

    // Execution: every reported result is computed once, here, and `Sections` is
    // the only owner the two formatters read.
    //
    // The waterfall and the ladder are computed even when `--section` excludes
    // them: the checks section and the sensitivity cross-check read them, so
    // skipping the computation would change what another section reports, which
    // `--section` must never do.
    //
    // The census is read by nothing else, so an excluded run skips it and reports
    // the skip rather than a number.
    let census = if config.wants("census") {
        Outcome::Measured(run_census(&grid, &scene, &statistics))
    } else {
        Outcome::Skipped("excluded by --section")
    };
    let waterfall_section = run_waterfall(&grid, &seen, &areas, camera.forward());
    let ladder_rows = ladder(&grid, &seen, camera.forward());
    // Execution: the three predicates are computed once, here, and the rows are
    // the only source both formatters read.
    let sensitivity = if config.wants("sensitivity") {
        let (rows, executions) = run_sensitivity(&grid, &camera, &areas, &statistics)?;
        debug_assert_eq!(executions, rows.len(), "one execution per predicate");
        Outcome::Measured(rows)
    } else {
        Outcome::Skipped("excluded by --section")
    };
    let checks = run_checks(
        &waterfall_section,
        &ladder_rows,
        &statistics,
        &records,
        &waste,
        &memory,
    );
    // Execution: the parity comparison, skipped when `--section` excludes it
    // because nothing else reads it. Without the gpu feature it does not apply.
    let parity = parity_outcome(&config, &grid, &scene, &options, &records, threads)?;
    let sections = Sections {
        census,
        waterfall: Outcome::Measured(waterfall_section),
        ladder: Outcome::Measured(ladder_rows),
        sensitivity,
        parity,
        checks,
    };

    if config.json {
        let report = serde_json::json!({
            "config": executed.to_json(),
            "sections": {
                "census": sections.census.to_json(|section| section.to_json()),
                "waterfall": scoped(
                    config.wants("waterfall"),
                    &sections.waterfall,
                    waterfall_to_json,
                ),
                "ladder": scoped(config.wants("ladder"), &sections.ladder, |rows| {
                    ladder_to_json(rows)
                }),
                "parity": sections.parity.to_json(parity_to_json),
                "sensitivity": sections.sensitivity.to_json(|rows| sensitivity_to_json(rows)),
                // Printed by the Markdown path, but not computed into the report
                // value yet, so they are not-run rather than skipped.
                "records": not_yet_structured(),
                "pyramid": not_yet_structured(),
                "depth": not_yet_structured(),
                "waste": not_yet_structured(),
                "memory": not_yet_structured(),
            },
            // Named so a consumer cannot mistake absence for a zero result.
            "notYetInStructuredReport": ["records", "pyramid", "depth", "waste", "memory"],
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?
        );
        return Ok(());
    }

    if config.sections.is_some() {
        println!("Section filter active. Unlisted sections are not printed. The census");
        println!("and the sensitivity rows are not computed either, because no other");
        println!("section reads them. Every other section is still computed, because the");
        println!("checks section reads the waterfall, the ladder, the records, the waste");
        println!("and the memory rows; the plan records that as the remaining half of this");
        println!("contract.");
        println!();
    }
    if config.wants("rules") || config.wants("attribution") {
        print_rules();
        print_attribution_deviation();
        if let Some(gap) = coverage_gap(&statistics) {
            println!("## Known gap");
            println!("{gap}");
            println!();
        }
    }
    if let Outcome::Measured(section) = &sections.census {
        print_census(section);
    }
    if config.wants("waterfall")
        && let Outcome::Measured(section) = &sections.waterfall
    {
        print_waterfall(section);
    }
    if config.wants("ladder")
        && let Outcome::Measured(rows) = &sections.ladder
    {
        print_ladder(rows);
    }
    if let (Outcome::Measured(sensitivity_rows), Outcome::Measured(ladder_rows)) =
        (&sections.sensitivity, &sections.ladder)
    {
        print_sensitivity(sensitivity_rows, statistics.blocks_visited, ladder_rows);
    }
    match &sections.parity {
        #[cfg(feature = "gpu")]
        Outcome::Measured(section) => print_parity(section),
        Outcome::NotApplicable(_) => {
            println!("## Production parity");
            println!("unavailable: the parity comparison needs the gpu feature, because");
            println!("production's classifiers live behind it. Nothing is substituted here.");
            println!();
        }
        // Skipped by `--section`, so nothing is printed and the JSON reports the
        // skip. Not run is a different state and this path never produces it.
        _ => {}
    }
    if config.wants("records") {
        print_records(&records, classes.label());
    }
    if config.wants("pyramid") {
        print_pyramids(&pyramids);
    }
    if config.wants("depth") {
        print_depth(&depth, &world);
    }
    if config.wants("waste") {
        print_waste(&waste);
    }
    if config.wants("memory") {
        print_memory(&memory);
    }
    print_checks(&sections.checks);
    Ok(())
}

/// One observation of the diagnostic's own containers and the process.
fn checkpoint(
    name: &'static str,
    started: &std::time::Instant,
    cells: u64,
    coverage: u64,
    visibility_bytes: u64,
) -> blockscope_render::Checkpoint {
    blockscope_render::Checkpoint {
        name,
        diagnostic: blockscope_render::DiagnosticMemory {
            cells,
            coverage,
            visibility: visibility_bytes,
        },
        process: blockscope_render::probe_process_memory(),
        elapsed_ms: started.elapsed().as_millis() as u64,
    }
}

fn print_memory(memory: &blockscope_render::MemoryReport) {
    println!("## Memory");
    println!("Three currencies, kept apart and never added together:");
    println!("- container logical capacity: capacity() x size_of, not resident memory;");
    println!("- process memory: what the OS reports. Current and peak are different, and");
    println!("  the peak is a high-water mark for the whole process since it started, not");
    println!("  the allocation of any one stage;");
    println!("- the cell allocation budget: the --max-cells cap times 24 bytes. It bounds");
    println!("  the Cell array and nothing else.");
    println!();
    println!(
        "cell allocation budget: {} cells x {} B = {} B ({} MiB), Cell array only",
        memory.max_cells,
        blockscope_render::CELL_BYTES,
        memory.cell_budget_bytes,
        memory.cell_budget_bytes / (1024 * 1024)
    );
    println!();
    println!(
        "{:<20} {:>8} {:>14} {:>14} {:>14} {:>16} {:>16}",
        "checkpoint", "ms", "cells", "coverage", "visibility", "proc current", "proc peak"
    );
    for point in &memory.checkpoints {
        let cell = |value: Option<u64>| match value {
            Some(bytes) => format!("{bytes}"),
            None => "unavailable".to_string(),
        };
        println!(
            "{:<20} {:>8} {:>14} {:>14} {:>14} {:>16} {:>16}",
            point.name,
            point.elapsed_ms,
            point.diagnostic.cells,
            point.diagnostic.coverage,
            point.diagnostic.visibility,
            cell(point.process.current_bytes),
            cell(point.process.peak_bytes),
        );
    }
    println!();
    if let Some(last) = memory.checkpoints.last() {
        println!(
            "diagnostic-owned logical capacity at the last checkpoint: {} B",
            last.diagnostic.total()
        );
        println!(
            "process memory source: {} ({})",
            last.process.source,
            last.process.availability.label()
        );
        match last.process.private_bytes {
            Some(bytes) => println!("process private bytes: {bytes}"),
            None => println!("process private bytes: unavailable"),
        }
        match memory.peak_to_diagnostic_ratio() {
            Some(ratio) => println!("process peak / diagnostic logical capacity: {ratio:.2}x"),
            None => println!("process peak / diagnostic logical capacity: unavailable"),
        }
    }
    println!();
    println!("The parsed scene, the material snapshot, and decoded textures are part of");
    println!("process memory but are not owned by the diagnostic, so they appear in the");
    println!("process columns and in neither diagnostic column.");
    println!("The streaming mesh chunk is transient: it is dropped as pages are consumed");
    println!("and is not retained, so it is absent from every column rather than guessed.");
    println!("A peak change between two checkpoints is not an allocation made by that");
    println!("stage; only the checkpoint columns are.");
    println!();
}

/// The attribution rule's measured deviation, recorded rather than hidden.
///
/// These numbers were measured on `000001` at yaw 45 / elevation 30 by
/// `attribution_audit`, which compares attribution against the mesher's own
/// `BlockInstance` quad ranges. They are a measurement for that fixture and
/// camera, not a general bound; another scene needs the audit re-run.
fn print_attribution_deviation() {
    println!("## Known attribution deviation");
    println!("A quad is attributed to floor(centroid - 0.5 * normal) plus the page");
    println!("origin. For an inward-facing quad on an interior block boundary that");
    println!("lands on the neighbouring block. Measured on 000001 at this camera:");
    println!("- 3,401,011 of 79,025,645 covered quads attributed to a neighbour (4.30%)");
    println!("- every one of them one axis by one block; none involved clamping");
    println!("- 58,396 of them cross a visibility boundary");
    println!("- submitted quads move by -5,916 of 3,615,968, which is -0.164%");
    println!("The direction is conservative: the report understates the submitted work.");
    println!("Re-measure with `attribution_audit` for another scene.");
    println!();
}

fn load(path: &str) -> Result<Scene, String> {
    let input = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
    let decode_limits = DecodeLimits {
        max_input_bytes: 1 << 40,
        max_decompressed_bytes: 1 << 40,
        max_total_bytes: 1 << 40,
        ignore_block_entity_nbt: true,
        ..Default::default()
    };
    let scene_limits = LitematicLimits {
        max_volume_per_region: 1_000_000_000_000,
        max_total_volume: 1_000_000_000_000,
        ..Default::default()
    };
    let file = LitematicFile::parse_bytes(&input, &decode_limits, &scene_limits)
        .map_err(|error| error.to_string())?;
    file.into_scene().map_err(|error| error.to_string())
}

fn print_rules() {
    println!("## Rules");
    println!("Every number below is derived by one rule, stated here.");
    println!("- Submitted quads: quads in face groups that are non-empty and pass");
    println!("  face_visible, which is what residency::draw_frame counts as");
    println!("  visible_quads. Mirrors instance::face_visible and instance::face_group.");
    println!("- Submitted triangles: twice the submitted quads.");
    println!("- Draw calls (compact): one per kept unit per non-empty visible group,");
    println!("  over the six groups draw_compact_pages walks.");
    println!("- Draw calls (fallback): the same over the seven groups");
    println!("  draw_instance_batches walks.");
    println!("- State changes (compact): kept units with a compact draw, plus the");
    println!("  compact draws, plus the frame's one vertex-buffer bind.");
    println!("- Resident bytes: 32 per compact-eligible quad plus 92 per fallback");
    println!("  quad, the two strides in residency.rs. This is record occupancy, not the");
    println!("  arena's charge: the size-class rounding the arena applies is reported per");
    println!("  page below and is larger.");
    println!("- Projected-area buckets: a second streaming pass, because screen area");
    println!("  depends on the camera. Quad counts still come from the first pass.");
    println!("- Granularity rungs all read the same Cell table, so they cannot");
    println!("  disagree about how many quads exist.");
    println!("- The depth distribution is camera-space, `(p - c) . f`; the world-axis");
    println!("  histogram is reported separately and is not a visibility measurement.");
    println!("- Per-page percentiles are over pages with at least one drawn block.");
    println!("- Pyramid levels are real coarse Scenes meshed by the production mesher.");
    println!("  The occluder rule is all-children-opaque and is independent of the visual");
    println!("  rule; projected pixels are an AABB estimate, not visible coverage.");
    println!("- Memory keeps three currencies apart: container logical capacity, process");
    println!("  memory (current and peak separately), and the cell allocation budget.");
    println!();
}

/// Reporting: render the section it is given. It holds no grid, no scene and no
/// statistics, so it cannot re-derive the census or the agreement verdict.
fn print_census(section: &CensusSection) {
    println!("## Census");
    println!(
        "grid {}x{}x{} at {:?}",
        section.grid_size[0], section.grid_size[1], section.grid_size[2], section.grid_min
    );
    println!("regions {}", section.regions);
    println!(
        "quads {} (opaque {}, cutout {}, translucent {})",
        section.quads, section.opaque_quads, section.cutout_quads, section.translucent_quads
    );
    println!("blocks visited {}", section.blocks_visited);
    println!("unknown blocks {}", section.unknown_blocks);
    println!();
    println!("### wallPages");
    println!("Definition, so the number can be checked rather than assumed:");
    println!("- page: 16 x 16 x 16 blocks, the residency page and the PageGraph key;");
    println!("- face closed: all 256 blocks on that face are opaque full cubes; any");
    println!("  other block, air included, opens it;");
    println!("- wall page: all six faces closed;");
    println!("- denominator: pages holding at least one non-air block, the same");
    println!("  denominator PageGraph::wall_summary uses.");
    println!();
    println!(
        "diagnostic census: {} of {} pages closed on all six faces ({:.4}%)",
        section.walls,
        section.pages,
        100.0 * section.wall_fraction
    );
    println!(
        "opaque blocks {} of {} non-air blocks",
        section.opaque_blocks, section.non_air_blocks
    );
    match section.production {
        Some(production) => {
            println!(
                "production PageGraph::wall_summary: {} of {} pages ({})",
                production.walls,
                production.pages,
                if production.agrees {
                    "agrees with the diagnostic census"
                } else {
                    "DIVERGES from the diagnostic census"
                }
            );
            if !production.agrees {
                println!("  A divergence is reported rather than reconciled: the two");
                println!("  definitions differ, so neither number replaces the other.");
            }
        }
        None => println!("production comparison: unavailable (built without the gpu feature)"),
    }
    println!();
}

/// Predicate sensitivity: the same scene, mesh, camera, grid attribution and
/// granularity under three occluder sets.
///
/// Only the first is the production predicate. The other two are counterfactual
/// probes, and the report says so on every row.
/// One predicate's sensitivity result. This is data, produced once by execution
/// and consumed by both formatters; the `Waterfall` fields are not copied
/// because the summary below is all the section reports.
#[derive(Debug, Clone)]
struct SensitivityRow {
    predicate: &'static str,
    counterfactual: bool,
    occluder_blocks: u64,
    visible_blocks: u64,
    occlusion_dropped: u64,
    submitted: u64,
    conserved: bool,
}

/// Execution: compute the three predicates once.
///
/// Returns the rows and the number of per-predicate computations performed, so a
/// test can assert that the count is three for one run. Comparing outputs alone
/// would not catch two formatters each computing the same numbers.
fn run_sensitivity(
    grid: &blockscope_render::Grid,
    camera: &Camera,
    areas: &blockscope_render::AreaBuckets,
    statistics: &blockscope_mesh::MeshStatistics,
) -> Result<(Vec<SensitivityRow>, usize), String> {
    let mut rows = Vec::with_capacity(blockscope_render::OccluderSet::ALL.len());
    let mut executions = 0usize;
    for set in blockscope_render::OccluderSet::ALL {
        executions += 1;
        let coverage = blockscope_render::Coverage::new_with_occluders(
            grid,
            camera,
            blockscope_render::CoverageOptions::VALIDATED,
            set,
        )?;
        let seen =
            blockscope_render::visibility(grid, &coverage, f64::from(WIDTH), f64::from(HEIGHT));
        let fall = blockscope_render::waterfall(grid, &seen, areas, camera.forward());

        let mut occluder_blocks = 0u64;
        for (_, cell) in grid.iter() {
            if cell.flags & set.mask() != 0 {
                occluder_blocks += 1;
            }
        }
        let visible_blocks = seen.visible.iter().filter(|visible| **visible).count() as u64;
        let occlusion_dropped = fall
            .stages
            .iter()
            .find(|stage| stage.label == "occlusion")
            .map(|stage| stage.quads_dropped)
            .unwrap_or(0);
        let dropped: u64 = fall.stages.iter().map(|stage| stage.quads_dropped).sum();
        let submitted = blockscope_render::waterfall_submitted(&fall);
        let total = blockscope_render::waterfall_total(&fall);

        rows.push(SensitivityRow {
            predicate: set.label(),
            counterfactual: set.is_counterfactual(),
            occluder_blocks,
            visible_blocks,
            occlusion_dropped,
            submitted,
            conserved: dropped + submitted == total && total == statistics.quads,
        });
    }
    Ok((rows, executions))
}

fn sensitivity_to_json(rows: &[SensitivityRow]) -> serde_json::Value {
    serde_json::json!(
        rows.iter()
            .map(|row| serde_json::json!({
                "predicate": row.predicate,
                "counterfactual": row.counterfactual,
                "occluderBlocks": row.occluder_blocks,
                "visibleBlocks": row.visible_blocks,
                "occlusionDropped": row.occlusion_dropped,
                "submittedQuads": row.submitted,
                "conserved": row.conserved,
            }))
            .collect::<Vec<_>>()
    )
}

/// Reporting: render rows it is given. It cannot recompute, because it holds no
/// grid, no scene and no camera.
fn print_sensitivity(
    rows: &[SensitivityRow],
    blocks_visited: u64,
    ladder_rows: &[blockscope_render::LadderRow],
) {
    println!("## Occluder predicate sensitivity");
    println!("These are counterfactual predicate-sensitivity measurements, not claims");
    println!("that all three predicates are valid production occlusion policies. A cutout");
    println!("block has alpha holes and a translucent block is see-through, so the last two");
    println!("can hide geometry a viewer can see. They measure what the conservative");
    println!("predicate gives up; they are not optimisation advice.");
    println!();
    println!("Everything except the occluder set is held fixed: the same scene, mesh,");
    println!("camera, viewport, grid attribution and block granularity.");
    println!();

    let baseline = rows.first().map(|row| row.submitted).unwrap_or(0);
    println!(
        "{:<28} {:>14} {:>12} {:>14} {:>14} {:>10} {:>9}",
        "occluder set",
        "occluder blks",
        "share",
        "visible blks",
        "occlusion drop",
        "submitted",
        "d-sub"
    );
    for row in rows {
        let share = if blocks_visited == 0 {
            0.0
        } else {
            100.0 * row.occluder_blocks as f64 / blocks_visited as f64
        };
        let delta = row.submitted as i64 - baseline as i64;
        println!(
            "{:<28} {:>14} {:>11.2}% {:>14} {:>14} {:>10} {:>+9}",
            format!(
                "{}{}",
                row.predicate,
                if row.counterfactual {
                    " (counterfactual)"
                } else {
                    " (production)"
                }
            ),
            row.occluder_blocks,
            share,
            row.visible_blocks,
            row.occlusion_dropped,
            row.submitted,
            delta
        );
    }
    println!();
    println!("occluder pages: the wallPage census does not depend on the occluder set,");
    println!("because its definition is fixed to opaque full cubes. Reported once in the");
    println!("census section, not repeated per row.");
    println!(
        "conservation per row: {}",
        if rows.iter().all(|row| row.conserved) {
            "ok, dropped plus submitted equals the quad total under every predicate"
        } else {
            "FAIL"
        }
    );
    // The production row must reproduce the ladder's block rung, which is the
    // same computation over the same table and camera. If it does not, one of
    // the two sections used a different scene, camera or attribution.
    if let (Some(first), Some(block_row)) = (
        rows.first(),
        ladder_rows
            .iter()
            .find(|row| row.granularity == Granularity::Block),
    ) {
        let agrees = block_row.visible_units == first.visible_blocks
            && block_row.submitted_quads == first.submitted;
        println!(
            "production row versus the ladder's block rung: {} ({} / {} against {} / {})",
            if agrees { "agrees" } else { "DIVERGES" },
            first.visible_blocks,
            first.submitted,
            block_row.visible_units,
            block_row.submitted_quads
        );
    }
    println!();
}

/// Reporting: render the section it is given. It reads the two figures the
/// execution resolved rather than deriving them, and it holds no grid.
fn print_waterfall(section: &WaterfallSection) {
    println!("## Drop-reason waterfall (block granularity)");
    println!(
        "{:<12} {:>14} {:>14} {:>14} {:>12} {:>12}",
        "stage", "remaining", "dropped", "tris saved", "cum us", "incr us"
    );
    for stage in &section.fall.stages {
        println!(
            "{:<12} {:>14} {:>14} {:>14} {:>12} {:>12}",
            stage.label,
            stage.quads_remaining,
            stage.quads_dropped,
            stage.triangles_saved,
            stage.cumulative_micros,
            stage.incremental_micros
        );
    }
    let total = section.total;
    let submitted = section.submitted;
    println!(
        "submitted {} of {} ({:.2}%)",
        submitted,
        total,
        if total == 0 {
            0.0
        } else {
            100.0 * submitted as f64 / total as f64
        }
    );
    println!(
        "visible-block quads by projected area (before the backface drop): <0.25px {}  <1px {}  >=1px {}",
        section.fall.submitted_by_area[0],
        section.fall.submitted_by_area[1],
        section.fall.submitted_by_area[2]
    );
    println!(
        "visible-block quads by layer (before the backface drop): opaque {} cutout {} translucent {}",
        section.fall.submitted_by_layer[0],
        section.fall.submitted_by_layer[1],
        section.fall.submitted_by_layer[2]
    );
    println!();
}

fn print_ladder(rows: &[blockscope_render::LadderRow]) {
    println!("## Granularity ladder");
    println!(
        "{:<18} {:>10} {:>14} {:>14} {:>12} {:>12} {:>12} {:>14} {:>10} {:>10}",
        "granularity",
        "units",
        "sub quads",
        "sub tris",
        "draws cmp",
        "draws fb",
        "state chg",
        "occupancy B",
        "fits",
        "pred ms"
    );
    for row in rows {
        let predicted = row.submitted_triangles as f64 / TRIANGLES_PER_SECOND * 1000.0;
        println!(
            "{:<18} {:>10} {:>14} {:>14} {:>12} {:>12} {:>12} {:>14} {:>10} {:>10.1}",
            row.granularity.label(),
            row.visible_units,
            row.submitted_quads,
            row.submitted_triangles,
            row.draw_calls_compact,
            row.draw_calls_fallback,
            row.state_changes_compact,
            row.resident_bytes,
            if row.resident_bytes <= WORKING_SET_BYTES {
                "yes"
            } else {
                "no"
            },
            predicted
        );
    }
    println!();
}

fn print_records(report: &blockscope_render::RecordReport, label: &str) {
    println!("## Record classes and bytes");
    println!("classifier: {label}");
    println!("This section answers record class, storage representation, and byte");
    println!("cost on their own terms. It is not a memory amplification figure and it");
    println!("does not reinterpret the ladder's submitted-quad ratios, which are");
    println!("geometric counts.");
    println!();
    println!(
        "{:<12} {:>14} {:>14} {:>14} {:>14}",
        "layer", "compact quads", "fallback quads", "compact B", "fallback B"
    );
    for (index, name) in ["opaque", "cutout", "translucent"].iter().enumerate() {
        let (compact, fallback) = report.by_layer[index];
        println!(
            "{:<12} {:>14} {:>14} {:>14} {:>14}",
            name,
            compact,
            fallback,
            blockscope_render::COMPACT_BYTES * compact,
            blockscope_render::FALLBACK_BYTES * fallback
        );
    }
    println!(
        "{:<12} {:>14} {:>14} {:>14} {:>14}",
        "total",
        report.compact_quads,
        report.fallback_quads,
        blockscope_render::COMPACT_BYTES * report.compact_quads,
        blockscope_render::FALLBACK_BYTES * report.fallback_quads
    );
    println!();
    println!(
        "scene bytes {} (32 per compact-eligible quad plus 92 per fallback quad)",
        report.scene_bytes
    );
    println!(
        "arena fallback quads (opaque plus cutout) {}",
        report.arena_fallback_quads()
    );
    println!(
        "translucent fallback quads (the WBOIT arena, not the opaque one) {}",
        report.translucent_fallback_quads()
    );
    println!();
    println!("submitted quads {} (exact)", report.submitted_quads);
    println!(
        "submitted bytes bracket [{}, {}]",
        report.submitted_bytes_low, report.submitted_bytes_high
    );
    println!("The bracket is not a range of error: Cell carries face groups and record");
    println!("classes as orthogonal counters, so a submitted quad's class cannot be");
    println!("recovered from its face group. The low end is every submitted quad compact");
    println!("and the high end is every submitted quad fallback; the exact figure would");
    println!("need a per-class-per-group counter the 24-byte layout does not hold.");
    println!();
}

fn print_pyramids(pyramids: &[blockscope_render::Pyramid]) {
    println!("## Coarse pyramid");
    println!("Each level is a real coarse Scene meshed by the production mesher, not a");
    println!("scaled copy of the source mesh. The three visual rules are independent");
    println!("strategies; this table does not assume one wins, and the name of a rule is");
    println!("not evidence for it.");
    println!();
    println!("Occluder fraction: numerator = cells where EVERY child exists, is known to");
    println!("the catalogue, and is an opaque full cube; denominator = every cell of the");
    println!("coarse grid. A cell a visual rule rendered as an opaque material is not");
    println!("thereby an occluder.");
    println!();
    println!("Projected pixels: an AABB ESTIMATE, the screen-space bounding box of a");
    println!("cell's eight projected corners, averaged and maximised over cells whose box");
    println!("touches the viewport. The camera is orthographic, so no cell is clipped by a");
    println!("near plane. This is not measured visible coverage.");
    println!();
    println!(
        "{:<16} {:>3} {:>14} {:>14} {:>12} {:>10} {:>10} {:>12} {:>12}",
        "rule", "lvl", "cells", "quads", "occluders", "occ %", "mixed %", "px mean", "px max"
    );
    for pyramid in pyramids {
        for level in &pyramid.levels {
            let occluder_percent = if level.total_cells == 0 {
                0.0
            } else {
                100.0 * level.occluder_cells as f64 / level.total_cells as f64
            };
            let mixed_percent = if level.total_cells == 0 {
                0.0
            } else {
                100.0 * level.mixed_cells as f64 / level.total_cells as f64
            };
            println!(
                "{:<16} {:>3} {:>14} {:>14} {:>12} {:>9.2}% {:>9.2}% {:>12.1} {:>12.1}",
                pyramid.rule.label(),
                level.cell_blocks,
                level.total_cells,
                level.statistics.quads,
                level.occluder_cells,
                occluder_percent,
                mixed_percent,
                level.projected_pixels_mean,
                level.projected_pixels_max,
            );
        }
    }
    println!();
}

/// Production parity: how far the diagnostic's own decisions can be trusted.
///
/// TP / FP / TN / FN, the raw decision difference, the per-layer split and the
/// one-directional rule are all printed. A bare accuracy is not: with classes
/// this imbalanced it would look good while hiding the false positives that
/// matter.
/// Reporting: render the section it is given. It holds no grid, no scene, no
/// camera and no render options, so it cannot run a comparison, build a zoom
/// camera or re-derive the reporting-path cross-check.
#[cfg(feature = "gpu")]
fn print_parity(section: &ParitySection) {
    println!("## Production parity");
    println!("Each classifier is compared decision by decision against production.");
    println!("Positive means the diagnostic's target decision, not a universal");
    println!("\"visible\": a false positive is always the diagnostic being more");
    println!("optimistic than production, which is the direction that costs accuracy.");
    println!();

    print_parity_row(&section.record);
    println!("The row above audits the diagnostic's own approximation as an independent");
    println!("classifier. That is a different question from which implementation produced");
    println!("the byte rows in this report:");
    println!(
        "  report byte rows were built by: {}",
        if section.reporting_uses_production {
            "production compact::qualify"
        } else {
            "the approximation"
        }
    );
    println!("  count-level cross-check, NOT a per-quad identity proof: the compact-quad count");
    println!(
        "  the report used is {} and production's compact count is {} -> {}",
        section.report_compact_quads,
        section.production_compact_quads,
        if section.reporting_uses_production {
            "consistent with the same implementation"
        } else {
            "INCONSISTENT, the paths differ"
        }
    );
    println!("  Equal counts would not catch two different quad sets of equal size, so this");
    println!("  checks the reporting path rather than proving the two are identical.");
    if section.reporting_uses_production {
        println!("  With GPU enabled, record-class reporting delegates to the production");
        println!("  compact::qualify implementation. The independent approximation audit");
        println!("  still reports {} false positives.", section.record.fp);
        println!("  An independent parity proof for the reporting path is not applicable:");
        println!("  it is the same code, so a comparison would be against itself.");
    } else {
        println!("  WARNING: the report used the approximation, so its byte rows inherit");
        println!("  the {} false positives above.", section.record.fp);
    }
    println!();

    print_parity_row(&section.face);

    println!(
        "visibility is compared at zoom {}: on the auto-fit report camera",
        section.visibility_zoom
    );
    println!("production's graph keeps every frustum page, which would make the");
    println!("comparison vacuous.");
    print_parity_row(&section.visibility);
    println!("Production page visibility and diagnostic block visibility operate at");
    println!("different granularities. Their decisions are not expected to form a subset");
    println!("relationship. The reported confusion matrix describes observed disagreement,");
    println!("not classifier correctness.");
    println!("This is not evidence that the diagnostic is more accurate than production's");
    println!("graph. It says only that the two ask different questions, so the row is");
    println!("reported and not used as a parity gate.");
    println!();

    println!("### Classifier branches");
    println!("A synthetic scene proves behaviour, not just input coverage: each block");
    println!("is classified and meshed alone, and the layer its quads land in is checked.");
    println!();
    println!(
        "{:<24} {:>8} {:>8} {:>10} {:>10} {:>8} {:>7}",
        "block", "occlude", "expect", "layer", "expect", "quads", "ok"
    );
    for probe in &section.probes {
        println!(
            "{:<24} {:>8} {:>8} {:>10} {:>10} {:>8} {:>7}",
            probe.block,
            probe.opaque,
            probe.expected_opaque,
            probe.layer,
            probe.expected_layer,
            probe.quads,
            if probe.ok { "ok" } else { "FAIL" }
        );
    }
    println!();
}

#[cfg(feature = "gpu")]
fn print_parity_row(parity: &blockscope_render::ClassifierParity) {
    use blockscope_render::ParityStatus;
    println!("{} — positive: {}", parity.classifier, parity.positive);
    match parity.status {
        ParityStatus::Holds => println!("  rule: {} -> {}", parity.rule, parity.status.label()),
        ParityStatus::Violated => println!(
            "  rule: {} -> {} (comparable, and the rule failed on this data)",
            parity.rule,
            parity.status.label()
        ),
        ParityStatus::NotComparable(reason) => {
            println!("  rule: {} -> {reason}", parity.rule);
            println!("  this row is not a parity gate");
        }
    }
    println!("  decisions {}", parity.decisions);
    println!(
        "  TP {}  FP {}  TN {}  FN {}  raw differences {}",
        parity.tp, parity.fp, parity.tn, parity.false_negatives, parity.raw_differences
    );
    if let Some(by_layer) = parity.by_layer {
        for (index, name) in ["opaque", "cutout", "translucent"].iter().enumerate() {
            let (tp, fp, tn, fneg) = by_layer[index];
            println!("  {name:<12} TP {tp:>10}  FP {fp:>8}  TN {tn:>10}  FN {fneg:>8}");
        }
    }
    println!();
}

fn print_depth(
    distribution: &blockscope_render::DepthDistribution,
    world: &blockscope_render::DepthDistribution,
) {
    println!("## Depth distribution (camera space)");
    println!("Camera-space depth is `(p - c) . f`, the mean over each block's eight");
    println!("corners, from the nearest block to the farthest. This is the axis the");
    println!("camera actually sees along; world X is not that axis at yaw 45.");
    println!("Three sequences, each answering a different question:");
    println!("- attributed: every quad placed in the bin, which is where the geometry sits");
    println!("- visible: quads in drawn blocks, which is what survives viewport and occlusion");
    println!("- submitted: quads in non-empty face groups passing face_visible");
    println!();
    print_depth_bins(distribution);

    let axis = ["x", "y", "z"][world.axis];
    println!("## World-axis distribution (scene histogram, not visibility)");
    println!("World {axis} coordinates. Kept for comparison; it answers where the");
    println!("geometry sits along a world axis, not how far it reaches along the view.");
    println!();
    print_depth_bins(world);
}

fn print_depth_bins(distribution: &blockscope_render::DepthDistribution) {
    println!(
        "{:<24} {:>14} {:>14} {:>14}",
        "range", "attributed", "visible", "submitted"
    );
    for bin in &distribution.bins {
        println!(
            "{:<24} {:>14} {:>14} {:>14}",
            format!("[{:.2}, {:.2})", bin.lo, bin.hi),
            bin.attributed,
            bin.visible,
            bin.submitted
        );
    }
    let (attributed, visible, submitted) = distribution.totals();
    println!(
        "{:<24} {:>14} {:>14} {:>14}",
        "total", attributed, visible, submitted
    );
    println!();
}

fn print_waste(waste: &blockscope_render::PageWaste) {
    println!("## Per-page waste");
    println!("Three independent quantities, never one waste rate:");
    println!("- allocation capacity: bytes the arena charges, size-class rounding included");
    println!("- actual occupancy: record bytes, 32 per compact and 92 per fallback quad");
    println!("- unsubmitted quads: what culling removes. Counted in quads because Cell");
    println!("  carries face groups and record classes as orthogonal counters, so a");
    println!("  byte figure would have to assume a split.");
    println!();
    println!("pages {}  drawn pages {}", waste.pages, waste.drawn_pages);
    println!(
        "Population of the percentiles: pages with at least one drawn block ({} of {}).",
        waste.drawn_pages, waste.pages
    );
    println!("Pages with no drawn block count as pages but are excluded from the");
    println!("drawn-fraction and per-drawn-block percentiles. The sparse count uses");
    println!("every page's own block count, so a boundary page is not measured against");
    println!("a nominal 4096.");
    println!(
        "sparse pages (under 1% drawn) {} submitting {} quads",
        waste.sparse_pages, waste.sparse_pages_submitted
    );
    println!(
        "oversize pages (no size class fits) {}",
        waste.oversize_pages
    );
    println!();
    println!(
        "{:<24} {:>14} {:>14} {:>14} {:>14} {:>16}",
        "quantity", "p10", "p50", "p90", "max", "total"
    );
    spread_row("capacity bytes", &waste.capacity);
    spread_row("occupancy bytes", &waste.occupancy);
    spread_row("unsubmitted quads", &waste.unsubmitted_quads);
    spread_row("drawn fraction ppm", &waste.drawn_fraction_ppm);
    spread_row("submitted/drawn block", &waste.submitted_per_drawn_block);
    println!(
        "rounding slack (capacity minus occupancy) {} bytes",
        waste.rounding_slack
    );
    println!("The slack is what fixed size classes cost on this page mix. It is not");
    println!("reclaimable physical memory and not a GPU saving: reducing it needs a");
    println!("different allocator or smaller record classes, not a different camera.");
    println!();
}

fn spread_row(label: &str, spread: &blockscope_render::Spread) {
    println!(
        "{:<24} {:>14} {:>14} {:>14} {:>14} {:>16}",
        label, spread.p10, spread.p50, spread.p90, spread.max, spread.total
    );
}

/// Reporting: render verdicts it was given. Its only parameter is the structured
/// result, and nothing reachable from that value owns or borrows a grid, a
/// scene, a camera, a mesh or an attribution input, so it cannot recompute a
/// check it prints.
fn print_checks(checks: &Checks) {
    println!("## Conservation and consistency");
    for row in &checks.rows {
        report(row.label, row.ok, &row.detail);
    }
}

fn report(label: &str, ok: bool, detail: &str) {
    println!("{} {label}: {detail}", if ok { "ok  " } else { "FAIL" });
}

#[cfg(test)]
mod tests {
    use super::{
        Camera, CensusSection, CheckRow, Checks, Config, Coverage, CoverageOptions, Outcome,
        ProductionCensus, RenderOptions, Scene, exit_code, ladder, ladder_to_json,
        not_yet_structured, parity_outcome, print_census, print_checks, run_census, run_checks,
        run_sensitivity, run_waterfall, scoped, sensitivity_to_json, waterfall_to_json,
    };
    use serde_json::json;

    #[test]
    fn a_produced_report_exits_zero() {
        assert_eq!(exit_code(Ok(())), 0);
    }

    #[test]
    fn any_failure_exits_one() {
        assert_eq!(exit_code(Err("a failure".to_string())), 1);
    }

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn a_path_alone_requests_every_section_at_the_default_cap() {
        let config = Config::parse(&args(&["scene.litematic"])).expect("parses");
        assert_eq!(config.file, "scene.litematic");
        assert!(config.sections.is_none(), "no filter means every section");
        assert_eq!(config.max_cells, blockscope_render::DEFAULT_MAX_CELLS);
        assert!(config.wants("census"));
        assert!(config.wants("parity"));
    }

    #[test]
    fn a_section_list_restricts_the_scope_and_nothing_else() {
        let config = Config::parse(&args(&["scene.litematic", "--section", "census,waste"]))
            .expect("parses");
        assert!(config.wants("census"));
        assert!(config.wants("waste"));
        assert!(!config.wants("ladder"));
        assert!(!config.wants("parity"));
        // The cap and the path are untouched by the filter.
        assert_eq!(config.file, "scene.litematic");
        assert_eq!(config.max_cells, blockscope_render::DEFAULT_MAX_CELLS);
    }

    #[test]
    fn an_unknown_section_names_the_alternatives() {
        let error = Config::parse(&args(&["s", "--section", "nope"])).expect_err("refused");
        assert!(error.contains("unknown section"), "{error}");
        assert!(
            error.contains("census"),
            "the error must list what is valid"
        );
    }

    #[test]
    fn a_missing_path_is_refused_with_a_usage_line() {
        let error = Config::parse(&args(&["--section", "census"])).expect_err("refused");
        assert!(error.contains("usage"), "{error}");
    }

    #[test]
    fn a_second_path_and_an_unknown_flag_are_refused() {
        assert!(Config::parse(&args(&["a", "b"])).is_err());
        assert!(Config::parse(&args(&["a", "--wat"])).is_err());
        assert!(Config::parse(&args(&["a", "--max-cells"])).is_err());
        assert!(Config::parse(&args(&["a", "--max-cells", "0"])).is_err());
        assert!(Config::parse(&args(&["a", "--max-cells", "nope"])).is_err());
    }

    #[test]
    fn the_cap_is_taken_from_the_flag() {
        let config = Config::parse(&args(&["s", "--max-cells", "4096"])).expect("parses");
        assert_eq!(config.max_cells, 4096);
    }

    #[test]
    fn json_mode_is_a_flag_and_does_not_change_the_scope() {
        let config = Config::parse(&args(&["s", "--json"])).expect("parses");
        assert!(config.json);
        assert!(config.sections.is_none(), "json must not imply a filter");
        assert_eq!(config.max_cells, blockscope_render::DEFAULT_MAX_CELLS);
    }

    #[test]
    fn a_zero_result_and_an_unrun_section_are_different_states() {
        let measured_zero = Outcome::Measured(0u64);
        let not_run: Outcome<u64> = Outcome::NotRun;
        let not_applicable: Outcome<u64> = Outcome::NotApplicable("no client jar");
        let skipped: Outcome<u64> = Outcome::Skipped("section filter");

        let zero = measured_zero.to_json(|value| json!({ "count": value }));
        assert_eq!(zero["status"], "measured");
        assert_eq!(zero["value"]["count"], 0);

        // The other three carry no value at all, which is what makes `0`
        // unambiguous.
        for outcome in [&not_run, &not_applicable, &skipped] {
            let json = outcome.to_json(|value| json!({ "count": value }));
            assert!(
                json.get("value").is_none(),
                "a non-measured outcome must not carry a value"
            );
        }
        assert_eq!(
            not_run.to_json(|value| json!({ "count": value }))["status"],
            "not-run"
        );
        assert_eq!(
            not_applicable.to_json(|value| json!({ "count": value }))["reason"],
            "no client jar"
        );
        assert_eq!(
            skipped.to_json(|value| json!({ "count": value }))["status"],
            "skipped"
        );
    }

    /// One stone block, so the census and the sensitivity rows are cheap and known.
    fn one_block_scene() -> Scene {
        use blockscope_scene::{BlockStateKey, PackedIndices, Region, SceneMetadata};
        let palette = vec![BlockStateKey::simple("minecraft:stone")];
        let bits = PackedIndices::bits_for_palette(1);
        let states = PackedIndices::from_values(bits, &[0]).expect("one index fits");
        let region = Region {
            name: "t".to_string(),
            origin: [0, 0, 0],
            size: [1, 1, 1],
            data_version: 3700,
            palette,
            states,
            block_entities: Vec::new(),
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        };
        Scene::new(
            SceneMetadata {
                litematic_version: 7,
                minecraft_data_version: 3700,
                ..Default::default()
            },
            vec![region],
            Vec::new(),
        )
        .expect("scene builds")
    }

    fn one_block() -> (
        blockscope_render::Grid,
        Camera,
        blockscope_render::AreaBuckets,
        blockscope_mesh::MeshStatistics,
    ) {
        let scene = one_block_scene();
        let mut grid = blockscope_render::Grid::new(&scene).expect("grid builds");
        let statistics = blockscope_render::attribute(&mut grid, &scene, 1).expect("attributes");
        let options = RenderOptions {
            width: 1280,
            height: 720,
            yaw: 45.0,
            elevation: 30.0,
            supersample: 1,
            ..Default::default()
        };
        let camera = Camera::new(&scene.bounds, &options).expect("camera builds");
        let areas =
            blockscope_render::attribute_areas(&grid, &scene, &camera, 1).expect("areas run");
        (grid, camera, areas, statistics)
    }

    /// The one-block scene plus its visibility pass, so the migrated sections can
    /// be computed without a file.
    fn one_block_inputs() -> (
        blockscope_render::Grid,
        Camera,
        blockscope_render::AreaBuckets,
        blockscope_mesh::MeshStatistics,
        blockscope_render::Visibility,
    ) {
        let (grid, camera, areas, statistics) = one_block();
        let coverage =
            Coverage::new(&grid, &camera, CoverageOptions::VALIDATED).expect("coverage builds");
        let seen = blockscope_render::visibility(&grid, &coverage, 1280.0, 720.0);
        (grid, camera, areas, statistics, seen)
    }

    #[test]
    fn the_waterfall_section_owns_the_figures_both_formatters_read() {
        let (grid, camera, areas, _statistics, seen) = one_block_inputs();
        let section = run_waterfall(&grid, &seen, &areas, camera.forward());
        // The two figures are stored by execution, not derived by a reader.
        assert_eq!(section.total, section.fall.stages[0].quads_remaining);
        assert_eq!(
            section.submitted,
            section.fall.stages[section.fall.stages.len() - 1].quads_remaining
        );

        let json = waterfall_to_json(&section);
        assert_eq!(json["totalQuads"], section.total);
        assert_eq!(json["submittedQuads"], section.submitted);
        let stages = json["stages"].as_array().expect("an array of stages");
        assert_eq!(stages.len(), section.fall.stages.len());
        for (value, stage) in stages.iter().zip(&section.fall.stages) {
            assert_eq!(value["stage"], stage.label);
            assert_eq!(value["quadsRemaining"], stage.quads_remaining);
            assert_eq!(value["quadsDropped"], stage.quads_dropped);
            assert_eq!(value["trianglesSaved"], stage.triangles_saved);
            assert_eq!(value["cumulativeMicros"], stage.cumulative_micros);
            assert_eq!(value["incrementalMicros"], stage.incremental_micros);
        }
        for (name, index) in [
            ("belowQuarterPixel", 0),
            ("belowOnePixel", 1),
            ("atOrAboveOnePixel", 2),
        ] {
            assert_eq!(
                json["submittedByArea"][name],
                section.fall.submitted_by_area[index]
            );
        }
        for (name, index) in [("opaque", 0), ("cutout", 1), ("translucent", 2)] {
            assert_eq!(
                json["submittedByLayer"][name],
                section.fall.submitted_by_layer[index]
            );
        }
    }

    #[test]
    fn the_ladder_json_keeps_every_field_of_every_row() {
        let (grid, camera, _areas, _statistics, seen) = one_block_inputs();
        let rows = ladder(&grid, &seen, camera.forward());
        let json = ladder_to_json(&rows);
        let array = json.as_array().expect("an array of rungs");
        assert_eq!(array.len(), rows.len());
        assert_eq!(array.len(), 5, "one rung per granularity, in a fixed order");
        for (value, row) in array.iter().zip(&rows) {
            assert_eq!(value["granularity"], row.granularity.label());
            assert_eq!(value["visibleUnits"], row.visible_units);
            assert_eq!(value["submittedQuads"], row.submitted_quads);
            assert_eq!(value["submittedTriangles"], row.submitted_triangles);
            assert_eq!(value["drawCallsCompact"], row.draw_calls_compact);
            assert_eq!(value["drawCallsFallback"], row.draw_calls_fallback);
            assert_eq!(value["stateChangesCompact"], row.state_changes_compact);
            assert_eq!(value["residentBytes"], row.resident_bytes);
            assert_eq!(value["cullingMicros"], row.culling_micros);
        }
        assert_eq!(array[0]["granularity"], "region 256x64x256");
        assert_eq!(array[4]["granularity"], "block 1^3");
    }

    #[test]
    fn the_checks_are_decided_in_execution_over_the_one_block_scene() {
        let (grid, camera, areas, statistics, seen) = one_block_inputs();
        let section = run_waterfall(&grid, &seen, &areas, camera.forward());
        let rows = ladder(&grid, &seen, camera.forward());
        #[cfg(feature = "gpu")]
        let classes = blockscope_render::RecordClasses::Production(RenderOptions {
            width: 1280,
            height: 720,
            yaw: 45.0,
            elevation: 30.0,
            supersample: 1,
            ..Default::default()
        });
        #[cfg(not(feature = "gpu"))]
        let classes = blockscope_render::RecordClasses::Approximate;
        let records = blockscope_render::record_report(
            &grid,
            &seen,
            camera.forward(),
            classes.is_production(),
        );
        let waste = blockscope_render::page_waste(&grid, &seen, camera.forward());
        let memory =
            blockscope_render::MemoryReport::new(blockscope_render::DEFAULT_MAX_CELLS, Vec::new());
        let checks = run_checks(&section, &rows, &statistics, &records, &waste, &memory);
        assert_eq!(
            checks.rows.len(),
            6,
            "six checks, and no budget row because this run recorded no checkpoint"
        );
        assert!(
            checks.rows.iter().all(|row| row.ok),
            "every check must hold on the one-block scene: {:?}",
            checks.rows
        );
        print_checks(&checks);
    }

    #[test]
    fn the_census_json_keeps_every_field_of_the_section() {
        let (grid, _camera, _areas, statistics, _seen) = one_block_inputs();
        let scene = one_block_scene();
        let section = run_census(&grid, &scene, &statistics);
        let json = section.to_json();
        assert_eq!(json["grid"]["min"], json!(section.grid_min));
        assert_eq!(json["grid"]["size"], json!(section.grid_size));
        assert_eq!(json["regions"], section.regions);
        assert_eq!(json["quads"], section.quads);
        assert_eq!(json["opaqueQuads"], section.opaque_quads);
        assert_eq!(json["cutoutQuads"], section.cutout_quads);
        assert_eq!(json["translucentQuads"], section.translucent_quads);
        assert_eq!(json["blocksVisited"], section.blocks_visited);
        assert_eq!(json["unknownBlocks"], section.unknown_blocks);
        assert_eq!(json["pages"], section.pages);
        assert_eq!(json["walls"], section.walls);
        assert_eq!(json["wallFraction"], section.wall_fraction);
        assert_eq!(json["opaqueBlocks"], section.opaque_blocks);
        assert_eq!(json["nonAirBlocks"], section.non_air_blocks);
        match section.production {
            Some(production) => {
                assert_eq!(json["production"]["pages"], production.pages);
                assert_eq!(json["production"]["walls"], production.walls);
                assert_eq!(json["production"]["agrees"], production.agrees);
            }
            None => assert_eq!(json["production"]["status"], "unavailable"),
        }

        // A lone stone block: one cell, one region, six quads, one page.
        assert_eq!(section.grid_size, [1, 1, 1]);
        assert_eq!(section.regions, 1);
        assert_eq!(section.quads, 6);
        assert_eq!(section.blocks_visited, 1);
        assert_eq!(section.pages, 1);
        assert_eq!(section.opaque_blocks, 1);
        assert_eq!(section.non_air_blocks, 1);
        // The diagnostic counts this page as a wall page, and the reason is a
        // definitional edge rather than an accident of this test: `wall_census`
        // opens a page face only for a non-opaque cell the grid holds, and this
        // scene's grid holds exactly one opaque cell, so no face is ever opened.
        // A page the scene covers only partly can therefore be counted closed
        // even though "all 256 blocks on that face" do not exist. On `000001`
        // the edge does not arise (0 of 2,744 walls). It is pinned here and
        // reported rather than assumed away; under the gpu feature production's
        // own `PageGraph::wall_summary` reports the same 1 of 1 on this scene,
        // so the two implementations share the treatment instead of diverging.
        assert_eq!(section.walls, 1);
        if cfg!(feature = "gpu") {
            assert!(
                section.production.is_some(),
                "the gpu build reaches production's own census"
            );
        } else {
            assert!(section.production.is_none());
        }
    }

    #[test]
    fn print_census_takes_only_the_structured_result() {
        // The review criterion is the signature: this compiles with a value built
        // from nothing but numbers, so the printer holds no grid, no scene and no
        // statistics, and cannot recompute the census or the agreement verdict.
        print_census(&CensusSection {
            grid_min: [0, 0, 0],
            grid_size: [1, 1, 1],
            regions: 1,
            quads: 6,
            opaque_quads: 6,
            cutout_quads: 0,
            translucent_quads: 0,
            blocks_visited: 1,
            unknown_blocks: 0,
            pages: 1,
            walls: 0,
            wall_fraction: 0.0,
            opaque_blocks: 1,
            non_air_blocks: 1,
            production: Some(ProductionCensus {
                pages: 1,
                walls: 0,
                agrees: true,
            }),
        });
    }

    #[test]
    fn a_section_without_a_structured_path_is_not_run_and_carries_no_value() {
        // `not-run` is its own state: nothing decided to skip these sections, they
        // simply have no structured execution yet.
        let json = not_yet_structured();
        assert_eq!(json["status"], "not-run");
        assert!(json.get("value").is_none());
    }

    /// The one-block scene with the record report parity reads, under whichever
    /// classifier this build reaches.
    fn one_block_records() -> (
        blockscope_render::Grid,
        Scene,
        RenderOptions,
        blockscope_render::RecordReport,
    ) {
        let (grid, camera, _areas, _statistics, seen) = one_block_inputs();
        let scene = one_block_scene();
        let options = RenderOptions {
            width: 1280,
            height: 720,
            yaw: 45.0,
            elevation: 30.0,
            supersample: 1,
            ..Default::default()
        };
        #[cfg(feature = "gpu")]
        let classes = blockscope_render::RecordClasses::Production(options.clone());
        #[cfg(not(feature = "gpu"))]
        let classes = blockscope_render::RecordClasses::Approximate;
        let records = blockscope_render::record_report(
            &grid,
            &seen,
            camera.forward(),
            classes.is_production(),
        );
        (grid, scene, options, records)
    }

    #[test]
    #[cfg(not(feature = "gpu"))]
    fn parity_is_not_applicable_without_the_gpu_feature_whatever_the_filter_says() {
        let (grid, scene, options, records) = one_block_records();
        // Including the filter that excludes parity: without production's
        // classifiers the section does not apply, which is neither a skip nor an
        // unrun section.
        for arguments in [
            vec!["s"],
            vec!["s", "--section", "parity"],
            vec!["s", "--section", "census"],
        ] {
            let config = Config::parse(&args(&arguments)).expect("parses");
            match parity_outcome(&config, &grid, &scene, &options, &records, 1)
                .expect("nothing is computed")
            {
                Outcome::NotApplicable(reason) => {
                    assert_eq!(reason, "requires the gpu feature");
                }
                other => panic!("expected not-applicable, got {other:?}"),
            }
        }
    }

    #[test]
    #[cfg(feature = "gpu")]
    fn an_excluded_parity_section_is_skipped_and_never_reported_as_not_run() {
        let (grid, scene, options, records) = one_block_records();
        let excluded = Config::parse(&args(&["s", "--section", "census"])).expect("parses");
        match parity_outcome(&excluded, &grid, &scene, &options, &records, 1)
            .expect("nothing is computed")
        {
            Outcome::Skipped(reason) => assert_eq!(reason, "excluded by --section"),
            other => panic!("expected skipped, got {other:?}"),
        }
        // In scope it is measured, so the three states stay distinct.
        let in_scope = Config::parse(&args(&["s"])).expect("parses");
        assert!(matches!(
            parity_outcome(&in_scope, &grid, &scene, &options, &records, 1).expect("parity runs"),
            Outcome::Measured(_)
        ));
    }

    #[test]
    #[cfg(feature = "gpu")]
    fn the_parity_section_preserves_the_not_comparable_row() {
        use super::{parity_to_json, print_parity, run_parity};
        let (grid, scene, options, records) = one_block_records();
        let section = run_parity(&grid, &scene, &options, &records, 1).expect("parity runs");

        // A not-comparable row stays not comparable: it is neither a pass nor a
        // failure, and it is not a not-applicable section.
        assert!(matches!(
            section.visibility.status,
            blockscope_render::ParityStatus::NotComparable(_)
        ));
        assert!(!section.visibility.status.is_gate());

        let json = parity_to_json(&section);
        assert_eq!(json["rows"]["visibility"]["verdict"], "not-comparable");
        assert_eq!(json["rows"]["visibility"]["isGate"], false);
        assert!(json["rows"]["visibility"]["verdictReason"].is_string());
        // The comparable rows keep their own classification, whatever it is.
        for key in ["recordClass", "faceGroup"] {
            let verdict = json["rows"][key]["verdict"]
                .as_str()
                .expect("a verdict string");
            assert!(
                verdict == "holds" || verdict == "violated",
                "{key} verdict was {verdict}"
            );
        }
        assert_eq!(json["visibilityZoom"], 4.0);
        assert_eq!(
            json["branchProbes"].as_array().expect("probes").len(),
            section.probes.len()
        );
        assert_eq!(
            json["reportingPath"]["reportCompactQuads"],
            section.report_compact_quads
        );
        // The count cross-check is not a proof, and the independent proof does not
        // apply when the report itself classified with production `qualify`.
        match &section.independent_proof {
            Outcome::NotApplicable(reason) => assert!(reason.contains("against itself")),
            other => panic!("expected not-applicable, got {other:?}"),
        }
        // The printer's whole input is this value: no grid, no scene, no camera,
        // no render options, and nothing to recompute with.
        print_parity(&section);
    }

    #[test]
    fn an_excluded_section_is_skipped_in_json_and_keeps_no_value() {
        let measured: Outcome<u64> = Outcome::Measured(7);
        let in_scope = scoped(true, &measured, |value| json!({ "count": value }));
        assert_eq!(in_scope["status"], "measured");
        assert_eq!(in_scope["value"]["count"], 7);

        // Excluded by the filter: reported as skipped, and carrying no value, so
        // a consumer cannot read a number the run did not report.
        let excluded = scoped(false, &measured, |value| json!({ "count": value }));
        assert_eq!(excluded["status"], "skipped");
        assert_eq!(excluded["reason"], "excluded by --section");
        assert!(excluded.get("value").is_none());
    }

    #[test]
    fn print_checks_takes_only_the_structured_result() {
        // The review criterion is the signature itself: this call compiles with a
        // value built from nothing but verdicts and strings, so nothing reachable
        // from the printer's parameters owns or borrows a grid, a scene, a
        // camera, a mesh or an attribution input.
        print_checks(&Checks {
            rows: vec![CheckRow {
                label: "a verdict the printer was given",
                ok: true,
                detail: "1 against 1".to_string(),
            }],
        });
    }

    #[test]
    fn sensitivity_runs_each_predicate_exactly_once() {
        let (grid, camera, areas, statistics) = one_block();
        let (rows, executions) =
            run_sensitivity(&grid, &camera, &areas, &statistics).expect("sensitivity runs");
        assert_eq!(
            executions, 3,
            "one execution per predicate, not one per reader"
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(executions, rows.len());
        assert!(
            rows.iter().all(|row| row.conserved),
            "every predicate must conserve the quad total"
        );
        // Fixed order, so a consumer can rely on index 0 being production.
        assert_eq!(rows[0].predicate, "opaque");
        assert!(!rows[0].counterfactual);
        assert!(rows[1].counterfactual);
        assert!(rows[2].counterfactual);
    }

    #[test]
    fn the_sensitivity_json_keeps_every_field_of_every_row() {
        let (grid, camera, areas, statistics) = one_block();
        let (rows, _) =
            run_sensitivity(&grid, &camera, &areas, &statistics).expect("sensitivity runs");
        let json = sensitivity_to_json(&rows);
        let array = json.as_array().expect("an array of rows");
        assert_eq!(array.len(), rows.len());
        for (value, row) in array.iter().zip(&rows) {
            assert_eq!(value["predicate"], row.predicate);
            assert_eq!(value["counterfactual"], row.counterfactual);
            assert_eq!(value["occluderBlocks"], row.occluder_blocks);
            assert_eq!(value["visibleBlocks"], row.visible_blocks);
            assert_eq!(value["occlusionDropped"], row.occlusion_dropped);
            assert_eq!(value["submittedQuads"], row.submitted);
            assert_eq!(value["conserved"], row.conserved);
        }
        // A lone stone block under this diagonal camera: one occluder under
        // every predicate, one visible block, and three submitted quads because
        // the 45/30 view turns three of the six face groups toward the camera.
        // (The axis-aligned unit test submits one; the two baselines protect
        // different things and must not share an expectation.)
        for value in array {
            assert_eq!(value["occluderBlocks"], 1);
            assert_eq!(value["visibleBlocks"], 1);
            assert_eq!(value["submittedQuads"], 3);
        }
    }
}
