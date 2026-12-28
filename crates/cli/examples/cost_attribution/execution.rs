use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
use blockscope_render::{Camera, Granularity, waterfall, waterfall_submitted, waterfall_total};
use blockscope_scene::Scene;

use super::config::{HEIGHT, WIDTH};
use super::model::{
    CensusSection, CheckRow, Checks, ProductionCensus, SensitivityRow, WaterfallSection,
};

/// Execution: the census, computed once. Nothing else in the report reads it, so
/// `--section` may skip this computation without changing another section.
pub(super) fn run_census(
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
pub(super) fn run_waterfall(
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
pub(super) fn run_checks(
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

/// One observation of the diagnostic's own containers and the process.
pub(super) fn checkpoint(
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

pub(super) fn load(path: &str) -> Result<Scene, String> {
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

/// Execution: compute the three predicates once.
///
/// Returns the rows and the number of per-predicate computations performed, so a
/// test can assert that the count is three for one run. Comparing outputs alone
/// would not catch two formatters each computing the same numbers.
pub(super) fn run_sensitivity(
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
