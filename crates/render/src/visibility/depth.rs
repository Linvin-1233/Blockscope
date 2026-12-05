//! Depth distribution along one axis.
//!
//! Two axes are available and they answer different questions, so the report
//! must name which one it used:
//!
//! - [`depth_distribution`] buckets by **camera-space depth**, `(p - c) · f`
//!   over every block's corners. This is the visibility question: does the
//!   visible set reach through the scene along the view direction?
//! - [`world_axis_distribution`] buckets by **world coordinate** along the
//!   dominant forward axis. It is a scene histogram and says nothing about
//!   visibility, because at yaw 45 / elevation 30 no world axis is the view
//!   direction.
//!
//! Three sequences are reported in both and they are never merged:
//!
//! - **attributed**: every quad the attribution placed in the bin, which is
//!   where the scene's geometry sits;
//! - **visible**: quads in blocks the camera draws, which is what survives the
//!   viewport test and occlusion;
//! - **submitted**: quads in non-empty face groups that pass `face_visible`, in
//!   drawn blocks, which is what the GPU receives.

use super::aggregate::Visibility;
use super::attribution::{Cell, FACE_GROUP_COUNT, face_visible};
use super::grid::Grid;
use crate::Camera;

/// One depth bin.
#[derive(Debug, Clone, Copy, Default)]
pub struct DepthBin {
    /// The bin's extent in the axis's own units: block coordinates for
    /// [`world_axis_distribution`], camera-space depth units for
    /// [`depth_distribution`].
    pub lo: f64,
    pub hi: f64,
    /// Quads in every block in the bin.
    pub attributed: u64,
    /// Quads in blocks the camera draws.
    pub visible: u64,
    /// Quads the GPU receives from drawn blocks in the bin.
    pub submitted: u64,
}

/// The depth distribution for one camera.
pub struct DepthDistribution {
    /// The world axis with the largest `|forward|` component; ties go to the
    /// lowest index, so the choice is deterministic. Only meaningful for
    /// [`world_axis_distribution`].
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

fn dot(left: [f64; 3], right: [f64; 3]) -> f64 {
    left[0] * right[0] + left[1] * right[1] + left[2] * right[2]
}

fn add_block(bins: &mut [DepthBin], index: usize, cell: &Cell, drawn: bool, forward: [f64; 3]) {
    let bin = &mut bins[index];
    let quads = u64::from(cell.quads());
    bin.attributed += quads;
    if !drawn {
        return;
    }
    bin.visible += quads;
    for group in 0..FACE_GROUP_COUNT {
        let count = cell.face_quads_in(group);
        if count > 0 && face_visible(group, forward) {
            bin.submitted += u64::from(count);
        }
    }
}

fn dominant_axis(forward: [f64; 3]) -> usize {
    let mut axis = 0;
    for candidate in 1..3 {
        if forward[candidate].abs() > forward[axis].abs() {
            axis = candidate;
        }
    }
    axis
}

/// Mean of a block's eight corners' `(p - center) · forward`, which is what sorts
/// it in front of or behind another block for this camera.
fn block_depth(position: [i64; 3], center: [f64; 3], forward: [f64; 3]) -> f64 {
    let mut sum = 0.0;
    for corner in 0..8 {
        let mut world = [0f64; 3];
        for axis in 0..3 {
            world[axis] = position[axis] as f64 + if (corner >> axis) & 1 == 1 { 1.0 } else { 0.0 };
        }
        sum += dot(
            [
                world[0] - center[0],
                world[1] - center[1],
                world[2] - center[2],
            ],
            forward,
        );
    }
    sum / 8.0
}

/// Bucket every block by **camera-space depth**.
///
/// The bins are equal-width from the nearest to the farthest block, so every
/// sequence uses the same boundaries and every block lands in exactly one bin.
pub fn depth_distribution(
    grid: &Grid,
    visibility: &Visibility,
    camera: &Camera,
    bins: usize,
) -> DepthDistribution {
    let forward = camera.forward();
    let center = camera.center();
    let axis = dominant_axis(forward);

    let mut depths = Vec::with_capacity(grid.cell_count());
    let (mut near, mut far) = (f64::INFINITY, f64::NEG_INFINITY);
    for (position, _) in grid.iter() {
        let depth = block_depth(position, center, forward);
        near = near.min(depth);
        far = far.max(depth);
        depths.push(depth);
    }
    let span = (far - near).max(1e-9);
    let bins = bins.max(1);

    let mut out = vec![DepthBin::default(); bins];
    for (index, bin) in out.iter_mut().enumerate() {
        bin.lo = near + span * index as f64 / bins as f64;
        bin.hi = near + span * (index as f64 + 1.0) / bins as f64;
    }
    let bin_of = |depth: f64| {
        (((depth - near) / span) * bins as f64)
            .floor()
            .clamp(0.0, bins as f64 - 1.0) as usize
    };

    for (index, (_, cell)) in grid.iter().enumerate() {
        add_block(
            &mut out,
            bin_of(depths[index]),
            &cell,
            visibility.visible[index],
            forward,
        );
    }

    DepthDistribution { axis, bins: out }
}

/// Bucket every block by world coordinate along `axis`, or along the dominant
/// forward axis when `axis` is `None`.
///
/// This is a scene histogram. It does not answer a visibility question, because
/// a world axis is not the view direction once the camera turns.
pub fn world_axis_distribution(
    grid: &Grid,
    visibility: &Visibility,
    camera: &Camera,
    bins: usize,
    axis: Option<usize>,
) -> DepthDistribution {
    let forward = camera.forward();
    let axis = axis.unwrap_or_else(|| dominant_axis(forward)).min(2);
    let min = grid.min();
    let size = grid.size();
    let extent = size[axis].max(1) as u64;
    let bins = bins.max(1).min(extent as usize);

    let mut out = vec![DepthBin::default(); bins];
    for (index, bin) in out.iter_mut().enumerate() {
        let lo = index as u64 * extent / bins as u64;
        let hi = (((index as u64 + 1) * extent / bins as u64) as i64 - 1).max(lo as i64);
        *bin = DepthBin {
            lo: (min[axis] + lo as i64) as f64,
            hi: (min[axis] + hi) as f64,
            ..DepthBin::default()
        };
    }

    for (index, (position, cell)) in grid.iter().enumerate() {
        let layer = (position[axis] - min[axis]).max(0) as u64;
        let bin = ((layer * bins as u64) / extent).min(bins as u64 - 1) as usize;
        add_block(&mut out, bin, &cell, visibility.visible[index], forward);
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

    fn scene_of(size: [u32; 3], names: &[&str], values: &[u32]) -> Scene {
        let palette: Vec<BlockStateKey> = names.iter().map(|name| state(name)).collect();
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

    fn prepared(yaw: f32, elevation: f32) -> (Grid, Visibility, Camera) {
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
    fn the_world_axis_bins_partition_the_grid_extent() {
        let (grid, seen, camera) = prepared(45.0, 30.0);
        // The scene is 4 blocks deep, so 8 requested bins clamp to 4: a bin has
        // to cover at least one layer.
        let distribution = world_axis_distribution(&grid, &seen, &camera, 8, None);
        assert_eq!(distribution.bins.len(), 4, "bins clamp to the layer count");
        for pair in distribution.bins.windows(2) {
            assert_eq!(pair[1].lo, pair[0].hi + 1.0, "bins must be contiguous");
        }
        let min = grid.min()[distribution.axis] as f64;
        let max = (grid.min()[distribution.axis] + grid.size()[distribution.axis] - 1) as f64;
        assert_eq!(distribution.bins[0].lo, min);
        assert_eq!(distribution.bins[3].hi, max);
    }

    #[test]
    fn the_camera_depth_bins_are_contiguous_and_span_the_scene() {
        let (grid, seen, camera) = prepared(45.0, 30.0);
        let distribution = depth_distribution(&grid, &seen, &camera, 8);
        assert_eq!(distribution.bins.len(), 8);
        for pair in distribution.bins.windows(2) {
            assert_eq!(pair[1].lo, pair[0].hi, "bins must share boundaries");
        }
        let center = camera.center();
        let forward = camera.forward();
        let mut near = f64::INFINITY;
        let mut far = f64::NEG_INFINITY;
        for (position, _) in grid.iter() {
            let depth = block_depth(position, center, forward);
            near = near.min(depth);
            far = far.max(depth);
        }
        assert!((distribution.bins[0].lo - near).abs() < 1e-9);
        assert!((distribution.bins[7].hi - far).abs() < 1e-9);
    }

    #[test]
    fn camera_space_depth_is_not_world_x_for_a_turned_camera() {
        let (grid, seen, camera) = prepared(45.0, 30.0);
        let camera_space = depth_distribution(&grid, &seen, &camera, 4);
        let world_x = world_axis_distribution(&grid, &seen, &camera, 4, Some(0));
        assert_ne!(
            camera_space.bins[0].hi, world_x.bins[0].hi,
            "yaw 45 must not put world x on the view direction"
        );
        assert_eq!(world_x.axis, 0, "the explicit axis is what is used");
    }

    #[test]
    fn the_three_sequences_never_increase_along_the_pipeline() {
        let (grid, seen, camera) = prepared(120.0, 55.0);
        for distribution in [
            depth_distribution(&grid, &seen, &camera, 8),
            world_axis_distribution(&grid, &seen, &camera, 8, None),
        ] {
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
    }

    #[test]
    fn the_dominant_world_axis_breaks_ties_toward_the_lowest_index() {
        // x and z tie at 0.612 for yaw 45 / elevation 30.
        let (grid, seen, camera) = prepared(45.0, 30.0);
        let distribution = world_axis_distribution(&grid, &seen, &camera, 4, None);
        assert_eq!(distribution.axis, 0, "a tie must be deterministic");
    }
}
