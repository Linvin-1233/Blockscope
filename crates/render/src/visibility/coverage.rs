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
mod tests;
