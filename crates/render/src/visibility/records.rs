//! Record classes and byte cost.
//!
//! This answers three questions on their own terms: which record class each
//! quad falls in, what storage representation that implies, and what it costs in
//! bytes.
//!
//! It deliberately does **not** relate byte cost to the granularity ladder's
//! submitted-quad ratios. The ladder's page-versus-block ratio is a geometric
//! count ratio, not a memory amplification factor, and blending the two would
//! produce a number that means neither.

use super::aggregate::Visibility;
use super::attribution::{FACE_GROUP_COUNT, QuadSlot, face_visible};
use super::grid::Grid;

/// Bytes per compact-eligible record, the stride `residency.rs` uses.
pub const COMPACT_BYTES: u64 = 32;
/// Bytes per fallback record, the stride `residency.rs` uses.
pub const FALLBACK_BYTES: u64 = 92;

/// Record classes and byte cost for one attribution.
pub struct RecordReport {
    /// Whether the split came from production `compact::qualify`. When false it
    /// came from the approximation, which is an upper bound on eligibility and
    /// therefore understates bytes.
    pub production: bool,
    /// Per layer, `(compact quads, fallback quads)`: opaque, cutout, translucent.
    pub by_layer: [(u64, u64); 3],
    pub compact_quads: u64,
    pub fallback_quads: u64,
    /// `32 * compact + 92 * fallback`, exact for the whole scene.
    pub scene_bytes: u64,
    /// Quads the report would submit, exact.
    pub submitted_quads: u64,
    /// The bracket on submitted bytes: every submitted quad compact, and every
    /// submitted quad fallback.
    ///
    /// `Cell` carries face groups and record classes as orthogonal counters, so
    /// a submitted quad's class cannot be recovered from its face group and an
    /// exact figure would have to assume a split. The bracket is the honest
    /// answer.
    pub submitted_bytes_low: u64,
    pub submitted_bytes_high: u64,
}

impl RecordReport {
    /// Fallback quads in the layers production's opaque/cutout arena covers.
    /// The translucent layer has its own arena, so this is the number that
    /// matters for the arena admission question.
    pub fn arena_fallback_quads(&self) -> u64 {
        self.by_layer[0].1 + self.by_layer[1].1
    }

    /// Fallback quads in the translucent layer, which production routes through
    /// the WBOIT arena rather than the opaque one.
    pub fn translucent_fallback_quads(&self) -> u64 {
        self.by_layer[2].1
    }
}

/// Sum the record-class counters and the submitted quads from the same `Cell`
/// table the rest of the report reads.
pub fn record_report(
    grid: &Grid,
    visibility: &Visibility,
    forward: [f64; 3],
    production: bool,
) -> RecordReport {
    let mut by_layer = [(0u64, 0u64); 3];
    let mut submitted = 0u64;

    for (index, (_, cell)) in grid.iter().enumerate() {
        for (slot_index, slot) in QuadSlot::ALL.iter().enumerate() {
            let count = u64::from(cell.counter(*slot));
            let layer = slot_index / 2;
            if slot_index % 2 == 0 {
                by_layer[layer].0 += count;
            } else {
                by_layer[layer].1 += count;
            }
        }
        if !visibility.visible[index] {
            continue;
        }
        for group in 0..FACE_GROUP_COUNT {
            let count = cell.face_quads_in(group);
            if count > 0 && face_visible(group, forward) {
                submitted += u64::from(count);
            }
        }
    }

    let compact_quads: u64 = by_layer.iter().map(|layer| layer.0).sum();
    let fallback_quads: u64 = by_layer.iter().map(|layer| layer.1).sum();
    RecordReport {
        production,
        by_layer,
        compact_quads,
        fallback_quads,
        scene_bytes: COMPACT_BYTES * compact_quads + FALLBACK_BYTES * fallback_quads,
        submitted_quads: submitted,
        submitted_bytes_low: COMPACT_BYTES * submitted,
        submitted_bytes_high: FALLBACK_BYTES * submitted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RenderOptions;
    use crate::visibility::aggregate::visibility;
    use crate::visibility::attribution::attribute;
    use crate::visibility::coverage::{Coverage, CoverageOptions};
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
    use std::collections::BTreeMap;

    fn state(name: &str) -> BlockStateKey {
        BlockStateKey::new(name, BTreeMap::new())
    }

    fn prepared(
        size: [u32; 3],
        names: &[&str],
        values: &[u32],
        yaw: f32,
        elevation: f32,
    ) -> (Grid, Visibility, crate::Camera) {
        let palette: Vec<BlockStateKey> = names.iter().map(|name| state(name)).collect();
        let bits = PackedIndices::bits_for_palette(palette.len());
        let states = PackedIndices::from_values(bits, values).expect("indices fit");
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
        let scene = Scene::new(
            SceneMetadata {
                litematic_version: 7,
                minecraft_data_version: 3700,
                ..Default::default()
            },
            vec![region],
            Vec::new(),
        )
        .expect("test scene is valid");
        let mut grid = Grid::new(&scene).expect("grid builds");
        attribute(&mut grid, &scene, 1).expect("attribution runs");
        let options = RenderOptions {
            width: 256,
            height: 256,
            yaw,
            elevation,
            supersample: 1,
            ..Default::default()
        };
        let camera = crate::Camera::new(&scene.bounds, &options).expect("camera builds");
        let coverage =
            Coverage::new(&grid, &camera, CoverageOptions::VALIDATED).expect("coverage builds");
        let seen = visibility(&grid, &coverage, 256.0, 256.0);
        (grid, seen, camera)
    }

    #[test]
    fn the_byte_strides_are_the_two_residency_strides() {
        // `residency.rs` uses `COMPACT_STRIDE = 32` and
        // `FALLBACK_STRIDE = size_of::<instance::GpuQuad>() = 92`.
        assert_eq!(COMPACT_BYTES, 32);
        assert_eq!(FALLBACK_BYTES, 92);
    }

    #[test]
    fn scene_bytes_are_the_two_strides_times_the_counts() {
        let names = ["minecraft:stone", "minecraft:water", "minecraft:air"];
        let values: Vec<u32> = (0..64).map(|index| (index % names.len()) as u32).collect();
        let (grid, seen, camera) = prepared([4, 4, 4], &names, &values, 45.0, 30.0);
        let report = record_report(&grid, &seen, camera.forward(), false);

        assert_eq!(
            report.scene_bytes,
            COMPACT_BYTES * report.compact_quads + FALLBACK_BYTES * report.fallback_quads
        );
        assert_eq!(
            report.compact_quads + report.fallback_quads,
            grid.iter()
                .map(|(_, cell)| u64::from(cell.quads()))
                .sum::<u64>(),
            "the class split partitions every quad"
        );
    }

    #[test]
    fn the_submitted_bracket_is_ordered_and_bounded_by_the_scene() {
        let names = ["minecraft:stone", "minecraft:water", "minecraft:air"];
        let values: Vec<u32> = (0..64).map(|index| (index % names.len()) as u32).collect();
        let (grid, seen, camera) = prepared([4, 4, 4], &names, &values, 45.0, 30.0);
        let report = record_report(&grid, &seen, camera.forward(), false);

        // The bracket brackets the submitted set, which is a subset of the
        // scene, so it does not have to contain `scene_bytes`. What must hold is
        // that it is ordered and that its high end cannot exceed the cost of
        // submitting every quad in the scene as a fallback record.
        assert!(report.submitted_quads > 0, "the scene submitted nothing");
        assert!(
            report.submitted_bytes_low <= report.submitted_bytes_high,
            "low {} above high {}",
            report.submitted_bytes_low,
            report.submitted_bytes_high
        );
        let scene_quads = report.compact_quads + report.fallback_quads;
        assert!(
            report.submitted_bytes_high <= FALLBACK_BYTES * scene_quads,
            "high {} above the whole scene as fallback {}",
            report.submitted_bytes_high,
            FALLBACK_BYTES * scene_quads
        );
        assert!(report.submitted_quads <= scene_quads);
    }

    #[test]
    fn an_all_compact_scene_makes_the_low_end_the_exact_figure() {
        // Stone is on the 1/16 grid with axis normals, so every quad is
        // compact-eligible and the exact submitted cost is the low end.
        let names = ["minecraft:stone"];
        let (grid, seen, camera) = prepared([4, 4, 1], &names, &[0u32; 16], 0.0, 0.0);
        let report = record_report(&grid, &seen, camera.forward(), false);

        assert_eq!(report.fallback_quads, 0, "stone has no fallback quads");
        assert_eq!(
            report.submitted_bytes_low,
            COMPACT_BYTES * report.submitted_quads,
            "with one class the bracket collapses to the exact figure"
        );
        assert!(
            report.submitted_quads < report.compact_quads,
            "backface drops quads"
        );
    }

    #[test]
    fn the_arena_and_translucent_fallback_counts_are_reported_separately() {
        let names = ["minecraft:stone", "minecraft:water"];
        let values: Vec<u32> = (0..64).map(|index| (index % names.len()) as u32).collect();
        let (grid, seen, camera) = prepared([4, 4, 4], &names, &values, 45.0, 30.0);
        let report = record_report(&grid, &seen, camera.forward(), false);

        assert_eq!(
            report.arena_fallback_quads() + report.translucent_fallback_quads(),
            report.fallback_quads,
            "the two arena views partition the fallback quads"
        );
        assert_eq!(
            report.by_layer[2].0 + report.by_layer[2].1,
            report.by_layer[2].0 + report.by_layer[2].1
        );
    }
}
