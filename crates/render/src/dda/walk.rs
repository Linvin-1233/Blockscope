use super::index::{Grid, Pos};
use crate::{Camera, RenderOptions};
use blockscope_mesh::MeshError;

#[derive(Clone, Copy)]
pub(super) struct Ray {
    pub origin: [f64; 3],
    pub dir: [f64; 3],
}

#[derive(Default)]
pub(super) struct Counts {
    #[cfg(test)]
    pub iterations: usize,
    pub cells: u64,
    pub sections: u64,
    pub subcells: u64,
}

impl Ray {
    const ROUNDOFF: f64 = 8. * f64::EPSILON;

    pub fn pixel(c: &Camera, o: &RenderOptions, x: u32, y: u32) -> Self {
        let dx = (f64::from(x) + 0.5 - f64::from(o.internal_width()) * 0.5) / c.scale();
        let dy = (f64::from(o.internal_height()) * 0.5 - f64::from(y) - 0.5) / c.scale();
        Self {
            origin: std::array::from_fn(|a| c.center()[a] + dx * c.right()[a] + dy * c.up()[a]),
            dir: c.forward(),
        }
    }

    // Bound roundoff in world coordinates, including cancellation at translated faces.
    fn boundary_tolerance(&self, axis: usize, t: f64) -> f64 {
        Self::ROUNDOFF * (self.origin[axis].abs() + (t * self.dir[axis]).abs() + 1.)
    }

    // The camera plane passes through the scene. Negative depths are visible too.
    fn clip_to_grid(&mut self, grid: &Grid) -> Option<(f64, f64)> {
        let mut enter = f64::NEG_INFINITY;
        let mut exit = f64::INFINITY;
        for a in 0..3 {
            let p = self.origin[a];
            let d = self.dir[a];
            let (low, high) = (grid.min[a] as f64, grid.max[a] as f64);
            if d == 0. {
                let tol = self.boundary_tolerance(a, 0.);
                if p < low - tol || p > high + tol {
                    return None;
                }
            } else if d.abs() <= Self::ROUNDOFF
                && (low..=high).contains(&p.round())
                && (p - p.round()).abs() <= self.boundary_tolerance(a, 0.)
            {
                // Dividing a zero face distance by the residual cos(90°) clips
                // half the ray. Treat that plane as parallel throughout the walk
                // so both owners are visited. Off-plane rays retain their slope.
                self.dir[a] = 0.;
            } else {
                let left = (low - p) / d;
                let right = (high - p) / d;
                enter = enter.max(left.min(right));
                exit = exit.min(left.max(right));
            }
        }
        if !enter.is_finite() || !exit.is_finite() {
            return None;
        }
        if enter > exit {
            // Two slab divisions can round a tangent in opposite directions. Admit a
            // single boundary visit only if its point is on all three closed slabs
            // within the very same tolerance the walker uses to visit both owners.
            for a in 0..3 {
                let x = self.dir[a].mul_add(enter, self.origin[a]);
                let tol = self.boundary_tolerance(a, enter);
                if x < f64::from(grid.min[a]) - tol || x > f64::from(grid.max[a]) + tol {
                    return None;
                }
            }
            exit = enter;
        }
        Some((enter, exit))
    }

    pub fn walk(
        mut self,
        grid: &Grid,
        skip: bool,
        mut visit: impl FnMut(Pos) -> Result<(), MeshError>,
    ) -> Result<Counts, MeshError> {
        let mut counts = Counts::default();
        if grid.min == grid.max {
            return Ok(counts);
        }
        let Some((mut t, exit)) = self.clip_to_grid(grid) else {
            return Ok(counts);
        };
        let axial = self.dir.iter().filter(|&&v| v != 0.).count() == 1;
        loop {
            #[cfg(test)]
            {
                counts.iterations += 1;
            }
            let mut current = [0; 3];
            let mut adjacent = [0; 3];
            let mut on_plane = 0usize;
            let mut parallel = 0usize;
            for a in 0..3 {
                let d = self.dir[a];
                let x = d.mul_add(t, self.origin[a]);
                let plane = x.round();
                // Allow only arithmetic roundoff at a boundary, and visit both owners.
                let tol = self.boundary_tolerance(a, t);
                current[a] = if (x - plane).abs() <= tol {
                    on_plane |= 1 << a;
                    if d == 0. {
                        parallel |= 1 << a;
                    }
                    adjacent[a] = if d < 0. { 1 } else { -1 };
                    plane as i32 - i32::from(d < 0.)
                } else {
                    x.floor() as i32
                };
            }
            let mut stride = 16;
            let mut mask = on_plane;
            loop {
                let p = std::array::from_fn(|a| {
                    current[a] + if mask & (1 << a) != 0 { adjacent[a] } else { 0 }
                });
                if (0..3).all(|a| grid.min[a] <= p[a] && p[a] < grid.max[a]) {
                    let step = if skip { grid.step(p) } else { 1 };
                    if mask & !parallel == 0 {
                        stride = stride.min(step);
                    }
                    if step == 1 {
                        counts.cells += 1;
                        visit(p)?;
                    }
                }
                if mask == 0 {
                    break;
                }
                mask = (mask - 1) & on_plane;
            }
            if t >= exit {
                break;
            }
            let mut next = f64::INFINITY;
            let mut skipped = 1;
            for (a, &cell) in current.iter().enumerate() {
                let d = self.dir[a];
                if d == 0. {
                    continue;
                }
                if stride == 16 && axial {
                    skipped = grid.empty_run(a, cell, d > 0.);
                }
                let start = i64::from(cell.div_euclid(stride));
                let extra = i64::from(skipped) - 1;
                let edge = (if d > 0. {
                    start + 1 + extra
                } else {
                    start - extra
                }) * i64::from(stride);
                let crossing = (edge as f64 - self.origin[a]) / d;
                next = next.min(crossing);
            }
            if next <= t || !next.is_finite() {
                return Err(MeshError::coordinate("DDA ray did not advance"));
            }
            match stride {
                16 if next <= exit => counts.sections += u64::from(skipped),
                4 => counts.subcells += 1,
                _ => {}
            }
            t = next.min(exit);
        }
        Ok(counts)
    }
}
