//! Aggregation over the attribution tables: the granularity ladder and the
//! drop-reason waterfall.
//!
//! Every number here comes from one [`Cell`] table and one visibility pass. No
//! rung re-derives geometry, so the five granularities cannot disagree about
//! how many quads exist, and the block rung of the ladder and the waterfall's
//! submitted count are the same quantity computed two ways.

use super::attribution::{AreaBuckets, Cell, FACE_GROUP_COUNT, face_visible};
use super::coverage::Coverage;
use super::grid::Grid;
use blockscope_mesh::{MeshStatistics, RenderLayer};
use std::collections::HashMap;

/// Draw granularity of one ladder rung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Granularity {
    /// The production `REGION_BLOCKS = [256, 64, 256]` from `frame.rs`.
    Region,
    /// The 16^3 page the residency session draws.
    Page,
    Cell8,
    Cell4,
    Block,
}

impl Granularity {
    pub const ALL: [Self; 5] = [
        Self::Region,
        Self::Page,
        Self::Cell8,
        Self::Cell4,
        Self::Block,
    ];

    /// Block extent of one unit, per axis.
    pub fn extent(self) -> [i64; 3] {
        match self {
            Self::Region => [256, 64, 256],
            Self::Page => [16, 16, 16],
            Self::Cell8 => [8, 8, 8],
            Self::Cell4 => [4, 4, 4],
            Self::Block => [1, 1, 1],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Region => "region 256x64x256",
            Self::Page => "page 16^3",
            Self::Cell8 => "cell 8^3",
            Self::Cell4 => "cell 4^3",
            Self::Block => "block 1^3",
        }
    }

    fn unit_of(self, block: [i64; 3]) -> [i64; 3] {
        let extent = self.extent();
        [
            block[0].div_euclid(extent[0]),
            block[1].div_euclid(extent[1]),
            block[2].div_euclid(extent[2]),
        ]
    }
}

/// Per-block visibility for one camera, in `Grid::iter` order.
pub struct Visibility {
    /// The block's projected box intersects the viewport.
    pub in_frustum: Vec<bool>,
    /// In the viewport and not hidden by an occluder.
    pub visible: Vec<bool>,
    /// Microseconds spent on the viewport test.
    pub frustum_micros: u64,
    /// Microseconds spent on the occlusion test.
    pub occlusion_micros: u64,
}

impl Visibility {
    /// Logical capacity of the two bit vectors. `Vec<bool>` stores bits, so its
    /// capacity is a bit count.
    pub fn logical_bytes(&self) -> u64 {
        crate::visibility::memory::logical_bits_bytes(self.in_frustum.capacity())
            + crate::visibility::memory::logical_bits_bytes(self.visible.capacity())
    }
}

/// Classify every block. Two passes, so the two stages are timed separately and
/// the occlusion pass only visits blocks the viewport kept.
pub fn visibility(grid: &Grid, coverage: &Coverage, width: f64, height: f64) -> Visibility {
    let count = grid.cell_count();
    let mut in_frustum = vec![false; count];
    let mut visible = vec![false; count];

    let started = std::time::Instant::now();
    for (index, (position, _)) in grid.iter().enumerate() {
        in_frustum[index] = coverage.in_frustum(position, width, height);
    }
    let frustum_micros = started.elapsed().as_micros() as u64;

    let started = std::time::Instant::now();
    for (index, (position, _)) in grid.iter().enumerate() {
        if in_frustum[index] {
            visible[index] = !coverage.hidden(position);
        }
    }
    let occlusion_micros = started.elapsed().as_micros() as u64;

    Visibility {
        in_frustum,
        visible,
        frustum_micros,
        occlusion_micros,
    }
}

/// One rung of the granularity ladder.
#[derive(Debug, Clone, Copy)]
pub struct LadderRow {
    pub granularity: Granularity,
    /// Units with at least one visible block.
    pub visible_units: u64,
    /// Quads in non-empty face groups that survive `face_visible`, which is what
    /// `residency::draw_frame` counts as `visible_quads`.
    pub submitted_quads: u64,
    /// Twice the submitted quads.
    pub submitted_triangles: u64,
    /// One draw per kept unit per non-empty visible group, over the six compact
    /// groups `draw_compact_pages` walks.
    pub draw_calls_compact: u64,
    /// The same over the seven groups `draw_instance_batches` walks.
    pub draw_calls_fallback: u64,
    /// Region-uniform bind groups plus compact pipeline sets plus the frame's
    /// vertex-buffer bind.
    pub state_changes_compact: u64,
    /// 32 bytes per compact-eligible quad plus 92 per fallback quad.
    pub resident_bytes: u64,
    /// Microseconds to build the kept set at this granularity.
    pub culling_micros: u64,
}

#[derive(Default)]
struct Unit {
    /// Quads per face group across **every** block in the unit, not only the
    /// visible ones: a draw unit submits all of its records, which is the whole
    /// point of the granularity trade-off.
    face_counts: [u64; FACE_GROUP_COUNT],
    compact_quads: u64,
    fallback_quads: u64,
    /// At least one block in the unit is drawn, so the unit is kept.
    kept: bool,
}

impl Unit {
    /// The unit holding exactly one block, used by the finest rung so it needs
    /// no map over every block in the scene.
    fn of_cell(cell: &Cell, kept: bool) -> Self {
        let mut unit = Self {
            compact_quads: u64::from(
                cell.counter(super::attribution::QuadSlot::OpaqueCompact)
                    + cell.counter(super::attribution::QuadSlot::CutoutCompact)
                    + cell.counter(super::attribution::QuadSlot::TranslucentCompact),
            ),
            fallback_quads: u64::from(
                cell.counter(super::attribution::QuadSlot::OpaqueFallback)
                    + cell.counter(super::attribution::QuadSlot::CutoutFallback)
                    + cell.counter(super::attribution::QuadSlot::TranslucentFallback),
            ),
            kept,
            ..Self::default()
        };
        for (group, count) in unit.face_counts.iter_mut().enumerate() {
            *count = u64::from(cell.face_quads_in(group));
        }
        unit
    }

    fn add_cell(&mut self, cell: &Cell, visible: bool) {
        for (group, count) in self.face_counts.iter_mut().enumerate() {
            *count += u64::from(cell.face_quads_in(group));
        }
        self.compact_quads += u64::from(
            cell.counter(super::attribution::QuadSlot::OpaqueCompact)
                + cell.counter(super::attribution::QuadSlot::CutoutCompact)
                + cell.counter(super::attribution::QuadSlot::TranslucentCompact),
        );
        self.fallback_quads += u64::from(
            cell.counter(super::attribution::QuadSlot::OpaqueFallback)
                + cell.counter(super::attribution::QuadSlot::CutoutFallback)
                + cell.counter(super::attribution::QuadSlot::TranslucentFallback),
        );
        if visible {
            self.kept = true;
        }
    }

    /// Quads in non-empty groups that survive `face_visible`, over `groups`.
    fn submitted(&self, groups: usize, forward: [f64; 3]) -> u64 {
        self.face_counts[..groups]
            .iter()
            .enumerate()
            .filter(|(group, count)| **count > 0 && face_visible(*group, forward))
            .map(|(_, count)| *count)
            .sum()
    }

    fn draws(&self, groups: usize, forward: [f64; 3]) -> u64 {
        self.face_counts[..groups]
            .iter()
            .enumerate()
            .filter(|(group, count)| **count > 0 && face_visible(*group, forward))
            .count() as u64
    }
}

/// Add one kept unit to a row. Both the map path and the single-block path use
/// this, so the two cannot apply different formulas.
fn fold_unit(
    row: &mut LadderRow,
    units_with_compact_draws: &mut u64,
    unit: &Unit,
    forward: [f64; 3],
) {
    row.submitted_quads += unit.submitted(FACE_GROUP_COUNT, forward);
    let compact_draws = unit.draws(6, forward);
    row.draw_calls_compact += compact_draws;
    row.draw_calls_fallback += unit.draws(FACE_GROUP_COUNT, forward);
    if compact_draws > 0 {
        *units_with_compact_draws += 1;
    }
    row.resident_bytes += 32 * unit.compact_quads + 92 * unit.fallback_quads;
    row.visible_units += 1;
}

/// Build all five rungs from one visibility pass and one attribution table.
///
/// The four coarse rungs group blocks into units, which needs a map; their unit
/// counts are small (4, 881, 4,520 and 23,482 on the 211^3 fixture). The block
/// rung needs no map at all: a unit holding one block **is** the block, so each
/// visible cell is folded directly. A per-block map would hold about 9.4M
/// entries, which measured above a gigabyte of transient memory for a number
/// this rung can compute in one pass.
pub fn ladder(grid: &Grid, visibility: &Visibility, forward: [f64; 3]) -> Vec<LadderRow> {
    let mut rows = Vec::with_capacity(Granularity::ALL.len());
    for granularity in Granularity::ALL {
        let started = std::time::Instant::now();
        let mut row = LadderRow {
            granularity,
            visible_units: 0,
            submitted_quads: 0,
            submitted_triangles: 0,
            draw_calls_compact: 0,
            draw_calls_fallback: 0,
            state_changes_compact: 0,
            resident_bytes: 0,
            culling_micros: 0,
        };
        let mut units_with_compact_draws = 0u64;

        if granularity == Granularity::Block {
            for (index, (_, cell)) in grid.iter().enumerate() {
                if !visibility.visible[index] {
                    continue;
                }
                let unit = Unit::of_cell(&cell, true);
                fold_unit(&mut row, &mut units_with_compact_draws, &unit, forward);
            }
        } else {
            let mut units: HashMap<[i64; 3], Unit> = HashMap::new();
            for (index, (position, cell)) in grid.iter().enumerate() {
                units
                    .entry(granularity.unit_of(position))
                    .or_default()
                    .add_cell(&cell, visibility.visible[index]);
            }
            for unit in units.values().filter(|unit| unit.kept) {
                fold_unit(&mut row, &mut units_with_compact_draws, unit, forward);
            }
        }

        row.submitted_triangles = 2 * row.submitted_quads;
        row.state_changes_compact = units_with_compact_draws + row.draw_calls_compact + 1;
        row.culling_micros = started.elapsed().as_micros() as u64;
        rows.push(row);
    }
    rows
}

/// One stage of the drop-reason waterfall.
#[derive(Debug, Clone, Copy)]
pub struct WaterfallStage {
    pub label: &'static str,
    pub quads_remaining: u64,
    pub quads_dropped: u64,
    /// Twice the dropped quads.
    pub triangles_saved: u64,
    pub cumulative_micros: u64,
    pub incremental_micros: u64,
}

/// The drop-reason waterfall at block granularity.
pub struct Waterfall {
    pub stages: Vec<WaterfallStage>,
    /// Submitted quads by render layer: opaque, cutout, translucent.
    pub submitted_by_layer: [u64; 3],
    /// Submitted quads by projected area: below 0.25 px, below 1 px, at or above.
    pub submitted_by_area: [u64; 3],
}

/// Build the waterfall. The frustum and occlusion stages reuse the visibility
/// pass; the backface stage is its own pass so it can be timed.
pub fn waterfall(
    grid: &Grid,
    visibility: &Visibility,
    areas: &AreaBuckets,
    forward: [f64; 3],
) -> Waterfall {
    let mut all = 0u64;
    for (_, cell) in grid.iter() {
        all += u64::from(cell.quads());
    }

    let mut outside_frustum = 0u64;
    for (index, (_, cell)) in grid.iter().enumerate() {
        if !visibility.in_frustum[index] {
            outside_frustum += u64::from(cell.quads());
        }
    }
    let mut occluded = 0u64;
    for (index, (_, cell)) in grid.iter().enumerate() {
        if visibility.in_frustum[index] && !visibility.visible[index] {
            occluded += u64::from(cell.quads());
        }
    }

    let started = std::time::Instant::now();
    let mut submitted = 0u64;
    let mut backfacing = 0u64;
    let mut by_layer = [0u64; 3];
    let mut by_area = [0u64; 3];
    for (index, (position, cell)) in grid.iter().enumerate() {
        if !visibility.visible[index] {
            continue;
        }
        for group in 0..FACE_GROUP_COUNT {
            let count = u64::from(cell.face_quads_in(group));
            if count == 0 {
                continue;
            }
            if face_visible(group, forward) {
                submitted += count;
            } else {
                backfacing += count;
            }
        }
        // The layer split counts every quad of a visible block, so it is the
        // pre-backface quantity and is labelled as such in the report.
        by_layer[0] += u64::from(cell.layer_quads(RenderLayer::Opaque));
        by_layer[1] += u64::from(cell.layer_quads(RenderLayer::Cutout));
        by_layer[2] += u64::from(cell.layer_quads(RenderLayer::Translucent));
        let buckets = areas.buckets(position);
        by_area[0] += u64::from(buckets[0]);
        by_area[1] += u64::from(buckets[1]);
        by_area[2] += u64::from(buckets[2]);
    }
    let backface_micros = started.elapsed().as_micros() as u64;

    let frustum_micros = visibility.frustum_micros;
    let occlusion_micros = visibility.occlusion_micros;
    let stages = vec![
        WaterfallStage {
            label: "all quads",
            quads_remaining: all,
            quads_dropped: 0,
            triangles_saved: 0,
            cumulative_micros: 0,
            incremental_micros: 0,
        },
        WaterfallStage {
            label: "frustum",
            quads_remaining: all - outside_frustum,
            quads_dropped: outside_frustum,
            triangles_saved: 2 * outside_frustum,
            cumulative_micros: frustum_micros,
            incremental_micros: frustum_micros,
        },
        WaterfallStage {
            label: "occlusion",
            quads_remaining: all - outside_frustum - occluded,
            quads_dropped: occluded,
            triangles_saved: 2 * occluded,
            cumulative_micros: frustum_micros + occlusion_micros,
            incremental_micros: occlusion_micros,
        },
        WaterfallStage {
            label: "backface",
            quads_remaining: submitted,
            quads_dropped: backfacing,
            triangles_saved: 2 * backfacing,
            cumulative_micros: frustum_micros + occlusion_micros + backface_micros,
            incremental_micros: backface_micros,
        },
    ];

    Waterfall {
        stages,
        submitted_by_layer: by_layer,
        submitted_by_area: by_area,
    }
}

/// The quad total the buckets must partition.
pub fn waterfall_total(waterfall: &Waterfall) -> u64 {
    waterfall.stages[0].quads_remaining
}

/// The submitted count, which is the last stage's remainder.
pub fn waterfall_submitted(waterfall: &Waterfall) -> u64 {
    waterfall.stages[waterfall.stages.len() - 1].quads_remaining
}

/// Refuse a scene that meshed nothing. A report over zero quads would look
/// plausible and mean nothing.
pub fn require_a_meshed_scene(statistics: &MeshStatistics) -> Result<(), String> {
    if statistics.quads == 0 {
        return Err("the scene meshed no quads, so there is nothing to attribute".to_string());
    }
    Ok(())
}

/// The gap the colour catalogue leaves, if any.
///
/// This is not an error: a material catalogue legitimately contains states the
/// colour catalogue has no model for, and the diagnostic's target fixture is
/// one. It is a fact the report has to state prominently, because the quad
/// counts describe the covered blocks and not the whole scene. A caller that
/// hides it produces a plausible-looking report that means less than it claims.
pub fn coverage_gap(statistics: &MeshStatistics) -> Option<String> {
    if statistics.unknown_blocks == 0 {
        return None;
    }
    let visited = statistics.blocks_visited.max(1);
    Some(format!(
        "{} of {} visited blocks resolved to no model ({:.1}%), so the quad counts \
         describe the covered blocks only",
        statistics.unknown_blocks,
        statistics.blocks_visited,
        100.0 * statistics.unknown_blocks as f64 / visited as f64
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RenderOptions;
    use crate::visibility::attribution::{Cell, QuadSlot, attribute, attribute_areas};
    use crate::visibility::coverage::{Coverage, CoverageOptions};
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
    use std::collections::BTreeMap;

    fn state(name: &str) -> BlockStateKey {
        BlockStateKey::new(name, BTreeMap::new())
    }

    fn scene_of(size: [u32; 3], palette: &[&str], values: &[u32]) -> Scene {
        let palette: Vec<BlockStateKey> = palette.iter().map(|name| state(name)).collect();
        let bits = PackedIndices::bits_for_palette(palette.len());
        let states = PackedIndices::from_values(bits, values).expect("indices fit the palette");
        let region = Region {
            name: "test".to_string(),
            origin: [0, 0, 0],
            size,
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
        .expect("test scene is valid")
    }

    fn mixed_scene() -> Scene {
        let names = [
            "minecraft:stone",
            "minecraft:oak_stairs",
            "minecraft:glass",
            "minecraft:oak_leaves",
            "minecraft:water",
            "minecraft:air",
        ];
        let values: Vec<u32> = (0..64).map(|index| (index % names.len()) as u32).collect();
        scene_of([4, 4, 4], &names, &values)
    }

    fn camera(scene: &Scene, yaw: f32, elevation: f32) -> crate::Camera {
        let options = RenderOptions {
            width: 256,
            height: 256,
            yaw,
            elevation,
            supersample: 1,
            ..Default::default()
        };
        crate::Camera::new(&scene.bounds, &options).expect("camera builds")
    }

    fn prepared(yaw: f32, elevation: f32) -> (Scene, Grid, Coverage, crate::Camera) {
        let scene = mixed_scene();
        let mut grid = Grid::new(&scene).expect("grid builds");
        attribute(&mut grid, &scene, 1).expect("attribution runs");
        let camera = camera(&scene, yaw, elevation);
        let coverage =
            Coverage::new(&grid, &camera, CoverageOptions::VALIDATED).expect("coverage builds");
        (scene, grid, coverage, camera)
    }

    #[test]
    fn the_waterfall_buckets_partition_the_quad_total() {
        let (scene, grid, coverage, camera) = prepared(45.0, 30.0);
        let areas = attribute_areas(&grid, &scene, &camera, 1).expect("areas run");
        let vis = visibility(&grid, &coverage, 256.0, 256.0);
        let fall = waterfall(&grid, &vis, &areas, camera.forward());

        let total = waterfall_total(&fall);
        let dropped: u64 = fall.stages.iter().map(|stage| stage.quads_dropped).sum();
        assert_eq!(
            dropped + waterfall_submitted(&fall),
            total,
            "dropped plus submitted must equal the quad total"
        );
        // Every stage's remainder is the previous remainder minus its own drop.
        for pair in fall.stages.windows(2) {
            assert_eq!(
                pair[1].quads_remaining,
                pair[0].quads_remaining - pair[1].quads_dropped,
                "stage {} does not continue from {}",
                pair[1].label,
                pair[0].label
            );
        }
        assert_eq!(
            fall.stages[0].quads_remaining,
            u64::from(grid.iter().map(|(_, cell)| cell.quads()).sum::<u32>())
        );
    }

    #[test]
    fn every_rung_reports_the_same_quads_when_nothing_is_culled() {
        // A single layer of blocks seen face-on: nothing is occluded, so all
        // five rungs must report the same submitted quads. That is what pins
        // them to one attribution table.
        let scene = scene_of([4, 4, 1], &["minecraft:stone"], &[0u32; 16]);
        let mut grid = Grid::new(&scene).expect("grid builds");
        attribute(&mut grid, &scene, 1).expect("attribution runs");
        let camera = camera(&scene, 0.0, 0.0);
        let coverage =
            Coverage::new(&grid, &camera, CoverageOptions::VALIDATED).expect("coverage builds");
        let vis = visibility(&grid, &coverage, 256.0, 256.0);
        let rows = ladder(&grid, &vis, camera.forward());

        let submitted: Vec<u64> = rows.iter().map(|row| row.submitted_quads).collect();
        assert!(
            submitted.windows(2).all(|pair| pair[0] == pair[1]),
            "rungs disagree: {submitted:?}"
        );
        assert!(submitted[0] > 0, "the scene meshed nothing");
    }

    #[test]
    fn the_block_rung_matches_the_waterfall_submitted_count() {
        let (scene, grid, coverage, camera) = prepared(120.0, 55.0);
        let areas = attribute_areas(&grid, &scene, &camera, 1).expect("areas run");
        let vis = visibility(&grid, &coverage, 256.0, 256.0);
        let fall = waterfall(&grid, &vis, &areas, camera.forward());
        let rows = ladder(&grid, &vis, camera.forward());
        let block_row = rows
            .iter()
            .find(|row| row.granularity == Granularity::Block)
            .expect("the block rung exists");
        assert_eq!(
            block_row.submitted_quads,
            waterfall_submitted(&fall),
            "the block rung and the waterfall must be the same quantity"
        );
        // A coarser unit submits every record it holds, not only its visible
        // blocks, so it can only submit more. This is the assertion that
        // catches a ladder that sums visible blocks instead of kept units.
        for row in rows
            .iter()
            .filter(|row| row.granularity != Granularity::Block)
        {
            assert!(
                row.submitted_quads >= block_row.submitted_quads,
                "{} submitted {} against the block rung's {}",
                row.granularity.label(),
                row.submitted_quads,
                block_row.submitted_quads
            );
        }
    }

    #[test]
    fn face_visibility_mirrors_the_production_rule() {
        let forward = [0.0, 0.0, -1.0];
        // The camera looks along -z, so it sits at +z: a block's +z face
        // points at it and its -z face points away.
        assert!(face_visible(5, forward));
        assert!(!face_visible(4, forward));
        // Unassigned normals are always visible, because the shader tests them
        // per quad.
        assert!(face_visible(6, forward));
        assert!(face_visible(6, [0.0, 0.0, 1.0]));
    }

    #[test]
    fn an_empty_mesh_is_refused_and_a_coverage_gap_is_stated() {
        let mut statistics = MeshStatistics {
            quads: 10,
            blocks_visited: 100,
            ..MeshStatistics::default()
        };
        assert!(require_a_meshed_scene(&statistics).is_ok());
        assert!(coverage_gap(&statistics).is_none(), "no gap to state");

        statistics.unknown_blocks = 25;
        let gap = coverage_gap(&statistics).expect("a gap is stated, not hidden");
        assert!(gap.contains("25 of 100"), "{gap}");
        assert!(gap.contains("25.0%"), "{gap}");

        statistics.unknown_blocks = 0;
        statistics.quads = 0;
        let error = require_a_meshed_scene(&statistics).expect_err("an empty mesh is refused");
        assert!(error.contains("no quads"), "{error}");
    }

    #[test]
    fn an_empty_scene_is_refused_by_the_grid() {
        let scene = scene_of([0, 0, 0], &["minecraft:air"], &[]);
        assert!(
            Grid::new(&scene).is_err(),
            "an empty scene must not build a grid"
        );
    }

    /// A baseline whose numbers are known by hand, pinned before the sections
    /// migrate into the structured report. Any migration that changes a formula
    /// breaks this, which is the point: a correct-looking format can still carry
    /// changed arithmetic.
    ///
    /// One stone block: 6 quads. The camera looks along -z, so five face groups
    /// fail `face_visible` and one is submitted. Nothing is culled by the
    /// frustum or by occlusion, because a single block cannot occlude itself.
    #[test]
    fn the_one_block_baseline_is_pinned_for_the_report_migration() {
        let scene = scene_of([1, 1, 1], &["minecraft:stone"], &[0]);
        let mut grid = Grid::new(&scene).expect("grid builds");
        attribute(&mut grid, &scene, 1).expect("attribution runs");
        let camera = camera(&scene, 0.0, 0.0);
        let coverage =
            Coverage::new(&grid, &camera, CoverageOptions::VALIDATED).expect("coverage builds");
        let areas = attribute_areas(&grid, &scene, &camera, 1).expect("areas run");
        let seen = visibility(&grid, &coverage, 256.0, 256.0);
        let fall = waterfall(&grid, &seen, &areas, camera.forward());

        assert_eq!(waterfall_total(&fall), 6, "a lone block has six quads");
        assert_eq!(fall.stages[1].quads_dropped, 0, "frustum drops nothing");
        assert_eq!(fall.stages[2].quads_dropped, 0, "occlusion drops nothing");
        assert_eq!(fall.stages[3].quads_dropped, 5, "five groups face away");
        assert_eq!(waterfall_submitted(&fall), 1, "one quad is submitted");

        let rows = ladder(&grid, &seen, camera.forward());
        let block = rows
            .iter()
            .find(|row| row.granularity == Granularity::Block)
            .expect("the block rung exists");
        assert_eq!(block.visible_units, 1);
        assert_eq!(block.submitted_quads, 1);
        // One block is one unit at every rung, so every rung submits the same
        // single quad. This is the coarse rungs' upper bound too.
        for row in &rows {
            assert_eq!(row.visible_units, 1, "{}", row.granularity.label());
            assert_eq!(row.submitted_quads, 1, "{}", row.granularity.label());
        }
    }

    #[test]
    fn a_counter_slot_is_counted_once_per_quad() {
        // Guards the compact/fallback split the ladder's resident bytes use.
        let mut cell = Cell::default();
        cell.add_quad(QuadSlot::OpaqueCompact, 0);
        cell.add_quad(QuadSlot::OpaqueFallback, 0);
        assert_eq!(cell.counter(QuadSlot::OpaqueCompact), 1);
        assert_eq!(cell.counter(QuadSlot::OpaqueFallback), 1);
        assert_eq!(cell.quads(), 2);
    }
}
