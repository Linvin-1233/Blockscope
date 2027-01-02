use super::*;
use crate::depth::Plane;
use crate::rasterizer::geometry::{quad_bounds, sample_bounds};

// Parallel planes have a common near-to-far order. Bound a range of them
// along the screen axes and the normals of the projected world axes.
type Groups = std::collections::BTreeMap<(usize, usize, [u32; 4]), Vec<(Plane, u32)>>;
#[derive(Default)]
pub(super) struct Tree {
    groups: Groups,
    faces: Vec<(Plane, u32)>,
    nodes: Vec<Node>,
}

struct Node {
    bounds: [[f64; 2]; 5],
    end: usize,
    range: std::ops::Range<usize>,
}

fn project(g: &Grid, [x, y, _]: Point) -> [f64; 5] {
    let [a, b, c] = std::array::from_fn(|i| g.camera.up()[i] * x + g.camera.right()[i] * y);
    [x, y, a, b, c]
}

fn padding([a, b, c, d]: [Point; 4]) -> f64 {
    let [x, y, u, v] = quad_bounds(&[a, b, c, d]);
    let span = (u - x).max(v - y) + 2.;
    // Same barycentric error bound as deep::Envelope, for both triangles.
    128. * f64::EPSILON * span.powi(3) / edge(a, b, c).abs().min(edge(a, c, d).abs()) + 1e-8
}

// An oblique face can have a wide screen box yet cover only a narrow
// diagonal inside it. Keep the shared placement unless a whole packet
// fits between both pairs of edges of the projected parallelogram.
pub(super) fn covers_packet([a, b, _, d]: [Point; 4], side: usize) -> bool {
    let area = edge(a, b, d).abs();
    [b, d]
        .into_iter()
        .all(|v| area >= side as f64 * ((v[0] - a[0]).abs() + (v[1] - a[1]).abs()))
}

fn covers(q: &QuadRender<Point>, p: Point) -> bool {
    let [a, b, c, d] = q.points;
    [[a, b, c], [a, c, d]]
        .into_iter()
        .any(|points @ [a, b, c]| {
            let area = edge(a, b, c);
            if area.abs() < 1e-12 {
                return false;
            }
            let w = [edge(b, c, p), edge(c, a, p), edge(a, b, p)];
            if w.iter().any(|&v| if area > 0. { v < 0. } else { v > 0. })
                || (q.plane >> 2 != 0 && on_open_edge(w, open_edges(points, area > 0.)))
            {
                return false;
            }
            let [x, y, u, v] = sample_bounds(&points, area);
            (x..=u).contains(&(p[0] as i32)) && (y..=v).contains(&(p[1] as i32))
        })
}

impl Tree {
    pub(super) fn add(&mut self, g: &Grid, side: usize, q: &QuadRender<Point>, id: u32) -> bool {
        if q.layer != RenderLayer::Opaque
            || q.plane & 3 == 0
            || !covers_packet(q.points, side)
            || q.points
                .iter()
                .any(|p| p[0].abs() > 32768. || p[1].abs() > 32768.)
            || g.textures.unwrap().entity_texture_pass(q.texture).is_some()
        {
            return false;
        }
        let Some(plane) = Plane::unpack(q.plane & 3, &q.points) else {
            return false;
        };
        let bounds @ [x, y, u, v] = quad_bounds(&q.points);
        if (u - x).min(v - y) <= side as f64 {
            return false;
        }
        let Some((level, rect)) = Pyramid::rect(g, side, bounds) else {
            return false;
        };
        self.groups
            .entry((plane.axis(), level, rect))
            .or_default()
            .push((plane, id));
        true
    }

    pub(super) fn build(
        &mut self,
        g: &Grid,
        solid: &[QuadRender<Point>],
        order: &[usize],
        bins: &mut Pyramid,
    ) {
        for ((_, level, rect), mut run) in std::mem::take(&mut self.groups) {
            if let [(_, id)] = run.as_slice() {
                bins.push_rect((level, rect), *id);
                continue;
            }
            run.sort_unstable_by(|(a, i), (b, j)| {
                a.order(&g.camera)
                    .total_cmp(&b.order(&g.camera))
                    .then(order[*i as usize].cmp(&order[*j as usize]))
            });
            let start = self.faces.len();
            self.faces.append(&mut run);
            bins.push_rect((level, rect), OCCLUSION | self.nodes.len() as u32);
            self.branch(g, solid, start..self.faces.len());
        }
    }

    fn branch(
        &mut self,
        g: &Grid,
        solid: &[QuadRender<Point>],
        range: std::ops::Range<usize>,
    ) -> [[f64; 2]; 5] {
        let i = self.nodes.len();
        let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 5];
        self.nodes.push(Node {
            bounds,
            end: 0,
            range: 0..0,
        });
        if range.len() <= 8 {
            for &(_, id) in &self.faces[range.clone()] {
                let points = solid[id as usize].points;
                let pad = padding(points);
                for p in points {
                    for (b, d) in bounds.iter_mut().zip(project(g, p)) {
                        b[0] = b[0].min(d - pad);
                        b[1] = b[1].max(d + pad);
                    }
                }
            }
            self.nodes[i].range = range;
        } else {
            let mid = range.start + range.len() / 2;
            bounds = self.branch(g, solid, range.start..mid);
            for (b, [lo, hi]) in bounds.iter_mut().zip(self.branch(g, solid, mid..range.end)) {
                b[0] = b[0].min(lo);
                b[1] = b[1].max(hi);
            }
        }
        self.nodes[i].end = self.nodes.len();
        self.nodes[i].bounds = bounds;
        bounds
    }

    pub(super) fn visible(
        &self,
        index: &Index,
        g: &Grid,
        root: u32,
        xy: [f64; 2],
        size: [usize; 2],
        ids: &mut Vec<(usize, u32)>,
    ) -> u64 {
        let mut tests = 0;
        let start = ids.len();
        for y in 0..size[1] {
            for x in 0..size[0] {
                let p = [xy[0] + x as f64, xy[1] + y as f64, 0.];
                let distances = project(g, p);
                let mut i = root as usize;
                let mut winner = None;
                let mut depth = f64::INFINITY;
                'walk: while i < self.nodes[root as usize].end {
                    let node = &self.nodes[i];
                    if node
                        .bounds
                        .iter()
                        .zip(distances)
                        .any(|(&[lo, hi], d)| d < lo || d > hi)
                    {
                        i = node.end;
                        continue;
                    }
                    i += 1;
                    for &(plane, id) in &self.faces[node.range.clone()] {
                        let d = plane.depth(&g.camera, [p[0], p[1]]);
                        if d > depth {
                            break 'walk;
                        }
                        let key = (index.solid_order[id as usize], id);
                        if winner.is_some_and(|w| key >= w) {
                            continue;
                        }
                        tests += 1;
                        if covers(&index.solid[id as usize], p) {
                            winner = Some(key);
                            depth = d;
                        }
                    }
                }
                if let Some(key) = winner
                    && ids.last() != Some(&key)
                {
                    ids.push(key);
                }
            }
        }
        ids[start..].sort_unstable();
        let mut n = start;
        for i in start..ids.len() {
            if n == start || ids[i] != ids[n - 1] {
                ids[n] = ids[i];
                n += 1;
            }
        }
        ids.truncate(n);
        tests
    }
}
