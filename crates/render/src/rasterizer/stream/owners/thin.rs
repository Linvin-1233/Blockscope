//! Edge-on faces need a coverage proof before an unvisited owner can be
//! dropped. The normal mesh path remains the fallback for ambiguous cases.
use super::{Camera, RenderLayer, ResolvedBlock, Scene, stable};
use crate::rasterizer::geometry::{bounds, edge};
use crate::rasterizer::project::visible_normal;
use blockscope_scene::Region;

// At most 192 KiB of palette offsets and 384 KiB of vertices.
const CAP: usize = 8192;
type Vertices = [[f32; 3]; 4];
pub(super) struct Faces<'a> {
    region: Option<&'a Region>,
    ranges: Vec<Option<(u16, u16)>>,
    vertices: Vec<Vertices>,
}
impl<'a> Faces<'a> {
    pub(super) fn new(scene: &'a Scene) -> Self {
        let region = match scene.regions.as_slice() {
            [r] if r.palette.len() <= 32768
                && r.origin == scene.bounds.min
                && Some(scene.bounds.max_exclusive) == r.max_exclusive() =>
            {
                Some(r)
            }
            _ => None,
        };
        Self {
            region,
            ranges: vec![None; region.map_or(0, |r| r.palette.len())],
            vertices: Vec::new(),
        }
    }

    pub(super) fn classify(&mut self, camera: &Camera, id: usize, b: &ResolvedBlock) -> bool {
        let start = self.vertices.len();
        for q in &b.model.quads {
            if visible_normal(camera, q.normal, None, q.texture).is_none()
                || stable(camera, q.vertices)
            {
                continue;
            }
            if self.region.is_none()
                || self.vertices.len() == CAP
                || q.layer.unwrap_or(b.layer) == RenderLayer::Translucent
            {
                self.vertices.truncate(start);
                return true;
            }
            self.vertices.push(q.vertices);
        }
        let end = self.vertices.len();
        if start == end {
            return false;
        }
        self.ranges[id] = Some((start as u16, end as u16));
        true
    }

    pub(super) fn possible(&self, camera: &Camera, i: usize, local: [usize; 3]) -> bool {
        let Some(region) = self.region else {
            return true;
        };
        let Some((start, end)) = self.ranges[region.states.get(i as u64) as usize] else {
            return true;
        };
        let world: [i64; 3] = std::array::from_fn(|a| region.origin[a] + local[a] as i64);
        let page = world.map(|v| v.div_euclid(16) * 16);
        self.vertices[start as usize..end as usize].iter().any(|q| {
            // Preserve the mesh's page-local f32 addition before Exact projection.
            let [a, b, c, d] = q.map(|v| {
                camera.project(std::array::from_fn(|a| {
                    page[a] as f64 + f64::from((world[a] - page[a]) as f32 + v[a] / 16.)
                }))
            });
            !misses([a, b, c]) || !misses([a, c, d])
        })
    }
}

fn misses([a, b, c]: [[f64; 3]; 3]) -> bool {
    if edge(a, b, c).abs() < 1e-12 {
        return true;
    }
    let [x0, y0, x1, y1] = bounds(&[a, b, c]);
    let (lo, hi, h) = if x1 - x0 < y1 - y0 {
        (x0, x1, y1 - y0)
    } else {
        (y0, y1, x1 - x0)
    };
    if !(lo >= 0. && hi <= 16384. && h > 0.001) {
        return false;
    }
    // For each sign there is an edge spanning at least h/2 along the
    // long axis. Raster rows extend at most 1.5 pixels past its bounds.
    // Hence their two half-planes confine accepted centers to this strip,
    // even when division by the nearly zero triangle area would be unsafe.
    let pad = 2. * (hi - lo) * (1. + 1.5 / h) + 0.00001;
    (lo - pad - 0.5).ceil() + 0.5 > hi + pad
}

#[test]
fn a_thin_strip_between_centers_can_be_removed_but_a_closed_edge_cannot() {
    for x in [5.25, 5.5] {
        let p = [[x, 2., 0.], [x + 1e-10, 8., 0.], [x, 14., 0.]];
        assert_eq!(misses(p), x == 5.25);
        assert_eq!(misses(p.map(|[u, v, z]| [v, u, z])), x == 5.25);
    }
}
