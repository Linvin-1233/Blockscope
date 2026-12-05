//! Dense occluder grid over a scene's bounds.

use super::attribution::Cell;
use crate::occluder::classify;
use blockscope_mesh::ColorBlockCatalog;
use blockscope_scene::Scene;

/// The block holds something other than air.
pub const FLAG_NON_AIR: u8 = 1 << 0;
/// The block is an opaque full cube, so it can occlude.
pub const FLAG_OPAQUE: u8 = 1 << 1;
/// The block renders in the cutout layer.
pub const FLAG_CUTOUT: u8 = 1 << 2;
/// The block renders in the translucent layer.
pub const FLAG_TRANSLUCENT: u8 = 1 << 3;
/// The colour catalogue has no model for this state, so the diagnostic cannot
/// say what the block looks like. Such a block is never an occluder.
pub const FLAG_UNKNOWN: u8 = 1 << 4;
/// Internal: a region has already written this cell.
const FLAG_WRITTEN: u8 = 1 << 5;

/// One [`Cell`] per block over the scene's bounds.
///
/// The flags come from `crate::occluder::classify`, the same classification the
/// shipped page graph uses, so the diagnostic's numbers stay comparable with
/// `wallPages`.
pub struct Grid {
    min: [i64; 3],
    size: [i64; 3],
    cells: Vec<Cell>,
}

impl Grid {
    /// Build the grid with the default cell allocation budget.
    pub fn new(scene: &Scene) -> Result<Self, String> {
        Self::new_with_limit(scene, super::memory::DEFAULT_MAX_CELLS)
    }

    /// Build the grid, refusing before allocation when it would exceed
    /// `max_cells`.
    ///
    /// The limit bounds the `Cell` array only: it is a cell allocation budget,
    /// not a cap on the process or on the diagnostic's other containers.
    pub fn new_with_limit(scene: &Scene, max_cells: usize) -> Result<Self, String> {
        let min = scene.bounds.min;
        let max_exclusive = scene.bounds.max_exclusive;
        let mut size = [0i64; 3];
        for axis in 0..3 {
            size[axis] = max_exclusive[axis]
                .checked_sub(min[axis])
                .ok_or_else(|| format!("scene bounds overflow on axis {axis}"))?;
            if size[axis] <= 0 {
                return Err(format!("scene bounds are empty on axis {axis}"));
            }
        }
        let count = size
            .iter()
            .try_fold(1i64, |total, value| total.checked_mul(*value))
            .ok_or_else(|| "scene cell count overflows i64".to_string())?;
        let count =
            usize::try_from(count).map_err(|_| "scene cell count exceeds usize".to_string())?;
        // Checked before the allocation, so an oversized scene is a refusal
        // rather than a failed allocation.
        if count > max_cells {
            return Err(format!(
                "scene needs {count} cells, above the {max_cells} cell allocation budget"
            ));
        }
        let mut cells = vec![Cell::default(); count];

        let catalog = ColorBlockCatalog::default();
        for region in &scene.regions {
            let mut palette_flags = Vec::with_capacity(region.palette.len());
            for state in &region.palette {
                let class = classify(&catalog, state);
                let mut flags = u8::from(class.non_air);
                if class.opaque {
                    flags |= FLAG_OPAQUE;
                }
                if class.cutout {
                    flags |= FLAG_CUTOUT;
                }
                if class.translucent {
                    flags |= FLAG_TRANSLUCENT;
                }
                if class.non_air && !class.known {
                    flags |= FLAG_UNKNOWN;
                }
                palette_flags.push(flags);
            }

            let [size_x, size_y, size_z] = region.size;
            if size_x == 0 || size_y == 0 || size_z == 0 {
                continue;
            }
            // Packed indices run x fastest, then z, then y.
            let mut values = region.states.iter();
            for local_y in 0..i64::from(size_y) {
                for local_z in 0..i64::from(size_z) {
                    for local_x in 0..i64::from(size_x) {
                        let Some(value) = values.next() else {
                            break;
                        };
                        let Some(&flags) = palette_flags.get(value as usize) else {
                            continue;
                        };
                        let world = [
                            region.origin[0] + local_x,
                            region.origin[1] + local_y,
                            region.origin[2] + local_z,
                        ];
                        let Some(index) = Self::index_of(min, size, world) else {
                            continue;
                        };
                        let existing = cells[index].flags;
                        cells[index].flags = if existing & FLAG_WRITTEN == 0 {
                            flags | FLAG_WRITTEN
                        } else {
                            // A block two regions both cover is an occluder only
                            // when both agree, so no region can invent one.
                            (existing & !FLAG_OPAQUE)
                                | (existing & flags & FLAG_OPAQUE)
                                | FLAG_WRITTEN
                        };
                    }
                }
            }
        }

        Ok(Self { min, size, cells })
    }

    /// Cell index for a world position, or `None` outside the grid. The layout
    /// is x fastest, then z, then y.
    pub(crate) fn index_of(min: [i64; 3], size: [i64; 3], world: [i64; 3]) -> Option<usize> {
        let mut local = [0i64; 3];
        for axis in 0..3 {
            local[axis] = world[axis].checked_sub(min[axis])?;
            if local[axis] < 0 || local[axis] >= size[axis] {
                return None;
            }
        }
        let index = (local[1] * size[2] + local[2]) * size[0] + local[0];
        usize::try_from(index).ok()
    }

    pub fn min(&self) -> [i64; 3] {
        self.min
    }

    pub fn size(&self) -> [i64; 3] {
        self.size
    }

    pub fn cell_count(&self) -> usize {
        self.cells.len()
    }

    /// Capacity of the cell array, which is what memory accounting charges.
    pub fn capacity(&self) -> usize {
        self.cells.capacity()
    }

    /// Logical capacity of the cell array: `capacity * size_of::<Cell>()`.
    pub fn logical_bytes(&self) -> u64 {
        crate::visibility::memory::logical_bytes_of::<Cell>(self.cells.capacity())
    }

    pub fn cell(&self, world: [i64; 3]) -> Option<&Cell> {
        Self::index_of(self.min, self.size, world).map(|index| &self.cells[index])
    }

    pub fn cell_mut(&mut self, world: [i64; 3]) -> Option<&mut Cell> {
        Self::index_of(self.min, self.size, world).map(|index| &mut self.cells[index])
    }

    /// Every cell with its world position, in x-fastest, then z, then y order.
    pub fn iter(&self) -> impl Iterator<Item = ([i64; 3], Cell)> + '_ {
        let [size_x, size_y, size_z] = self.size;
        let min = self.min;
        let count = (size_x * size_y * size_z) as usize;
        (0..count).map(move |index| {
            let index = index as i64;
            let x = index % size_x;
            let z = (index / size_x) % size_z;
            let y = index / (size_x * size_z);
            (
                [min[0] + x, min[1] + y, min[2] + z],
                self.cells[index as usize],
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_mesh::{BlockCatalog, ColorBlockCatalog, RenderLayer};
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
    use std::collections::BTreeMap;

    fn state(name: &str) -> BlockStateKey {
        BlockStateKey::new(name, BTreeMap::new())
    }

    fn region_of(origin: [i64; 3], size: [u32; 3], palette: &[&str], values: &[u32]) -> Region {
        let palette: Vec<BlockStateKey> = palette.iter().map(|name| state(name)).collect();
        let bits = PackedIndices::bits_for_palette(palette.len());
        let states = PackedIndices::from_values(bits, values).expect("indices fit the palette");
        Region {
            name: "test".to_string(),
            origin,
            size,
            data_version: 3700,
            palette,
            states,
            block_entities: Vec::new(),
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }
    }

    /// One region whose blocks are `values` in x-fastest, then z, then y order.
    fn scene_of(origin: [i64; 3], size: [u32; 3], palette: &[&str], values: &[u32]) -> Scene {
        scene_from(vec![region_of(origin, size, palette, values)])
    }

    fn scene_from(regions: Vec<Region>) -> Scene {
        Scene::new(
            SceneMetadata {
                litematic_version: 7,
                minecraft_data_version: 3700,
                ..Default::default()
            },
            regions,
            Vec::new(),
        )
        .expect("test scene is valid")
    }

    #[test]
    fn grid_flags_match_the_catalog_for_every_block() {
        let names = [
            "minecraft:stone",
            "minecraft:glass",
            "minecraft:air",
            "minecraft:oak_leaves",
        ];
        let scene = scene_of([0, 0, 0], [4, 1, 1], &names, &[0, 1, 2, 3]);
        let grid = Grid::new(&scene).expect("grid builds");
        let catalog = ColorBlockCatalog::default();

        for (index, name) in names.iter().enumerate() {
            let cell = grid.cell([index as i64, 0, 0]).expect("cell exists");
            let key = state(name);
            let resolved = catalog.resolve(&key);
            let non_air = !key.is_air();
            assert_eq!(
                cell.flags & FLAG_NON_AIR != 0,
                non_air,
                "non_air flag for {name}"
            );
            assert_eq!(
                cell.flags & FLAG_OPAQUE != 0,
                non_air && resolved.occludes(),
                "opaque flag for {name}"
            );
            assert_eq!(
                cell.flags & FLAG_CUTOUT != 0,
                non_air && resolved.layer == RenderLayer::Cutout,
                "cutout flag for {name}"
            );
            assert_eq!(
                cell.flags & FLAG_TRANSLUCENT != 0,
                non_air && resolved.layer == RenderLayer::Translucent,
                "translucent flag for {name}"
            );
        }
    }

    #[test]
    fn a_scene_above_the_cell_budget_is_refused_before_allocating() {
        let scene = scene_of([0, 0, 0], [11, 1, 1], &["minecraft:stone"], &[0; 11]);
        let error = match Grid::new_with_limit(&scene, 10) {
            Ok(_) => panic!("ten cells cannot hold eleven"),
            Err(error) => error,
        };
        assert!(error.contains("11 cells"), "{error}");
        assert!(error.contains("10 cell allocation budget"), "{error}");
        // The same scene fits once the budget covers it.
        assert!(Grid::new_with_limit(&scene, 11).is_ok());
    }

    #[test]
    fn the_default_budget_admits_a_two_hundred_eleven_cube() {
        // 211^3 is the size class the diagnostic targets, so the default cap has
        // to admit it.
        assert!(
            (211usize).pow(3) <= crate::visibility::memory::DEFAULT_MAX_CELLS,
            "the default cap must admit 211^3 cells"
        );
    }

    #[test]
    fn stone_occludes_and_air_does_not() {
        let scene = scene_of(
            [0, 0, 0],
            [2, 1, 1],
            &["minecraft:stone", "minecraft:air"],
            &[0, 1],
        );
        let grid = Grid::new(&scene).expect("grid builds");
        assert_ne!(grid.cell([0, 0, 0]).expect("cell").flags & FLAG_OPAQUE, 0);
        assert_eq!(
            grid.cell([1, 0, 0]).expect("cell").flags & (FLAG_OPAQUE | FLAG_NON_AIR),
            0
        );
    }

    #[test]
    fn cells_are_addressed_in_world_coordinates() {
        let scene = scene_of([-2, 0, 0], [2, 1, 1], &["minecraft:stone"], &[0, 0]);
        let grid = Grid::new(&scene).expect("grid builds");
        assert_eq!(grid.min(), [-2, 0, 0]);
        assert_eq!(grid.size(), [2, 1, 1]);
        assert_eq!(grid.cell_count(), 2);
        assert!(grid.cell([-2, 0, 0]).is_some());
        assert!(grid.cell([-1, 0, 0]).is_some());
        assert!(grid.cell([0, 0, 0]).is_none());
        assert!(grid.cell([-3, 0, 0]).is_none());
    }

    #[test]
    fn a_block_written_by_two_regions_is_never_an_invented_occluder() {
        // Region A covers x 0..2 with stone; region B covers x 1..3 with glass.
        // The shared cell at x = 1 must not be an occluder just because one of
        // the two regions says it is.
        let scene = scene_from(vec![
            region_of([0, 0, 0], [2, 1, 1], &["minecraft:stone"], &[0, 0]),
            region_of([1, 0, 0], [2, 1, 1], &["minecraft:glass"], &[0, 0]),
        ]);
        let grid = Grid::new(&scene).expect("grid builds");
        assert_ne!(grid.cell([0, 0, 0]).expect("cell").flags & FLAG_OPAQUE, 0);
        assert_eq!(grid.cell([1, 0, 0]).expect("cell").flags & FLAG_OPAQUE, 0);
        assert_ne!(grid.cell([1, 0, 0]).expect("cell").flags & FLAG_NON_AIR, 0);
    }
}
