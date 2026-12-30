//! Count fully hidden primitives before fetching any material or sorting glass.
//! Ambiguous spans go through the ordinary closed-edge rasterizer unchanged.
use super::{TileBuffer, Triangle, edge, sample_bounds};
use crate::depth::Plane;
use blockscope_mesh::RenderLayer;

#[cfg(test)]
mod tests;

// A non-horizontal edge crosses a sample row at x. Away from a tie,
// floor(x + 1/2) is both the first included column for a left edge and the
// first excluded column for a right edge. Step those crossings in Q32.32.
const ONE: f64 = 4294967296.0;
const GUARD: u32 = 1 << 14;

#[inline]
fn sample_index(x: i64) -> Option<i32> {
    if (x as u32).wrapping_add(GUARD) <= 2 * GUARD {
        return None;
    }
    Some((x >> 32) as i32)
}

#[inline]
fn crossing_steps(a: [f64; 3], b: [f64; 3], first: f64) -> Option<(i64, i64)> {
    let slope = (b[0] - a[0]) / (b[1] - a[1]);
    if slope.abs() > 131072.0 {
        return None;
    }
    let start = a[0] + 0.5 + (first - a[1]) * slope;
    Some(((start * ONE) as i64, (slope * ONE) as i64))
}

#[derive(Clone, Copy)]
struct Crossing {
    start: i64,
    step: i64,
    lower: bool,
}

impl Crossing {
    #[inline]
    fn new(
        a: [f64; 3],
        b: [f64; 3],
        first: f64,
        positive: bool,
        rows: &mut [i32; 2],
    ) -> Option<Self> {
        let dy = b[1] - a[1];
        if dy == 0.0 {
            // Horizontal half-planes accept the entire window or clip one row.
            let dx = b[0] - a[0];
            if (dx > 0.0) == positive {
                if first < a[1] {
                    rows[0] += 1;
                }
            } else if f64::from(rows[1]) + 0.5 > a[1] {
                rows[1] -= 1;
            }
            return Some(Self {
                start: -(1 << 31),
                step: 0,
                lower: true,
            });
        }
        let (start, step) = crossing_steps(a, b, first)?;
        Some(Self {
            start,
            step,
            lower: (dy < 0.0) == positive,
        })
    }

    #[inline]
    fn next(&mut self) -> Option<i32> {
        let x = self.start;
        self.start += self.step;
        sample_index(x)
    }
}

// Each row contributes right - left. Sum by directed edge instead, visiting
// only rows between its endpoints. The two diagonal contributions cancel
// except where both closed triangles include the same center.
#[inline]
fn edge_sum<const DIAGONAL: bool>(a: [f64; 3], b: [f64; 3], from: i32, to: i32) -> Option<i32> {
    if from == to {
        return Some(0);
    }
    let top = from.min(to);
    let (mut x, step) = crossing_steps(a, b, f64::from(top) + 0.5)?;
    let mut sum = 0;
    for y in top..from.max(to) {
        if !DIAGONAL {
            sum += sample_index(x)?;
        } else if sample_index(x).is_none() {
            // Reversing the endpoints can round differently. Never infer a tie
            // from the fixed-point crossing or from just one determinant.
            let px = ((x + (1 << 31)) >> 32) as f64 - 0.5;
            let p = [px, f64::from(y) + 0.5, 0.];
            if edge(a, b, p) != 0. || edge(b, a, p) != 0. {
                return None;
            }
            sum += 1;
        }
        x += step;
    }
    Some(if DIAGONAL || from < to { sum } else { -sum })
}

/// Only for an on-screen quad after proving depth and bin coverage.
pub(in crate::rasterizer) fn guarded_quad_coverage(
    points: &[[f64; 3]; 4],
    [x0, y0, x1, y1]: [f64; 4],
) -> Option<u64> {
    if x1.max(y1) > (1 << 20) as f64 || (x1 - x0).max(y1 - y0) > 64. {
        return None;
    }
    let [a, b, c, d] = *points;
    let abc = edge(a, b, c);
    let acd = edge(a, c, d);
    // Same winding puts B and D on opposite sides of AC. As in sample_bounds,
    // 64 * eps * (span + 2)^3 / area bounds position error. Below 2^-21 here,
    // it cannot move a vertex across the 2^-18 row guard or change active edges.
    const MIN_AREA: f64 = 1. / 64.;
    if !((abc > MIN_AREA && acd > MIN_AREA) || (abc < -MIN_AREA && acd < -MIN_AREA)) {
        return None;
    }
    let row = |p: [f64; 3]| sample_index(((p[1] + 0.5) * ONE) as i64);
    let (ay, by, cy, dy) = (row(a)?, row(b)?, row(c)?, row(d)?);
    let signed = edge_sum::<false>(a, b, ay, by)?
        + edge_sum::<false>(b, c, by, cy)?
        + edge_sum::<false>(c, d, cy, dy)?
        + edge_sum::<false>(d, a, dy, ay)?;
    Some((signed.abs() + edge_sum::<true>(a, c, ay, cy)?) as u64)
}

pub(in crate::rasterizer) struct DepthTile<'a> {
    pub(in crate::rasterizer) camera: &'a crate::Camera,
    pub(in crate::rasterizer) depths: &'a [f64],
    pub(in crate::rasterizer) x0: u32,
    pub(in crate::rasterizer) y0: u32,
    pub(in crate::rasterizer) width: u32,
    pub(in crate::rasterizer) height: u32,
}

impl TileBuffer<'_> {
    /// Glass normally reads but never writes depth. Special texture passes
    /// must keep their original ordering and depth semantics.
    pub(in crate::rasterizer) fn reject_translucent(&mut self, triangle: &Triangle) -> bool {
        if let Some(set) = self.textures
            && (set.entity_texture_pass(triangle.texture).is_some()
                || (set.has_effects() && set.portal_effect(triangle.texture).is_some()))
        {
            return false;
        }
        let (points, plane) = triangle.cpu_geometry(self.camera);
        self.reject_hidden(&points, plane, RenderLayer::Translucent)
    }

    #[inline]
    pub(super) fn reject_hidden(
        &mut self,
        points: &[[f64; 3]; 3],
        plane: Option<Plane>,
        layer: RenderLayer,
    ) -> bool {
        let tile = DepthTile {
            camera: self.camera,
            depths: self.depths,
            x0: self.x0,
            y0: self.y0,
            width: self.width,
            height: self.height,
        };
        let Some(count) = tile.hidden_count(points, plane) else {
            return false;
        };
        self.counters.pixels_tested += count;
        if self.counters.samples_enabled {
            let class = &mut self.counters.samples[layer.index()];
            class.tested += count;
            class.depth_rejected += count;
        }
        true
    }
}

impl DepthTile<'_> {
    pub(in crate::rasterizer) fn hidden_count(
        &self,
        points: &[[f64; 3]; 3],
        plane: Option<Plane>,
    ) -> Option<u64> {
        self.count_samples::<true>(points, plane)
    }

    // A completed-batch depth bound can certify the whole primitive. Reuse
    // exact coverage counting without reading the same depth pixels again.
    pub(in crate::rasterizer) fn covered_count(&self, points: &[[f64; 3]; 3]) -> Option<u64> {
        self.count_samples::<false>(points, None)
    }

    fn count_samples<const CHECK_DEPTH: bool>(
        &self,
        points: &[[f64; 3]; 3],
        plane: Option<Plane>,
    ) -> Option<u64> {
        let [a, b, c] = *points;
        let area = edge(a, b, c);
        if area.abs() < 1e-12 {
            return Some(0);
        }
        if !area.is_finite() {
            return None;
        }
        let [x0, y0, x1, y1] = sample_bounds(points, area);
        let left = x0.max(self.x0 as i32);
        let top = y0.max(self.y0 as i32);
        let right = x1.min((self.x0 + self.width - 1) as i32);
        let bottom = y1.min((self.y0 + self.height - 1) as i32);
        if right < left || bottom < top {
            return Some(0);
        }
        // Bound both the extrapolated crossing and its roundoff. At most
        // 1026 steps of <1 fixed unit each, and a product below 2^28, leave
        // ample room inside GUARD (2^-18 pixels), even at a clipped edge.
        let span = (i64::from(x1) - i64::from(x0)).max(i64::from(y1) - i64::from(y0));
        if span > 1024 || x1.max(y1) > 1 << 20 {
            return None;
        }
        let nearest = if CHECK_DEPTH {
            match plane {
                Some(plane) => plane.nearest_depth(self.camera, [left, top], [right, bottom]),
                None => {
                    // Vertex depths interpolate with nonnegative weights. Bound
                    // error in their sum by the edge error divided by area, plus
                    // rounding of the depth products and additions.
                    if !a[2].is_finite() || !b[2].is_finite() || !c[2].is_finite() {
                        return None;
                    }
                    let size = span as f64 + 4.0;
                    let scale = a[2].abs().max(b[2].abs()).max(c[2].abs()).max(1.0);
                    let error = 128.0 * f64::EPSILON * size * size / area.abs();
                    a[2].min(b[2]).min(c[2]) - scale * error
                }
            }
        } else {
            0.0
        };
        if !nearest.is_finite() {
            return None;
        }
        let first = f64::from(top) + 0.5;
        let positive = area > 0.0;
        let mut rows = [top, bottom];
        let mut l = Crossing::new(a, b, first, positive, &mut rows)?;
        let mut r = Crossing::new(b, c, first, positive, &mut rows)?;
        let mut other = Crossing::new(c, a, first, positive, &mut rows)?;
        if rows[0] != top {
            l.start += l.step;
            r.start += r.step;
            other.start += other.step;
        }
        if l.lower == r.lower {
            std::mem::swap(&mut r, &mut other);
        }
        if !l.lower {
            std::mem::swap(&mut l, &mut r);
        }

        let mut tested = 0;
        let mut row = (rows[0] as u32 - self.y0) as usize * self.width as usize;
        for _ in rows[0]..=rows[1] {
            let mut start = l.next()?.max(left);
            let mut end = r.next()?.min(right + 1);
            let third = other.next()?;
            if other.lower {
                start = start.max(third);
            } else {
                end = end.min(third);
            }
            if end > start {
                let offset = row + (start as u32 - self.x0) as usize;
                let n = (end - start) as usize;
                // An unallocated tile has infinite depth at every covered sample.
                if CHECK_DEPTH
                    && (self.depths.is_empty()
                        || !self.depths[offset..offset + n].iter().all(|&z| z < nearest))
                {
                    return None;
                }
                tested += n as u64;
            }
            row += self.width as usize;
        }
        Some(tested)
    }
}
