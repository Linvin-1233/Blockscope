//! Repeated small models share the same projected offsets. Each bit records
//! whether a face can cover a sample at any translation within a subpixel bin.
use super::*;
use crate::rasterizer::geometry::{bounds, edge};
use crate::rasterizer::project::visible_normal;

const N: usize = 32;
struct Table([u64; N * N]);

pub(super) struct Palette {
    regions: Vec<Vec<u16>>,
    tables: Vec<Table>,
}

impl Palette {
    pub(super) fn new(camera: &Camera, scene: &Scene, snapshot: &MaterialSnapshot) -> Option<Self> {
        if camera.scale() > 5.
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
        // Sixteenths are also reversible through the glass record when
        // the camera-local offset is below 2^20 on every axis.
        let local = (0..3).all(|a| {
            [scene.bounds.min[a], scene.bounds.max_exclusive[a]]
                .into_iter()
                .all(|v| (v as f64 - camera.rounded_center()[a]).abs() < 1048576.)
        });
        // Cap masks at 2 MiB and region lookups at another 2 MiB.
        // Only build a 1024-bin table when many cells share its cost.
        let mut ids = std::collections::HashMap::new();
        let mut tables = Vec::new();
        let mut regions = Vec::new();
        let mut budget = 1usize << 20;
        for r in &scene.regions {
            let Some(rest) = budget.checked_sub(r.palette.len() + 16) else {
                break;
            };
            budget = rest;
            let mut slots = vec![u16::MAX; r.palette.len()];
            for (i, key) in r.used_palette() {
                if key.is_air()
                    || is_pure_fluid(key)
                    || needs_water_style(key)
                    || scene.statistics.blocks.get(key).copied().unwrap_or(0) < 65536
                {
                    continue;
                }
                if let Some(&id) = ids.get(key) {
                    slots[i] = id;
                } else if tables.len() < 256
                    && let Some(table) = Table::build(camera, &snapshot.resolve(key), local)
                {
                    slots[i] = tables.len() as u16;
                    ids.insert(key, slots[i]);
                    tables.push(table);
                }
            }
            regions.push(slots);
        }
        (!tables.is_empty()).then_some(Self { regions, tables })
    }

    pub(super) fn lookup(
        &self,
        camera: &Camera,
        p: [i64; 3],
        region: usize,
        palette: usize,
    ) -> u64 {
        let Some(table) = self
            .regions
            .get(region)
            .and_then(|slots| self.tables.get(slots[palette] as usize))
        else {
            return u64::MAX;
        };
        let [x, y, _] = camera.project(p.map(|v| v as f64));
        let bin = |v: f64| (((v - v.floor()) * N as f64) as usize).min(N - 1);
        table.0[bin(x) + N * bin(y)]
    }
}

impl Table {
    fn build(camera: &Camera, b: &ResolvedBlock, local: bool) -> Option<Self> {
        let quads = &b.model.quads;
        if !(6..=64).contains(&quads.len()) {
            return None;
        }
        let mut table = Self([0; N * N]);
        for (i, q) in quads.iter().enumerate() {
            if visible_normal(camera, q.normal, None, q.texture).is_none() {
                continue;
            }
            let glass = q.layer.unwrap_or(b.layer) == RenderLayer::Translucent;
            if (glass && !local)
                || q.vertices
                    .iter()
                    .flatten()
                    .any(|&v| !(0.0..=16.).contains(&v) || (glass && v.fract() != 0.))
            {
                for mask in &mut table.0 {
                    *mask |= 1 << i;
                }
                continue;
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

    fn add(&mut self, points: [[f64; 3]; 4], bit: u64) {
        for (index, mask) in self.0.iter_mut().enumerate() {
            let shift = |i: usize| (i as f64 + 0.5) / N as f64;
            let [a, b, c, d] =
                points.map(|[x, y, z]| [x + shift(index % N), y + shift(index / N), z]);
            if possible([a, b, c]) || possible([a, c, d]) {
                *mask |= bit;
            }
        }
    }
}

fn possible(points: [[f64; 3]; 3]) -> bool {
    let [a, b, c] = points;
    let area = edge(a, b, c);
    // Integral sixteenths survive page packing exactly. For other solid
    // faces, adding the page offset costs <= 2^-21 per axis (local <=16).
    // Including projection, vertex error is <1e-5 px. Edge components are
    // <9 px, so endpoint perturbations change a determinant by <0.001.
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

#[test]
fn glass_mask_keeps_the_last_face_at_a_closed_corner_and_uncertain_offsets() {
    let camera = Camera::new(
        &blockscope_scene::Bounds {
            min: [0; 3],
            max_exclusive: [32; 3],
        },
        &crate::RenderOptions {
            width: 32,
            height: 32,
            supersample: 1,
            padding: 0.,
            yaw: 0.,
            elevation: 0.,
            ..Default::default()
        },
    )
    .unwrap();
    let mut model = blockscope_mesh::full_cube_model();
    let quads = &mut std::sync::Arc::make_mut(&mut model).quads;
    let mut face = quads[0].clone();
    face.normal = [0., 0., 1.];
    face.vertices = [[0., 0., 0.], [8., 0., 0.], [8., 8., 0.], [0., 8., 0.]];
    *quads = vec![face; 64];
    for q in &mut quads[..63] {
        q.normal = [0., 0., -1.];
    }
    let b = ResolvedBlock {
        model,
        color: blockscope_mesh::Rgba::WHITE,
        layer: RenderLayer::Translucent,
        known: true,
    };
    let precise = Table::build(&camera, &b, true).unwrap();
    assert_eq!(precise.0[0], 1 << 63);
    // The last bin touches the next center at x = 1.5. At a
    // three-quarter translation both centers are strictly outside.
    assert_eq!(precise.0[3 * N / 4], 0);
    let uncertain = Table::build(&camera, &b, false).unwrap();
    assert_eq!(uncertain.0[3 * N / 4], 1 << 63);
}
