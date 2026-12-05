//! Depth distribution along the camera's dominant view axis.
//!
//! Three sequences are reported and they answer different questions, so they are
//! never merged:
//!
//! - **attributed**: every quad the attribution placed in the bin, which is
//!   where the scene's geometry sits along the view axis;
//! - **visible**: quads in blocks the camera draws, which is what survives the
//!   viewport test and occlusion;
//! - **submitted**: quads in non-empty face groups that pass `face_visible`, in
//!   drawn blocks, which is what the GPU receives.
//!
//! A report that showed only one of the three would hide whether a depth gap
//! comes from the scene, from culling, or from the backface drop.

use super::aggregate::Visibility;
use super::attribution::FACE_GROUP_COUNT;
use super::grid::Grid;

/// One depth bin.
#[derive(Debug, Clone, Copy, Default)]
pub struct DepthBin {
    /// Inclusive block-coordinate range along the dominant axis.
    pub lo: i64,
    pub hi: i64,
    /// Quads in every block in the bin.
    pub attributed: u64,
    /// Quads in blocks the camera draws.
    pub visible: u64,
    /// Quads the GPU receives from drawn blocks in the bin.
    pub submitted: u64,
}

/// The depth distribution for one camera.
pub struct DepthDistribution {
    /// The axis with the largest `|forward|` component; ties go to the lowest
    /// index, so the choice is deterministic.
    pub axis: usize,
    pub bins: Vec<DepthBin>,
}

impl DepthDistribution {
    /// The three sequences' totals.
    pub fn totals(&self) -> (u64, u64, u64) {
        self.bins.iter().fold((0, 0, 0), |acc, bin| {
            (
                acc.0 + bin.attributed,
                acc.1 + bin.visible,
                acc.2 + bin.submitted,
            )
        })
    }
}

/// Bucket every block by its layer along the dominant view axis.
///
/// The bins are equal-width over the grid's extent on that axis, so a bin's
/// range is derived from the grid and not from the data.
pub fn depth_distribution(
    grid: &Grid,
    visibility: &Visibility,
    forward: [f64; 3],
    bins: usize,
) -> DepthDistribution {
    let mut axis = 0;
    for candidate in 1..3 {
        if forward[candidate].abs() > forward[axis].abs() {
            axis = candidate;
        }
    }
    let min = grid.min();
    let size = grid.size();
    let extent = size[axis].max(1) as u64;
    // A bin has to cover at least one layer, so the requested count is clamped
    // to the extent. Asking for more bins than layers would otherwise collapse
    // several bins onto the same layer and make the ranges overlap.
    let bins = bins.max(1).min(extent as usize);

    let mut out = vec![DepthBin::default(); bins];
    for (index, bin) in out.iter_mut().enumerate() {
        let lo = (index as u64 * extent / bins as u64) as i64;
        let hi = (((index as u64 + 1) * extent / bins as u64) as i64 - 1).max(lo);
        *bin = DepthBin {
            lo: min[axis] + lo,
            hi: min[axis] + hi,
            ..DepthBin::default()
        };
    }

    for (index, (position, cell)) in grid.iter().enumerate() {
        let layer = (position[axis] - min[axis]).max(0) as u64;
        let bin_index = ((layer * bins as u64) / extent).min(bins as u64 - 1) as usize;
        let bin = &mut out[bin_index];
        bin.attributed += u64::from(cell.quads());
        if !visibility.visible[index] {
            continue;
        }
        bin.visible += u64::from(cell.quads());
        for group in 0..FACE_GROUP_COUNT {
            let count = cell.face_quads_in(group);
            if count > 0 && super::attribution::face_visible(group, forward) {
                bin.submitted += u64::from(count);
            }
        }
    }

    DepthDistribution { axis, bins: out }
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

    fn prepared(yaw: f32, elevation: f32) -> (Grid, Visibility, crate::Camera) {
        let names = ["minecraft:stone", "minecraft:glass", "minecraft:air"];
        let values: Vec<u32> = (0..64).map(|index| (index % names.len()) as u32).collect();
        let scene = scene_of([4, 4, 4], &names, &values);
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
    fn the_bins_partition_the_grid_extent() {
        let (grid, seen, camera) = prepared(45.0, 30.0);
        // The scene is 4 blocks deep, so 8 requested bins clamp to 4: a bin has
        // to cover at least one layer.
        let distribution = depth_distribution(&grid, &seen, camera.forward(), 8);
        assert_eq!(distribution.bins.len(), 4, "bins clamp to the layer count");
        // The bins are contiguous and cover the axis with no gap and no overlap.
        for pair in distribution.bins.windows(2) {
            assert_eq!(pair[1].lo, pair[0].hi + 1, "bins must be contiguous");
        }
        let min = grid.min()[distribution.axis];
        let max = grid.min()[distribution.axis] + grid.size()[distribution.axis] - 1;
        assert_eq!(distribution.bins[0].lo, min);
        assert_eq!(distribution.bins[3].hi, max);
    }

    #[test]
    fn the_three_sequences_never_increase_along_the_pipeline() {
        let (grid, seen, camera) = prepared(120.0, 55.0);
        let distribution = depth_distribution(&grid, &seen, camera.forward(), 8);
        let (attributed, visible, submitted) = distribution.totals();
        assert!(attributed > 0, "the scene meshed nothing");
        assert!(
            visible <= attributed,
            "visible {visible} exceeds attributed {attributed}"
        );
        assert!(
            submitted <= visible,
            "submitted {submitted} exceeds visible {visible}"
        );
        for bin in &distribution.bins {
            assert!(bin.visible <= bin.attributed, "bin {bin:?}");
            assert!(bin.submitted <= bin.visible, "bin {bin:?}");
        }
    }

    #[test]
    fn the_dominant_axis_breaks_ties_toward_the_lowest_index() {
        // x and z tie at 0.612 for yaw 45 / elevation 30.
        let (grid, seen, _) = prepared(45.0, 30.0);
        let distribution = depth_distribution(&grid, &seen, [0.612, -0.5, 0.612], 4);
        assert_eq!(distribution.axis, 0, "a tie must be deterministic");
    }
}
