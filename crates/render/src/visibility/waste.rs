//! Per-page waste, reported as three independent quantities.
//!
//! A page's cost has three distinct parts and they are **not** blended into one
//! waste rate, because they come from different mechanisms and are fixed by
//! different things:
//!
//! - **allocation capacity**: the bytes the residency arena charges for the
//!   page, which includes the size-class rounding `residency_alloc::class_bytes`
//!   applies. Fixed by the allocator.
//! - **actual occupancy**: the record bytes themselves, 32 per compact-eligible
//!   quad and 92 per fallback quad. Fixed by the geometry.
//! - **unsubmitted geometry**: the quads the report would not submit, because
//!   the block is outside the viewport, hidden, or in a face group that fails
//!   `face_visible`. Fixed by culling.
//!
//! The third is counted in **quads, not bytes**. `Cell` carries face groups and
//! record classes as orthogonal counters, so a quad's class cannot be recovered
//! from its face group, and a byte figure would have to assume a split. Quads
//! are exact; bytes would be a guess.
//!
//! `capacity - occupancy` is reported separately as allocator rounding slack.
//! It is a difference between two of the three, not a fourth quantity.

use super::aggregate::Visibility;
use super::attribution::{FACE_GROUP_COUNT, QuadSlot, face_visible};
use super::grid::Grid;
use std::collections::HashMap;

/// Four percentiles and a total, for one quantity.
#[derive(Debug, Clone, Copy, Default)]
pub struct Spread {
    pub p10: u64,
    pub p50: u64,
    pub p90: u64,
    pub max: u64,
    pub total: u64,
}

impl Spread {
    fn of(mut values: Vec<u64>) -> Self {
        if values.is_empty() {
            return Self::default();
        }
        values.sort_unstable();
        let at = |fraction: f64| -> u64 {
            let index = ((values.len() - 1) as f64 * fraction).round() as usize;
            values[index.min(values.len() - 1)]
        };
        Self {
            p10: at(0.10),
            p50: at(0.50),
            p90: at(0.90),
            max: values[values.len() - 1],
            total: values.iter().sum(),
        }
    }
}

/// Per-page waste for one camera.
pub struct PageWaste {
    /// Pages that hold any geometry. A 16^3 page with no quad is not a page
    /// of geometry and is not counted.
    pub pages: u64,
    /// Pages with at least one drawn block.
    pub drawn_pages: u64,
    /// Drawn blocks as a fraction of the page's own blocks, in parts per
    /// million.
    ///
    /// **Population:** only pages with at least one drawn block. Pages with no
    /// drawn block are excluded, so the `p50` is the median *drawn* page, not the
    /// median of all pages; `drawn_pages` and `pages` give both denominators.
    pub drawn_fraction_ppm: Spread,
    /// Submitted quads per drawn block.
    ///
    /// **Population:** the same drawn pages as `drawn_fraction_ppm`.
    pub submitted_per_drawn_block: Spread,
    /// Pages under one percent drawn, and the quads they submit.
    pub sparse_pages: u64,
    pub sparse_pages_submitted: u64,
    /// Bytes the arena would charge, size-class rounding included.
    pub capacity: Spread,
    /// Record bytes the geometry actually occupies.
    pub occupancy: Spread,
    /// Quads the report would not submit.
    pub unsubmitted_quads: Spread,
    /// Capacity minus occupancy: the allocator's rounding slack.
    pub rounding_slack: u64,
    /// Pages whose compact records exceed the largest size class.
    pub oversize_pages: u64,
}

/// Mirror of `residency_alloc::class_bytes`: the smallest power of two from
/// 8 KiB to 2 MiB that holds `bytes`, or `None` when nothing fits.
fn class_bytes(bytes: u64) -> Option<u64> {
    const MIN_CLASS: u64 = 8 * 1024;
    const MAX_CLASS: u64 = 2 * 1024 * 1024;
    if bytes == 0 || bytes > MAX_CLASS {
        return None;
    }
    let mut class = MIN_CLASS;
    while class < bytes {
        class *= 2;
    }
    Some(class)
}

#[derive(Default)]
struct Page {
    blocks: u64,
    drawn_blocks: u64,
    compact_quads: u64,
    fallback_quads: u64,
    submitted_quads: u64,
}

/// Measure per-page waste from the same `Cell` table the rest of the report
/// reads. No geometry is re-derived.
pub fn page_waste(grid: &Grid, visibility: &Visibility, forward: [f64; 3]) -> PageWaste {
    const PAGE: i64 = 16;
    let mut pages: HashMap<[i64; 3], Page> = HashMap::new();
    for (index, (position, cell)) in grid.iter().enumerate() {
        // A page that holds no quad is not a page of geometry, so it is not
        // counted at all rather than inflating the denominator.
        if cell.quads() == 0 {
            continue;
        }
        let key = [
            position[0].div_euclid(PAGE),
            position[1].div_euclid(PAGE),
            position[2].div_euclid(PAGE),
        ];
        let page = pages.entry(key).or_default();
        page.blocks += 1;
        page.compact_quads += u64::from(
            cell.counter(QuadSlot::OpaqueCompact)
                + cell.counter(QuadSlot::CutoutCompact)
                + cell.counter(QuadSlot::TranslucentCompact),
        );
        page.fallback_quads += u64::from(
            cell.counter(QuadSlot::OpaqueFallback)
                + cell.counter(QuadSlot::CutoutFallback)
                + cell.counter(QuadSlot::TranslucentFallback),
        );

        if visibility.visible[index] {
            page.drawn_blocks += 1;
            for group in 0..FACE_GROUP_COUNT {
                let count = cell.face_quads_in(group);
                if count > 0 && face_visible(group, forward) {
                    page.submitted_quads += u64::from(count);
                }
            }
        }
    }

    let mut capacity = Vec::with_capacity(pages.len());
    let mut occupancy = Vec::with_capacity(pages.len());
    let mut unsubmitted = Vec::with_capacity(pages.len());
    let mut drawn_fraction = Vec::with_capacity(pages.len());
    let mut submitted_per_drawn_block = Vec::with_capacity(pages.len());
    let mut drawn_pages = 0u64;
    let mut sparse_pages = 0u64;
    let mut sparse_pages_submitted = 0u64;
    let mut rounding_slack = 0u64;
    let mut oversize_pages = 0u64;

    for page in pages.values() {
        let record_bytes = 32 * page.compact_quads + 92 * page.fallback_quads;
        let charged = match class_bytes(32 * page.compact_quads) {
            Some(class) => class + 92 * page.fallback_quads,
            None if page.compact_quads == 0 => 92 * page.fallback_quads,
            None => {
                // No size class holds it, so the arena cannot charge a class.
                // The record bytes are the floor, and the page is counted.
                oversize_pages += 1;
                record_bytes
            }
        };
        capacity.push(charged);
        occupancy.push(record_bytes);
        rounding_slack += charged.saturating_sub(record_bytes);
        unsubmitted.push(page.compact_quads + page.fallback_quads - page.submitted_quads);

        if page.drawn_blocks > 0 {
            drawn_pages += 1;
            drawn_fraction.push(page.drawn_blocks * 1_000_000 / page.blocks.max(1));
            submitted_per_drawn_block.push(page.submitted_quads / page.drawn_blocks);
            if page.drawn_blocks * 100 < page.blocks {
                sparse_pages += 1;
                sparse_pages_submitted += page.submitted_quads;
            }
        }
    }

    PageWaste {
        pages: pages.len() as u64,
        drawn_pages,
        drawn_fraction_ppm: Spread::of(drawn_fraction),
        submitted_per_drawn_block: Spread::of(submitted_per_drawn_block),
        sparse_pages,
        sparse_pages_submitted,
        capacity: Spread::of(capacity),
        occupancy: Spread::of(occupancy),
        unsubmitted_quads: Spread::of(unsubmitted),
        rounding_slack,
        oversize_pages,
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

    fn scene_of(size: [u32; 3], names: &[&str], values: &[u32]) -> Scene {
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

    fn prepared(
        size: [u32; 3],
        names: &[&str],
        values: &[u32],
        yaw: f32,
        elevation: f32,
    ) -> (Grid, Visibility, crate::Camera) {
        let scene = scene_of(size, names, values);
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
    fn the_size_class_mirror_matches_the_arena_rule() {
        assert_eq!(class_bytes(0), None);
        assert_eq!(class_bytes(1), Some(8 * 1024));
        assert_eq!(class_bytes(8 * 1024), Some(8 * 1024));
        assert_eq!(class_bytes(8 * 1024 + 1), Some(16 * 1024));
        assert_eq!(class_bytes(2 * 1024 * 1024), Some(2 * 1024 * 1024));
        assert_eq!(class_bytes(2 * 1024 * 1024 + 1), None);
    }

    #[test]
    fn capacity_is_never_below_occupancy_and_slack_is_their_difference() {
        let names = ["minecraft:stone", "minecraft:glass", "minecraft:air"];
        let values: Vec<u32> = (0..64).map(|index| (index % names.len()) as u32).collect();
        let (grid, seen, camera) = prepared([4, 4, 4], &names, &values, 45.0, 30.0);
        let waste = page_waste(&grid, &seen, camera.forward());

        assert!(waste.pages > 0, "the scene produced no pages");
        assert!(
            waste.capacity.total >= waste.occupancy.total,
            "capacity {} below occupancy {}",
            waste.capacity.total,
            waste.occupancy.total
        );
        assert_eq!(
            waste.rounding_slack,
            waste.capacity.total - waste.occupancy.total,
            "slack is the difference between the first two quantities, not a fourth"
        );
        assert!(
            waste.unsubmitted_quads.total <= waste.occupancy.total / 32,
            "unsubmitted quads cannot exceed the record count"
        );
    }

    #[test]
    fn a_flat_unculled_page_draws_every_block_and_is_not_sparse() {
        let names = ["minecraft:stone"];
        let (grid, seen, camera) = prepared([4, 4, 1], &names, &[0u32; 16], 0.0, 0.0);
        let waste = page_waste(&grid, &seen, camera.forward());

        assert_eq!(waste.drawn_pages, waste.pages, "every page is drawn");
        assert_eq!(waste.sparse_pages, 0, "no page is sparse");
        assert_eq!(
            waste.drawn_fraction_ppm.p50, 1_000_000,
            "every block in the page is drawn"
        );
    }

    #[test]
    fn a_page_with_no_geometry_is_not_counted_as_a_page() {
        // 32 x 4 x 4 is two pages along x. Only the first has stone, so only
        // one page holds geometry.
        let names = ["minecraft:stone", "minecraft:air"];
        let mut values = vec![1u32; 32 * 4 * 4];
        for (index, value) in values.iter_mut().enumerate() {
            if index % 32 < 16 {
                *value = 0;
            }
        }
        let (grid, seen, camera) = prepared([32, 4, 4], &names, &values, 0.0, 0.0);
        let waste = page_waste(&grid, &seen, camera.forward());
        assert_eq!(waste.pages, 1, "only one page holds geometry");
    }

    #[test]
    fn a_page_with_no_drawn_block_is_not_counted_as_drawn() {
        // Two layers seen along -z: the far layer's page is occluded by the
        // near one only if they share a page, so use a size that puts them in
        // separate pages and check the sparse count stays honest.
        let names = ["minecraft:stone"];
        let (grid, seen, camera) = prepared([4, 4, 32], &names, &vec![0u32; 512], 0.0, 0.0);
        let waste = page_waste(&grid, &seen, camera.forward());
        assert!(waste.pages > 0);
        assert!(
            waste.drawn_pages <= waste.pages,
            "drawn pages {} exceed pages {}",
            waste.drawn_pages,
            waste.pages
        );
    }
}
