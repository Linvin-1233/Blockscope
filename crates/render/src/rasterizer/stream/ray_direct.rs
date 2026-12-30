//! Interior witnesses for partial models. Only the walk uses these:
//! the ordered rasterizer still owns all depth, texture and blend decisions.
use super::Camera;
use super::owners::empty::EMPTY_FOUR;
use blockscope_mesh::{RenderLayer, ResolvedBlock};

// Preserve the four independent owner flags in the first sixteen codes.
// Other codes share the same one-byte grid, including on multi-region scenes.
const FIRST_MODEL: usize = 16;

#[derive(Clone, Copy, Default, PartialEq)]
struct Witness {
    axis: usize,
    plane: f64,
    lo: [f64; 2],
    hi: [f64; 2],
}

impl Witness {
    fn largest(camera: &Camera, block: &ResolvedBlock, boundary: bool) -> [Self; 3] {
        let d = camera.forward();
        let mut best = [Self::default(); 3];
        // Bound traversal cost to one large projected rectangle per axis.
        let mut area = [0.05; 3];
        for q in &block.model.quads {
            if q.cullface.is_some() != boundary
                || q.layer.unwrap_or(block.layer) != RenderLayer::Opaque
            {
                continue;
            }
            let Some(a) =
                (0..3).find(|&a| q.normal[a].abs() == 1. && f64::from(q.normal[a]) * d[a] < 0.)
            else {
                continue;
            };
            let u = (a + 1) % 3;
            let v = (a + 2) % 3;
            if q.normal[u] != 0. || q.normal[v] != 0. {
                continue;
            }
            let p = q.vertices;
            if let Some(face) = q.cullface
                && (face.normal() != q.normal || p[0][a] != if d[a] > 0. { 0. } else { 16. })
            {
                continue;
            }
            // Require exact page-local translations and cyclic corners.
            if !p.iter().all(|x| {
                x[a] == p[0][a]
                    && x.iter()
                        .all(|&r| (0.0..=16.).contains(&r) && r.fract() == 0.)
            }) {
                continue;
            }
            if ![1, 3].into_iter().any(|j| {
                p[0][u] == p[j][u]
                    && p[2][v] == p[j][v]
                    && p[0][v] == p[4 - j][v]
                    && p[2][u] == p[4 - j][u]
            }) {
                continue;
            }
            let lo = [u, v].map(|b| f64::from(p[0][b].min(p[2][b])) / 16.);
            let hi = [u, v].map(|b| f64::from(p[0][b].max(p[2][b])) / 16.);
            let size = (hi[0] - lo[0]) * (hi[1] - lo[1]) * d[a].abs();
            if size > area[a] {
                area[a] = size;
                best[a] = Self {
                    axis: a,
                    plane: f64::from(p[0][a]) / 16.,
                    lo,
                    hi,
                };
            }
        }
        if !boundary {
            best.sort_by_key(|w| w.hi == [0.; 2]);
        }
        best
    }
    #[inline]
    fn covers(&self, o: [f64; 3], d: [f64; 3], p: [i32; 3], near: f64, far: f64) -> bool {
        let a = self.axis;
        let t = (f64::from(p[a]) + self.plane - o[a]) / d[a];
        // Keep the exit crossing and all its alternative orders beyond the
        // tolerance used by trace. The entry itself may be the opaque plane.
        if t < near - 0.0001 || t > far - 0.04 {
            return false;
        }
        let at = |j: usize| o[j] + d[j] * t - f64::from(p[j]);
        let u = at((a + 1) % 3);
        let v = at((a + 2) % 3);
        if u < self.lo[0] + 0.002
            || u > self.hi[0] - 0.002
            || v < self.lo[1] + 0.002
            || v > self.hi[1] - 0.002
        {
            return false;
        }
        // Stay inside one triangle for either diagonal. Exact UVs and any
        // coplanar ties are evaluated later in unchanged submission order.
        let x = (u - self.lo[0]) / (self.hi[0] - self.lo[0]);
        let y = (v - self.lo[1]) / (self.hi[1] - self.lo[1]);
        (x - y).abs() > 0.001 && (x + y - 1.).abs() > 0.001
    }
}

pub(super) struct Models {
    flags: [u8; 256],
    entries: Vec<[[Witness; 3]; 2]>,
}
impl Models {
    pub(super) fn can_cover(camera: &Camera, block: &ResolvedBlock) -> bool {
        Witness::largest(camera, block, false)[0].hi != [0.; 2]
    }

    pub(super) fn new() -> Self {
        Self {
            flags: std::array::from_fn(|i| if i < 16 { i as u8 } else { 0 }),
            entries: vec![],
        }
    }
    pub(super) fn flags(&self, id: u8) -> u8 {
        self.flags[usize::from(id)]
    }
    pub(super) fn register(&mut self, camera: &Camera, block: &ResolvedBlock, flags: u8) -> u8 {
        let faces = [
            Witness::largest(camera, block, false),
            Witness::largest(camera, block, true),
        ];
        if faces[0][0].hi == [0.; 2] && faces[1].iter().all(|w| w.hi == [0.; 2]) {
            return flags;
        }
        if let Some(i) = self
            .entries
            .iter()
            .enumerate()
            .position(|(i, f)| *f == faces && self.flags[i + FIRST_MODEL] == flags)
        {
            return (i + FIRST_MODEL) as u8;
        }
        // A full palette only loses opportunities to stop early.
        let i = self.entries.len() + FIRST_MODEL;
        if i >= usize::from(EMPTY_FOUR) {
            return flags;
        }
        self.flags[i] = flags;
        self.entries.push(faces);
        i as u8
    }
    #[inline]
    pub(super) fn covers(
        &self,
        id: u8,
        o: [f64; 3],
        d: [f64; 3],
        p: [i32; 3],
        [near, far]: [f64; 2],
        entry: Option<usize>,
    ) -> bool {
        let index = usize::from(id);
        if !(FIRST_MODEL..usize::from(EMPTY_FOUR)).contains(&index) {
            return false;
        }
        let [inside, boundary] = &self.entries[index - FIRST_MODEL];
        if let Some(a) = entry {
            let w = &boundary[a];
            if w.hi != [0.; 2] && w.covers(o, d, p, near, far) {
                return true;
            }
        }
        for w in inside {
            if w.hi == [0.; 2] {
                break;
            }
            if w.covers(o, d, p, near, far) {
                return true;
            }
        }
        false
    }
}
