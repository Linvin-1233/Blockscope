//! Conservative ray-occlusion test over a dense occluder grid.
//!
//! The camera is orthographic, so the rays are a 2D lattice over the plane
//! spanned by the camera's right and up vectors. A buffer cell is *covered*
//! when every one of its sub-samples has a ray that enters an occluder, and its
//! `first_block` depth is the largest of those occluders' far depths. A block
//! is hidden when every buffer cell its footprint touches is covered strictly
//! in front of the block's nearest depth.
//!
//! The residual error is a gap between sub-samples: a ray through a gap
//! narrower than `sample_spacing / sub_samples` can be missed. **This is a
//! sampling test with a bounded error, not a conservativeness guarantee.** The
//! oracle in the tests measures that error: at the validated default it
//! measures zero on the current test set, and coarser lattices are known to
//! make false culls, one of which is pinned as a regression fixture. "Zero
//! false culls on the current oracle set" and "provably conservative" are
//! different claims, and every report must say which one it is making.

use super::grid::{FLAG_CUTOUT, FLAG_OPAQUE, FLAG_TRANSLUCENT, Grid};
use crate::Camera;

/// Which blocks count as occluders.
///
/// Only [`OccluderSet::Opaque`] is the production predicate. The other two are
/// **counterfactual sensitivity probes**: a cutout block has alpha holes and a
/// translucent block is see-through, so treating either as an occluder hides
/// geometry a viewer can genuinely see. They exist to measure how much occlusion
/// the conservative predicate gives up, not to propose a policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OccluderSet {
    /// Opaque full cubes only. The production predicate and the page graph's
    /// rule.
    Opaque,
    /// Opaque plus cutout, as a relaxation probe.
    OpaqueCutout,
    /// Opaque plus cutout plus translucent, as the loosest probe.
    OpaqueCutoutTranslucent,
}

impl OccluderSet {
    pub const ALL: [Self; 3] = [
        Self::Opaque,
        Self::OpaqueCutout,
        Self::OpaqueCutoutTranslucent,
    ];

    pub fn mask(self) -> u8 {
        match self {
            Self::Opaque => FLAG_OPAQUE,
            Self::OpaqueCutout => FLAG_OPAQUE | FLAG_CUTOUT,
            Self::OpaqueCutoutTranslucent => FLAG_OPAQUE | FLAG_CUTOUT | FLAG_TRANSLUCENT,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Opaque => "opaque",
            Self::OpaqueCutout => "opaque+cutout",
            Self::OpaqueCutoutTranslucent => "opaque+cutout+translucent",
        }
    }

    /// Whether this set is a counterfactual probe rather than the production
    /// predicate. The report must say so on every row it prints.
    pub fn is_counterfactual(self) -> bool {
        !matches!(self, Self::Opaque)
    }
}

/// Depth storage and comparison precision for the coverage buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepthPrecision {
    /// The main path: sub-sample depths and the hidden comparison round-trip
    /// through `f32`.
    F32,
    /// The reference path: everything stays `f64`. Slower and twice the buffer
    /// memory; it exists to measure what `f32` costs in wrong culls.
    F64,
}

/// Lattice resolution of the coverage buffer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoverageOptions {
    /// Buffer cell size in world units.
    pub sample_spacing: f64,
    /// Sub-samples per buffer cell edge.
    pub sub_samples: usize,
    /// Precision of the stored depths and of the hidden comparison.
    pub depth_precision: DepthPrecision,
}

impl CoverageOptions {
    /// The validated default: 0.5 world units per cell with 4 sub-samples, so
    /// the sub-sample spacing is 0.125, on the `f32` main path. This is the
    /// resolution the oracle measures zero false culls at on the current test
    /// set.
    pub const VALIDATED: Self = Self {
        sample_spacing: 0.5,
        sub_samples: 4,
        depth_precision: DepthPrecision::F32,
    };

    /// An optional finer configuration, sub-sample spacing 0.0625, at four times
    /// the buffer memory. Not the default: the validated default already
    /// measures zero false culls on the current test set, and this one has not
    /// been measured on a real scene.
    pub const EXPERIMENTAL_FINE: Self = Self {
        sample_spacing: 0.25,
        sub_samples: 4,
        depth_precision: DepthPrecision::F32,
    };
}

impl Default for CoverageOptions {
    fn default() -> Self {
        Self::VALIDATED
    }
}

/// Upper bound on coverage samples, so a huge scene fails loudly instead of
/// allocating gigabytes. 2^28 `f32` samples is 1 GiB.
const MAX_COVERAGE_SAMPLES: usize = 1 << 28;

/// The interval a ray spends inside an axis-aligned box, or `None` when it
/// misses. Touching a face counts as a hit, so `t_enter == t_exit` is possible.
pub fn ray_box_interval(
    origin: [f64; 3],
    dir: [f64; 3],
    min: [f64; 3],
    max: [f64; 3],
) -> Option<(f64, f64)> {
    let mut t_enter = f64::NEG_INFINITY;
    let mut t_exit = f64::INFINITY;
    for axis in 0..3 {
        if dir[axis].abs() < 1e-12 {
            if origin[axis] < min[axis] || origin[axis] > max[axis] {
                return None;
            }
        } else {
            let inverse = 1.0 / dir[axis];
            let a = (min[axis] - origin[axis]) * inverse;
            let b = (max[axis] - origin[axis]) * inverse;
            t_enter = t_enter.max(a.min(b));
            t_exit = t_exit.min(a.max(b));
        }
    }
    if t_enter <= t_exit {
        Some((t_enter, t_exit))
    } else {
        None
    }
}

fn dot(left: [f64; 3], right: [f64; 3]) -> f64 {
    left[0] * right[0] + left[1] * right[1] + left[2] * right[2]
}

fn sub(left: [f64; 3], right: [f64; 3]) -> [f64; 3] {
    [left[0] - right[0], left[1] - right[1], left[2] - right[2]]
}

fn add(left: [f64; 3], right: [f64; 3]) -> [f64; 3] {
    [left[0] + right[0], left[1] + right[1], left[2] + right[2]]
}

fn scale(value: [f64; 3], factor: f64) -> [f64; 3] {
    [value[0] * factor, value[1] * factor, value[2] * factor]
}

/// The eight corners of a box, as world positions.
fn box_corners(min: [f64; 3], max: [f64; 3]) -> [[f64; 3]; 8] {
    let mut corners = [[0.0; 3]; 8];
    for (index, corner) in corners.iter_mut().enumerate() {
        for axis in 0..3 {
            corner[axis] = if (index >> axis) & 1 == 1 {
                max[axis]
            } else {
                min[axis]
            };
        }
    }
    corners
}

/// The eight corners of a block, as world positions.
fn block_corners(block: [i64; 3]) -> [[f64; 3]; 8] {
    let min = [block[0] as f64, block[1] as f64, block[2] as f64];
    box_corners(min, [min[0] + 1.0, min[1] + 1.0, min[2] + 1.0])
}

/// A block's extent in the camera's plane and along its view axis: the nearest
/// depth, and the `(u, v)` bounding rectangle of its projection.
struct Extent {
    near: f64,
    u_lo: f64,
    u_hi: f64,
    v_lo: f64,
    v_hi: f64,
}

/// Coverage buffer for one camera.
pub struct Coverage {
    camera: Camera,
    right: [f64; 3],
    up: [f64; 3],
    forward: [f64; 3],
    reference: [f64; 3],
    u_min: f64,
    v_min: f64,
    spacing: f64,
    cells_u: usize,
    cells_v: usize,
    first_block: Vec<f64>,
    precision: DepthPrecision,
    eps: f64,
}

impl Coverage {
    /// Build the buffer for `camera` over `grid`, with the production occluder
    /// predicate.
    pub fn new(grid: &Grid, camera: &Camera, options: CoverageOptions) -> Result<Self, String> {
        Self::new_with_occluders(grid, camera, options, OccluderSet::Opaque)
    }

    /// Build the buffer with an explicit occluder set.
    ///
    /// Anything except [`OccluderSet::Opaque`] is a counterfactual probe; see
    /// that type.
    pub fn new_with_occluders(
        grid: &Grid,
        camera: &Camera,
        options: CoverageOptions,
        occluders: OccluderSet,
    ) -> Result<Self, String> {
        if !options.sample_spacing.is_finite() || options.sample_spacing <= 0.0 {
            return Err("sample spacing must be a positive finite number".to_string());
        }
        if options.sub_samples == 0 {
            return Err("sub-samples must be at least one".to_string());
        }

        let right = camera.right();
        let up = camera.up();
        let forward = camera.forward();
        let reference = camera.center();

        let (mut u_min, mut u_max) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut v_min, mut v_max) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut d_min, mut d_max) = (f64::INFINITY, f64::NEG_INFINITY);
        let min = grid.min();
        let size = grid.size();
        let bounds_min = [min[0] as f64, min[1] as f64, min[2] as f64];
        let bounds_max = [
            (min[0] + size[0]) as f64,
            (min[1] + size[1]) as f64,
            (min[2] + size[2]) as f64,
        ];
        for corner in box_corners(bounds_min, bounds_max) {
            let relative = sub(corner, reference);
            let (u, v, d) = (
                dot(relative, right),
                dot(relative, up),
                dot(relative, forward),
            );
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
            d_min = d_min.min(d);
            d_max = d_max.max(d);
        }

        let spacing = options.sample_spacing;
        let sub_samples = options.sub_samples;
        let cells_u = ((u_max - u_min) / spacing).ceil().max(1.0) as usize;
        let cells_v = ((v_max - v_min) / spacing).ceil().max(1.0) as usize;
        let samples_u = cells_u * sub_samples;
        let samples_v = cells_v * sub_samples;
        let sample_count = samples_u
            .checked_mul(samples_v)
            .ok_or_else(|| "coverage sample count overflows".to_string())?;
        if sample_count > MAX_COVERAGE_SAMPLES {
            return Err(format!(
                "coverage needs {sample_count} samples, above the {MAX_COVERAGE_SAMPLES} limit"
            ));
        }

        // Rasterize every occluder into the sub-sample lattice: a sub-sample
        // records the far depth of the nearest occluder its ray enters.
        let sub_spacing = spacing / sub_samples as f64;
        let precision = options.depth_precision;
        let mut depth_min = vec![f64::INFINITY; sample_count];
        for (position, cell) in grid.iter() {
            if cell.flags & occluders.mask() == 0 {
                continue;
            }
            let box_min = [position[0] as f64, position[1] as f64, position[2] as f64];
            let box_max = [box_min[0] + 1.0, box_min[1] + 1.0, box_min[2] + 1.0];
            let (mut u_lo, mut u_hi) = (f64::INFINITY, f64::NEG_INFINITY);
            let (mut v_lo, mut v_hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for corner in block_corners(position) {
                let relative = sub(corner, reference);
                let u = dot(relative, right);
                let v = dot(relative, up);
                u_lo = u_lo.min(u);
                u_hi = u_hi.max(u);
                v_lo = v_lo.min(v);
                v_hi = v_hi.max(v);
            }
            let i0 = ((u_lo - u_min) / sub_spacing).floor().max(0.0) as usize;
            let i1 = ((u_hi - u_min) / sub_spacing)
                .ceil()
                .min((samples_u - 1) as f64) as usize;
            let j0 = ((v_lo - v_min) / sub_spacing).floor().max(0.0) as usize;
            let j1 = ((v_hi - v_min) / sub_spacing)
                .ceil()
                .min((samples_v - 1) as f64) as usize;
            for j in j0..=j1 {
                let v = v_min + j as f64 * sub_spacing;
                for i in i0..=i1 {
                    let u = u_min + i as f64 * sub_spacing;
                    let origin = add(reference, add(scale(right, u), scale(up, v)));
                    if let Some((_, exit)) = ray_box_interval(origin, forward, box_min, box_max) {
                        let index = j * samples_u + i;
                        // The `f32` path stores a rounded depth, which is where
                        // its precision loss actually comes from.
                        let exit = match precision {
                            DepthPrecision::F32 => f64::from(exit as f32),
                            DepthPrecision::F64 => exit,
                        };
                        if exit < depth_min[index] {
                            depth_min[index] = exit;
                        }
                    }
                }
            }
        }

        // A cell blocks only when every sub-sample is covered; its depth is the
        // worst of them, so an uncovered sub-sample makes it never block.
        let mut first_block = vec![f64::INFINITY; cells_u * cells_v];
        for cv in 0..cells_v {
            for cu in 0..cells_u {
                let mut worst = f64::NEG_INFINITY;
                for sj in 0..sub_samples {
                    for si in 0..sub_samples {
                        let index = (cv * sub_samples + sj) * samples_u + (cu * sub_samples + si);
                        worst = worst.max(depth_min[index]);
                    }
                }
                first_block[cv * cells_u + cu] = worst;
            }
        }

        let depth_span = d_max - d_min;
        let eps = (1e-3f64).max(depth_span * 1e-6);

        Ok(Self {
            camera: camera.clone(),
            right,
            up,
            forward,
            reference,
            u_min,
            v_min,
            spacing,
            cells_u,
            cells_v,
            first_block,
            precision,
            eps,
        })
    }

    fn extent(&self, block: [i64; 3]) -> Extent {
        let mut extent = Extent {
            near: f64::INFINITY,
            u_lo: f64::INFINITY,
            u_hi: f64::NEG_INFINITY,
            v_lo: f64::INFINITY,
            v_hi: f64::NEG_INFINITY,
        };
        for corner in block_corners(block) {
            let relative = sub(corner, self.reference);
            let u = dot(relative, self.right);
            let v = dot(relative, self.up);
            extent.near = extent.near.min(dot(relative, self.forward));
            extent.u_lo = extent.u_lo.min(u);
            extent.u_hi = extent.u_hi.max(u);
            extent.v_lo = extent.v_lo.min(v);
            extent.v_hi = extent.v_hi.max(v);
        }
        extent
    }

    /// Whether one buffer cell blocks a block whose nearest depth is `near`. A
    /// NaN depth compares false, so a cell with one is treated as not blocking,
    /// which is the conservative direction.
    fn cell_blocks(&self, index: usize, near: f64) -> bool {
        let first = self.first_block[index];
        match self.precision {
            DepthPrecision::F32 => {
                let first = first as f32;
                let near = near as f32;
                first < near - self.eps as f32
            }
            DepthPrecision::F64 => first < near - self.eps,
        }
    }

    /// The buffer cells a block's footprint touches, as an inclusive
    /// `(cu0, cu1, cv0, cv1)`.
    fn footprint(&self, extent: &Extent) -> (usize, usize, usize, usize) {
        let cell = |value: f64, origin: f64, count: usize| {
            ((value - origin) / self.spacing)
                .floor()
                .clamp(0.0, (count as f64 - 1.0).max(0.0)) as usize
        };
        (
            cell(extent.u_lo, self.u_min, self.cells_u),
            cell(extent.u_hi, self.u_min, self.cells_u),
            cell(extent.v_lo, self.v_min, self.cells_v),
            cell(extent.v_hi, self.v_min, self.cells_v),
        )
    }

    /// Whether every ray through the block's footprint is blocked strictly in
    /// front of the block's nearest depth.
    pub fn hidden(&self, block: [i64; 3]) -> bool {
        let extent = self.extent(block);
        let (cu0, cu1, cv0, cv1) = self.footprint(&extent);
        for cv in cv0..=cv1 {
            for cu in cu0..=cu1 {
                if !self.cell_blocks(cv * self.cells_u + cu, extent.near) {
                    return false;
                }
            }
        }
        true
    }

    /// Whether the block's projected box intersects the viewport.
    pub fn in_frustum(&self, block: [i64; 3], width: f64, height: f64) -> bool {
        let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
        for corner in block_corners(block) {
            let projected = self.camera.project(corner);
            min_x = min_x.min(projected[0]);
            max_x = max_x.max(projected[0]);
            min_y = min_y.min(projected[1]);
            max_y = max_y.max(projected[1]);
        }
        max_x >= 0.0 && min_x <= width && max_y >= 0.0 && min_y <= height
    }

    /// Whether the block is drawn: inside the viewport and not hidden.
    pub fn visible(&self, block: [i64; 3], width: f64, height: f64) -> bool {
        self.in_frustum(block, width, height) && !self.hidden(block)
    }

    /// Logical capacity of the coverage buffer.
    pub fn logical_bytes(&self) -> u64 {
        crate::visibility::memory::logical_bytes_of::<f64>(self.first_block.capacity())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RenderOptions;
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

    fn camera(scene: &Scene, yaw: f32, elevation: f32, zoom: Option<f64>) -> Camera {
        let options = RenderOptions {
            width: 256,
            height: 256,
            yaw,
            elevation,
            supersample: 1,
            camera_zoom: zoom,
            ..Default::default()
        };
        Camera::new(&scene.bounds, &options).expect("camera builds")
    }

    fn solid_cube(size: u32) -> Scene {
        let volume = (size * size * size) as usize;
        scene_of(
            [size, size, size],
            &["minecraft:stone"],
            &vec![0u32; volume],
        )
    }

    fn air_cube(size: u32) -> Scene {
        let volume = (size * size * size) as usize;
        scene_of([size, size, size], &["minecraft:air"], &vec![0u32; volume])
    }

    fn visible_blocks(grid: &Grid, coverage: &Coverage, width: f64, height: f64) -> Vec<[i64; 3]> {
        grid.iter()
            .map(|(position, _)| position)
            .filter(|position| coverage.visible(*position, width, height))
            .collect()
    }

    #[test]
    fn a_ray_reports_the_interval_it_spends_inside_a_unit_box() {
        let min = [0.0, 0.0, 0.0];
        let max = [1.0, 1.0, 1.0];

        let through = ray_box_interval([0.5, 0.5, 10.0], [0.0, 0.0, -1.0], min, max)
            .expect("a ray down the middle hits");
        assert!((through.0 - 9.0).abs() < 1e-12);
        assert!((through.1 - 10.0).abs() < 1e-12);

        assert!(
            ray_box_interval([2.0, 0.5, 10.0], [0.0, 0.0, -1.0], min, max).is_none(),
            "a ray parallel to the box and outside it misses"
        );

        let grazing = ray_box_interval([-5.0, 1.0, 0.5], [1.0, 0.0, 0.0], min, max)
            .expect("touching a face counts as a hit");
        assert!((grazing.0 - 5.0).abs() < 1e-12);
        assert!((grazing.1 - 6.0).abs() < 1e-12);

        assert!(
            ray_box_interval([-5.0, 1.5, 0.5], [1.0, 0.0, 0.0], min, max).is_none(),
            "a ray above the box misses"
        );
    }

    #[test]
    fn every_block_of_an_air_scene_is_visible() {
        let scene = air_cube(4);
        let grid = Grid::new(&scene).expect("grid builds");
        let camera = camera(&scene, 45.0, 30.0, None);
        let coverage =
            Coverage::new(&grid, &camera, CoverageOptions::default()).expect("coverage builds");
        assert_eq!(visible_blocks(&grid, &coverage, 256.0, 256.0).len(), 64);
    }

    #[test]
    fn a_solid_cube_shows_two_layers_from_an_axis_aligned_camera() {
        // Looking along -z, the nearest layer is z = 5. The layer behind it
        // shares a face with the occluder layer, so the conservative test's
        // strict margin keeps it; every deeper layer is hidden.
        let scene = solid_cube(6);
        let grid = Grid::new(&scene).expect("grid builds");
        let camera = camera(&scene, 0.0, 0.0, None);
        let coverage =
            Coverage::new(&grid, &camera, CoverageOptions::default()).expect("coverage builds");

        let visible = visible_blocks(&grid, &coverage, 256.0, 256.0);
        assert_eq!(visible.len(), 72, "two 6x6 layers");
        assert!(visible.iter().all(|block| block[2] >= 4));
        assert_eq!(
            visible.iter().filter(|block| block[2] == 5).count(),
            36,
            "the nearest layer is fully visible"
        );
    }

    #[test]
    fn a_block_outside_the_viewport_is_never_visible() {
        let scene = solid_cube(6);
        let grid = Grid::new(&scene).expect("grid builds");
        let camera = camera(&scene, 0.0, 0.0, Some(8.0));
        let coverage =
            Coverage::new(&grid, &camera, CoverageOptions::default()).expect("coverage builds");

        let outside: Vec<[i64; 3]> = grid
            .iter()
            .map(|(position, _)| position)
            .filter(|position| !coverage.in_frustum(*position, 256.0, 256.0))
            .collect();
        assert!(!outside.is_empty(), "an 8x zoom must crop the scene");
        for block in &outside {
            assert!(!coverage.visible(*block, 256.0, 256.0));
        }
    }

    /// Spacing sensitivity, recorded rather than asserted.
    ///
    /// The visible count is **not** monotone in spacing, so no monotonicity
    /// invariant exists for this design and none is asserted. A coarser lattice
    /// needs more sub-samples covered per cell, which makes each cell harder to
    /// block, while it also needs fewer cells satisfied, which makes a block
    /// easier to hide. The two effects pull opposite ways.
    #[test]
    fn spacing_sensitivity_is_recorded_not_monotone() {
        let scene = random_scene(6, 50, 0xDEAD_BEEF_CAFE_F00D);
        let grid = Grid::new(&scene).expect("grid builds");
        let occluders: Vec<[i64; 3]> = grid
            .iter()
            .filter(|(_, cell)| cell.flags & FLAG_OPAQUE != 0)
            .map(|(position, _)| position)
            .collect();
        let camera = camera(&scene, 45.0, 30.0, None);
        let total = grid.cell_count();

        for options in [
            CoverageOptions {
                sample_spacing: 2.0,
                sub_samples: 2,
                ..CoverageOptions::VALIDATED
            },
            CoverageOptions {
                sample_spacing: 2.0,
                sub_samples: 4,
                ..CoverageOptions::VALIDATED
            },
            CoverageOptions {
                sample_spacing: 1.0,
                sub_samples: 2,
                ..CoverageOptions::VALIDATED
            },
            CoverageOptions {
                sample_spacing: 1.0,
                sub_samples: 4,
                ..CoverageOptions::VALIDATED
            },
            CoverageOptions {
                sample_spacing: 0.5,
                sub_samples: 2,
                ..CoverageOptions::VALIDATED
            },
            CoverageOptions::VALIDATED,
            CoverageOptions::EXPERIMENTAL_FINE,
        ] {
            let coverage = Coverage::new(&grid, &camera, options).expect("coverage builds");
            let visible = grid
                .iter()
                .filter(|(position, _)| coverage.visible(*position, 256.0, 256.0))
                .count();
            let hidden = grid
                .iter()
                .filter(|(position, _)| coverage.hidden(*position))
                .count();
            let (false_culls, oracle_visible) = false_culls(&grid, &occluders, &camera, options);
            let rate = if oracle_visible == 0 {
                0.0
            } else {
                false_culls as f64 / oracle_visible as f64
            };
            println!(
                "spacing {} sub-samples {}: visible {visible} hidden {hidden} \
                 oracle-visible {oracle_visible} false culls {false_culls} rate {rate:.4}",
                options.sample_spacing, options.sub_samples
            );
            // The invariant that does hold: a block is never both visible and
            // hidden, so the two counts cannot exceed the grid.
            assert!(
                visible + hidden <= total,
                "spacing {}: {visible} + {hidden} exceeds {total}",
                options.sample_spacing
            );
        }
    }

    /// Deterministic xorshift, so the random fields are reproducible without a
    /// dependency.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, bound: u64) -> u64 {
            self.next() % bound
        }
    }

    fn random_box(size: [u32; 3], density: u64, seed: u64) -> Scene {
        let volume = (size[0] * size[1] * size[2]) as usize;
        let mut rng = Rng(seed);
        let values: Vec<u32> = (0..volume)
            .map(|_| if rng.below(100) < density { 0 } else { 1 })
            .collect();
        scene_of(size, &["minecraft:stone", "minecraft:air"], &values)
    }

    fn random_scene(size: u32, density: u64, seed: u64) -> Scene {
        random_box([size, size, size], density, seed)
    }

    /// The oracle: a block is visible when a thin ray from the camera reaches
    /// any of its 6x6x6 sample points without entering an occluder other than
    /// the block's own cell. It can miss a path thinner than its sample
    /// spacing, so it can under-report visibility but never over-report it.
    fn oracle_visible(occluders: &[[i64; 3]], forward: [f64; 3], block: [i64; 3]) -> bool {
        let toward_camera = scale(forward, -1.0);
        for sx in 0..6 {
            for sy in 0..6 {
                for sz in 0..6 {
                    let point = [
                        block[0] as f64 + (f64::from(sx) + 0.5) / 6.0,
                        block[1] as f64 + (f64::from(sy) + 0.5) / 6.0,
                        block[2] as f64 + (f64::from(sz) + 0.5) / 6.0,
                    ];
                    let blocked = occluders.iter().any(|occluder| {
                        if *occluder == block {
                            return false;
                        }
                        let min = [occluder[0] as f64, occluder[1] as f64, occluder[2] as f64];
                        let max = [min[0] + 1.0, min[1] + 1.0, min[2] + 1.0];
                        ray_box_interval(point, toward_camera, min, max)
                            .is_some_and(|(_, exit)| exit > 1e-9)
                    });
                    if !blocked {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// False culls against the oracle for one camera and one resolution:
    /// `(blocks hidden that the oracle proves visible, oracle-visible blocks)`.
    fn false_culls(
        grid: &Grid,
        occluders: &[[i64; 3]],
        camera: &Camera,
        options: CoverageOptions,
    ) -> (usize, usize) {
        let forward = camera.forward();
        let oracle: Vec<[i64; 3]> = grid
            .iter()
            .map(|(position, _)| position)
            .filter(|position| oracle_visible(occluders, forward, *position))
            .collect();
        let coverage = Coverage::new(grid, camera, options).expect("coverage builds");
        let wrong = oracle
            .iter()
            .filter(|position| coverage.hidden(**position))
            .count();
        (wrong, oracle.len())
    }

    /// The claim this test makes is narrow on purpose: **at the validated
    /// default resolution, on the current oracle test set, the buffer hides
    /// nothing the oracle proves visible.** That is a measurement, not a proof
    /// that the algorithm is conservative; a 6x6x6 sample lattice can itself
    /// miss a path thinner than its spacing, and no resolution is asserted
    /// beyond the validated one.
    #[test]
    fn the_validated_default_hides_nothing_the_oracle_proves_visible() {
        let mut wrong: Vec<String> = Vec::new();
        for (yaw, elevation) in [(45.0f32, 30.0f32), (0.0, 0.0), (120.0, 55.0)] {
            for (seed, density) in [
                (0x9E37_79B9_7F4A_7C15, 30),
                (0xDEAD_BEEF_CAFE_F00D, 50),
                (7, 70),
            ] {
                let scene = random_scene(6, density, seed);
                let grid = Grid::new(&scene).expect("grid builds");
                let occluders: Vec<[i64; 3]> = grid
                    .iter()
                    .filter(|(_, cell)| cell.flags & FLAG_OPAQUE != 0)
                    .map(|(position, _)| position)
                    .collect();
                let camera = camera(&scene, yaw, elevation, None);
                let (hidden, visible) =
                    false_culls(&grid, &occluders, &camera, CoverageOptions::VALIDATED);
                if hidden > 0 {
                    wrong.push(format!(
                        "yaw {yaw} elevation {elevation} seed {seed:#x} density {density}: \
                         {hidden} of {visible} oracle-visible blocks hidden"
                    ));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "the validated default hid blocks the oracle proves visible:\n{}",
            wrong.join("\n")
        );
    }

    /// The `f32` path may keep more geometry than the `f64` reference, but it
    /// must never hide a block the reference keeps. Overall agreement is
    /// reported, not asserted: a high agreement rate says nothing about whether
    /// the disagreements are in the dangerous direction.
    #[test]
    fn the_f32_path_never_hides_a_block_the_f64_reference_keeps() {
        let mut wrong: Vec<String> = Vec::new();
        for (size, seed, density) in [
            ([6u32, 6, 6], 0x9E37_79B9_7F4A_7C15u64, 50u64),
            ([6, 6, 6], 0xDEAD_BEEF_CAFE_F00D, 50),
            // A long box, so the depth span passes 1000 and the scaled EPS
            // branch is exercised rather than the constant floor.
            ([4, 4, 1200], 7, 50),
        ] {
            for (yaw, elevation) in [(45.0f32, 30.0f32), (0.0, 0.0)] {
                let scene = random_box(size, density, seed);
                let grid = Grid::new(&scene).expect("grid builds");
                let camera = camera(&scene, yaw, elevation, None);
                let narrow = Coverage::new(&grid, &camera, CoverageOptions::VALIDATED)
                    .expect("coverage builds");
                let wide = Coverage::new(
                    &grid,
                    &camera,
                    CoverageOptions {
                        depth_precision: DepthPrecision::F64,
                        ..CoverageOptions::VALIDATED
                    },
                )
                .expect("coverage builds");

                let (mut agree, mut total, mut band) = (0usize, 0usize, 0usize);
                for (position, _) in grid.iter() {
                    total += 1;
                    let hidden_narrow = narrow.hidden(position);
                    let hidden_wide = wide.hidden(position);
                    if hidden_narrow == hidden_wide {
                        agree += 1;
                    }
                    if hidden_wide && !hidden_narrow {
                        wrong.push(format!(
                            "size {size:?} yaw {yaw} elevation {elevation} seed {seed:#x}: \
                             f32 hid {position:?} that f64 keeps"
                        ));
                    }
                    // Blocks whose footprint has a cell within EPS of the
                    // decision threshold are the ones precision can flip.
                    let extent = wide.extent(position);
                    let (cu0, cu1, cv0, cv1) = wide.footprint(&extent);
                    let threshold = extent.near - wide.eps;
                    let near_threshold = (cv0..=cv1).any(|cv| {
                        (cu0..=cu1).any(|cu| {
                            (wide.first_block[cv * wide.cells_u + cu] - threshold).abs() <= wide.eps
                        })
                    });
                    if near_threshold {
                        band += 1;
                    }
                }
                println!(
                    "size {size:?} yaw {yaw} elevation {elevation}: \
                     agreement {agree}/{total} band {band} eps {:.6}",
                    wide.eps
                );
            }
        }
        assert!(
            wrong.is_empty(),
            "the f32 path hid blocks the f64 reference keeps:\n{}",
            wrong.join("\n")
        );
    }

    /// A coarse lattice is a **known error**, not a guarantee. This pins one
    /// case so the limitation stays visible: if a later change makes the coarse
    /// lattice safe, this test fails and the fixture has to be updated
    /// deliberately, rather than the limitation disappearing silently.
    #[test]
    fn a_coarse_lattice_is_a_known_error_and_is_pinned() {
        let scene = random_scene(6, 50, 0xDEAD_BEEF_CAFE_F00D);
        let grid = Grid::new(&scene).expect("grid builds");
        let occluders: Vec<[i64; 3]> = grid
            .iter()
            .filter(|(_, cell)| cell.flags & FLAG_OPAQUE != 0)
            .map(|(position, _)| position)
            .collect();
        let camera = camera(&scene, 0.0, 0.0, None);
        let coarse = CoverageOptions {
            sample_spacing: 2.0,
            sub_samples: 2,
            ..CoverageOptions::VALIDATED
        };
        let (hidden, visible) = false_culls(&grid, &occluders, &camera, coarse);
        assert!(
            hidden > 0,
            "the pinned coarse-lattice false cull is gone ({hidden} of {visible}). \
             If the coarse lattice is now safe, update this fixture deliberately \
             and re-measure the validated default."
        );
    }
}
