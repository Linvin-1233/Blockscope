//! Repeated small models share the same projected offsets. Each bit records
//! whether a face can cover a sample at any translation within a subpixel bin.
use super::*;
use crate::rasterizer::geometry::{bounds, edge};
use crate::rasterizer::project::visible_normal;

const N: usize = 32;
pub(super) struct Table([u32; N * N]);

impl Table {
    pub(super) fn new(camera: &Camera, scene: &Scene, snapshot: &MaterialSnapshot) -> Option<Self> {
        let mut keys = scene.statistics.blocks.keys().filter(|key| !key.is_air());
        let key = keys.next()?;
        if keys.next().is_some()
            || is_pure_fluid(key)
            || needs_water_style(key)
            || camera.scale() > 5.
            || camera.center().iter().any(|c| c.abs() > 1e8)
            || scene
                .bounds
                .min
                .into_iter()
                .chain(scene.bounds.max_exclusive)
                .any(|v| v.unsigned_abs() > 100_000_000)
        {
            return None;
        }
        let b = snapshot.resolve(key);
        let quads = &b.model.quads;
        if !(8..=32).contains(&quads.len()) {
            return None;
        }
        let mut table = Self([0; N * N]);
        for (i, q) in quads.iter().enumerate() {
            if visible_normal(camera, q.normal, None, q.texture).is_none() {
                continue;
            }
            if q.layer.unwrap_or(b.layer) == RenderLayer::Translucent
                || q.vertices
                    .iter()
                    .flatten()
                    .any(|&v| !(0.0..=16.).contains(&v) || v.fract() != 0.)
            {
                return None;
            }
            let points = q.vertices.map(|p| {
                let dot = |axis: [f64; 3]| {
                    (0..3).map(|a| f64::from(p[a]) / 16. * axis[a]).sum::<f64>() * camera.scale()
                };
                [dot(camera.right()), -dot(camera.up()), 0.]
            });
            table.add(points, 1 << i);
        }
        Some(table)
    }

    fn add(&mut self, points: [[f64; 3]; 4], bit: u32) {
        for (index, mask) in self.0.iter_mut().enumerate() {
            let shift = |i: usize| (i as f64 + 0.5) / N as f64;
            let [a, b, c, d] =
                points.map(|[x, y, z]| [x + shift(index % N), y + shift(index / N), z]);
            if possible([a, b, c]) || possible([a, c, d]) {
                *mask |= bit;
            }
        }
    }

    pub(super) fn lookup(&self, camera: &Camera, p: [i64; 3]) -> u32 {
        let [x, y, _] = camera.project(p.map(|v| v as f64));
        let bin = |v: f64| (((v - v.floor()) * N as f64) as usize).min(N - 1);
        self.0[bin(x) + N * bin(y)]
    }
}

fn possible(points: [[f64; 3]; 3]) -> bool {
    let [a, b, c] = points;
    let area = edge(a, b, c);
    // Integral sixteenths survive page packing exactly. Within the coordinate
    // and scale limits the projection error is below 1e-5 px. The extra
    // determinant margin covers endpoint rounding for edges under 9 px.
    if area.abs() < 0.001 {
        return true;
    }
    let [x0, y0, x1, y1] = bounds(&points);
    for y in y0.floor() as i32..=y1.ceil() as i32 {
        for x in x0.floor() as i32..=x1.ceil() as i32 {
            let p = [x as f64 + 0.5, y as f64 + 0.5, 0.];
            if [(a, b), (b, c), (c, a)].iter().all(|&(from, to)| {
                let delta = (from[0] - to[0]).abs() + (from[1] - to[1]).abs();
                edge(from, to, p) * area.signum() >= -delta * (0.5 / N as f64 + 0.00001) - 0.001
            }) {
                return true;
            }
        }
    }
    false
}

#[test]
fn a_phase_bin_keeps_closed_corners_but_drops_faces_between_samples() {
    let mut table = Table([0; N * N]);
    let corners = [[0., 0., 0.], [0.5, 0., 0.], [0.5, 0.5, 0.], [0., 0.5, 0.]];
    table.add(corners, 1);
    table.add([corners[0], corners[3], corners[2], corners[1]], 2);
    // At either extreme of this interval (.0 or .5) only the corner
    // lands on the center. The reverse winding must make the same choice.
    assert_eq!(table.0[0], 3);
    assert_eq!(table.0[(N + 1) * (N / 2)], 3);
    assert_eq!(table.0[(N + 1) * (3 * N / 4)], 0);
}
