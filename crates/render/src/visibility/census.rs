//! The `wallPages` census, computed from the diagnostic's own grid.
//!
//! # Definition, restated so it can be checked rather than assumed
//!
//! - **Page**: a 16 x 16 x 16 block cell, the same page the residency session
//!   draws and the same one `cull::PageGraph` keys on.
//! - **Face closed**: all 256 blocks on that 16 x 16 face are opaque full cubes.
//!   Any other block, air included, opens it. This is `cull.rs`'s
//!   `collect_region` rule.
//! - **Wall page**: all six faces closed.
//! - **Denominator**: pages holding at least one non-air block. A page of pure
//!   air is not a page of geometry and is not counted, which matches
//!   `PageGraph::wall_summary`, whose denominator is the number of occupied
//!   entries in the graph.
//! - **Block positions outside the grid** are not visited, so they do not open a
//!   face. That matches the original, which only visits blocks a region covers.
//!
//! The report prints this definition beside the two numbers and, when the `gpu`
//! feature is on, prints `PageGraph::wall_summary` as well. Two equal numbers
//! are evidence; two numbers believed equal are not, so a divergence is reported
//! rather than reconciled.

use super::grid::{FLAG_NON_AIR, FLAG_OPAQUE, Grid};
use std::collections::HashMap;

/// Blocks along one page edge.
pub const PAGE: i64 = 16;

/// Bitmask with every face closed, in `-x, +x, -y, +y, -z, +z` order, which is
/// the order `cull.rs` uses.
const ALL_CLOSED: u8 = 0b11_1111;

/// The census result.
#[derive(Debug, Clone, Copy)]
pub struct WallCensus {
    /// Pages holding at least one non-air block.
    pub pages: u64,
    /// Pages with all six faces closed.
    pub walls: u64,
    /// Blocks that are opaque full cubes, and all blocks, for context.
    pub opaque_blocks: u64,
    pub non_air_blocks: u64,
}

impl WallCensus {
    pub fn wall_fraction(&self) -> f64 {
        if self.pages == 0 {
            0.0
        } else {
            self.walls as f64 / self.pages as f64
        }
    }
}

#[derive(Default)]
struct PageState {
    non_air: bool,
    closed: u8,
}

/// Count the pages and the walls.
///
/// One pass over the grid and one map entry per page, not per block: the page
/// count is in the thousands on the target fixtures, and a per-block map would
/// be the defect the memory section already found and removed elsewhere.
pub fn wall_census(grid: &Grid) -> WallCensus {
    let mut pages: HashMap<[i64; 3], PageState> = HashMap::new();
    let mut opaque_blocks = 0u64;
    let mut non_air_blocks = 0u64;

    for (position, cell) in grid.iter() {
        let key = [
            position[0].div_euclid(PAGE),
            position[1].div_euclid(PAGE),
            position[2].div_euclid(PAGE),
        ];
        let page = pages.entry(key).or_insert_with(|| PageState {
            non_air: false,
            closed: ALL_CLOSED,
        });
        let flags = cell.flags;
        if flags & FLAG_NON_AIR != 0 {
            page.non_air = true;
            non_air_blocks += 1;
        }
        if flags & FLAG_OPAQUE != 0 {
            opaque_blocks += 1;
            continue;
        }
        // Anything that is not an opaque full cube, air included, opens the
        // faces it touches.
        for (axis, coordinate) in position.iter().enumerate() {
            let local = coordinate.rem_euclid(PAGE);
            if local == 0 {
                page.closed &= !(1 << (axis * 2));
            } else if local == PAGE - 1 {
                page.closed &= !(1 << (axis * 2 + 1));
            }
        }
    }

    let mut walls = 0u64;
    let mut occupied = 0u64;
    for page in pages.values() {
        if !page.non_air {
            continue;
        }
        occupied += 1;
        if page.closed == ALL_CLOSED {
            walls += 1;
        }
    }

    WallCensus {
        pages: occupied,
        walls,
        opaque_blocks,
        non_air_blocks,
    }
}

/// The production `PageGraph` census, when the `gpu` feature makes it reachable.
///
/// Returns `(occupied pages, wall pages)` from `cull::PageGraph::wall_summary`,
/// which is the definition the recorded `wallPages` rows use.
#[cfg(feature = "gpu")]
pub fn production_census(scene: &blockscope_scene::Scene) -> (u64, u64) {
    let (occupied, walls) = crate::rasterizer::production_wall_summary(scene);
    (occupied as u64, walls as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn a_single_page_of_solid_stone_is_one_wall() {
        let scene = scene_of([16, 16, 16], &["minecraft:stone"], &vec![0u32; 4096]);
        let grid = Grid::new(&scene).expect("grid builds");
        let census = wall_census(&grid);
        assert_eq!(census.pages, 1, "one page holds geometry");
        assert_eq!(census.walls, 1, "every face is closed");
    }

    #[test]
    fn one_non_opaque_block_on_a_face_opens_it() {
        // Palette index 0 is glass and index 1 is stone; packed indices run x
        // fastest, then z, then y, so (8, 8, 8) is 8*256 + 8*16 + 8 = 2184.
        let mut values = vec![1u32; 4096];
        values[2184] = 0;
        let scene = scene_of(
            [16, 16, 16],
            &["minecraft:glass", "minecraft:stone"],
            &values,
        );
        let grid = Grid::new(&scene).expect("grid builds");
        assert_eq!(
            wall_census(&grid).walls,
            1,
            "an interior block opens no face"
        );

        // The same block on a corner touches three faces.
        let mut values = vec![1u32; 4096];
        values[0] = 0;
        let scene = scene_of(
            [16, 16, 16],
            &["minecraft:glass", "minecraft:stone"],
            &values,
        );
        let grid = Grid::new(&scene).expect("grid builds");
        let census = wall_census(&grid);
        assert_eq!(census.pages, 1);
        assert_eq!(census.walls, 0, "a corner block opens three faces");
    }

    #[test]
    fn a_page_of_pure_air_is_not_in_the_denominator() {
        let scene = scene_of([16, 16, 1], &["minecraft:air"], &vec![0u32; 256]);
        let grid = Grid::new(&scene).expect("grid builds");
        let census = wall_census(&grid);
        assert_eq!(census.pages, 0, "a page of air is not a page of geometry");
        assert_eq!(census.walls, 0);
    }

    #[test]
    fn the_wall_fraction_is_zero_rather_than_nan_with_no_pages() {
        let census = WallCensus {
            pages: 0,
            walls: 0,
            opaque_blocks: 0,
            non_air_blocks: 0,
        };
        assert_eq!(census.wall_fraction(), 0.0);
    }

    #[test]
    fn the_face_bits_follow_the_shared_offset_order() {
        // All stone except one air block at local (0, 0, 0), which opens the
        // three negative faces and leaves the positive ones closed.
        let mut values = vec![1u32; 4096];
        values[0] = 0;
        let scene = scene_of([16, 16, 16], &["minecraft:air", "minecraft:stone"], &values);
        let grid = Grid::new(&scene).expect("grid builds");
        let mut pages: HashMap<[i64; 3], u8> = HashMap::new();
        for (position, cell) in grid.iter() {
            let key = [
                position[0].div_euclid(PAGE),
                position[1].div_euclid(PAGE),
                position[2].div_euclid(PAGE),
            ];
            let closed = pages.entry(key).or_insert(ALL_CLOSED);
            if cell.flags & FLAG_OPAQUE == 0 {
                for (axis, coordinate) in position.iter().enumerate() {
                    let local = coordinate.rem_euclid(PAGE);
                    if local == 0 {
                        *closed &= !(1 << (axis * 2));
                    } else if local == PAGE - 1 {
                        *closed &= !(1 << (axis * 2 + 1));
                    }
                }
            }
        }
        // Bits 0, 2 and 4 (-x, -y, -z) are cleared; bits 1, 3 and 5 stay set.
        assert_eq!(
            pages[&[0, 0, 0]],
            0b10_1010,
            "the positive faces stayed closed"
        );
    }
}
