//! Screen-space visibility for scenes whose bounding box is a poor grid.
//! Process clipped region rectangles per screen tile. A sample never walks
//! through the gap between disjoint regions or scans a list of regions.
use super::*;
use blockscope_scene::Region;

const TILE: usize = 64;
const MAX_REGIONS: usize = 16_384;
const MAX_FLAGS: usize = 1 << 20;
const MAX_FACES: usize = 1 << 16;

pub(super) struct Sparse {
    camera: Camera,
    width: usize,
    height: usize,
    columns: usize,
    side: usize,
    tiles: Vec<Vec<f32>>,
    coarse: Vec<[f32; 16]>,
    padding: f64,
    tiny: bool,
    uncertain: Vec<Vec<bool>>,
}

struct Projected<'a> {
    region: &'a Region,
    exposed: [bool; 3],
    bounds: [usize; 4],
    near: f64,
    offset: usize,
}

#[derive(Default, Clone, Copy)]
struct State {
    cube: bool,
    culls: bool,
    first: u32,
    count: u8,
}

// Only use exposed, axis-aligned opaque rectangles. All other surfaces can
// still be drawn behind a hole. In particular, never infer opacity from a
// cutout's bounding volume.
#[derive(Clone, Copy)]
struct Face {
    axis: usize,
    plane: f64,
    lo: [f64; 2],
    hi: [f64; 2],
}

impl Face {
    fn new(
        q: &blockscope_mesh::ModelQuad,
        block: &ResolvedBlock,
        renderer: &StreamingRenderer<'_>,
    ) -> Option<Self> {
        let layer = q.layer.unwrap_or(block.layer);
        if q.cullface.is_some() || q.normal != q.face.normal() || layer == RenderLayer::Translucent
        {
            return None;
        }
        if layer == RenderLayer::Cutout
            && (q.tint.a != 255
                || q.texture == blockscope_mesh::NO_TEXTURE
                || renderer
                    .textures
                    .is_none_or(|set| set.has_transparency(q.texture)))
        {
            return None;
        }
        let (u, v) = q.face.tangents();
        let axis = 3 - u - v;
        if f64::from(q.normal[axis]) * renderer.camera.forward()[axis] >= 0. {
            return None;
        }
        let [a, b, c, d] = q.vertices;
        if ![b, c, d].iter().all(|p| p[axis] == a[axis])
            || q.vertices
                .iter()
                .flatten()
                .any(|x| !(0.0..=16.).contains(x) || x.fract() != 0.)
            || !((b[u] == a[u] && b[v] == c[v] && d[u] == c[u] && d[v] == a[v])
                || (d[u] == a[u] && d[v] == c[v] && b[u] == c[u] && b[v] == a[v]))
        {
            return None;
        }
        let axes = [(axis + 1) % 3, (axis + 2) % 3];
        let lo = axes.map(|i| f64::from(a[i].min(c[i])) / 16.);
        let hi = axes.map(|i| f64::from(a[i].max(c[i])) / 16.);
        Some(Self {
            axis,
            plane: f64::from(a[axis]) / 16.,
            lo,
            hi,
        })
    }

    fn hit(self, relative: [f64; 3], dir: [f64; 3]) -> Option<f64> {
        let t = (self.plane - relative[self.axis]) / dir[self.axis];
        let mut uv = [0.; 2];
        for (i, value) in uv.iter_mut().enumerate() {
            let j = (self.axis + i + 1) % 3;
            let p = relative[j] + dir[j] * t;
            if p <= self.lo[i] + 0.001 || p >= self.hi[i] - 0.001 {
                return None;
            }
            *value = (p - self.lo[i]) / (self.hi[i] - self.lo[i]);
        }
        ((uv[0] - uv[1]).abs() > 0.001 && (uv[0] + uv[1] - 1.).abs() > 0.001).then_some(t)
    }
}

impl Projected<'_> {
    fn trace(
        &self,
        camera: &Camera,
        xy: [f64; 2],
        limit: f64,
        states: &[State],
        faces: &[Face],
    ) -> f64 {
        let d = camera.forward();
        let r = self.region;
        let o: [f64; 3] =
            std::array::from_fn(|a| camera.ray_origin_component(a, xy) - r.origin[a] as f64);
        let mut near = f64::NEG_INFINITY;
        let mut entry = 0;
        let mut far = limit;
        for a in 0..3 {
            let first = -o[a] / d[a];
            let last = (f64::from(r.size[a]) - o[a]) / d[a];
            if first.min(last) > near {
                near = first.min(last);
                entry = a;
            }
            far = far.min(first.max(last));
        }
        if near >= far {
            return limit;
        }
        let mut p: [i64; 3] = std::array::from_fn(|a| {
            ((o[a] + near * d[a]).floor() as i64).clamp(0, i64::from(r.size[a]) - 1)
        });
        let step = d.map(|x| if x > 0. { 1i64 } else { -1 });
        // Only a face on the scene boundary is independent of the adjacent region.
        let mut blocked = !self.exposed[entry];
        loop {
            let idx = p[0] + i64::from(r.size[0]) * (p[2] + i64::from(r.size[2]) * p[1]);
            let s = states[self.offset + r.states.get(idx as u64) as usize];
            let relative: [f64; 3] = std::array::from_fn(|a| o[a] - p[a] as f64);
            if s.cube && !blocked {
                let at = |a: usize| relative[a] + d[a] * near;
                let u = at((entry + 1) % 3);
                let v = at((entry + 2) % 3);
                if (0.000001..0.999999).contains(&u)
                    && (0.000001..0.999999).contains(&v)
                    && (u - v).abs() > 0.000001
                    && (u + v - 1.).abs() > 0.000001
                {
                    return near;
                }
            }
            for face in &faces[s.first as usize..s.first as usize + usize::from(s.count)] {
                if let Some(depth) = face.hit(relative, d) {
                    return depth.min(limit);
                }
            }
            let next: [f64; 3] =
                std::array::from_fn(|a| (step[a].max(0) as f64 - relative[a]) / d[a]);
            entry = if next[0] < next[1] {
                if next[0] < next[2] { 0 } else { 2 }
            } else if next[1] < next[2] {
                1
            } else {
                2
            };
            near = next[entry];
            if near >= far {
                return limit;
            }
            p[entry] += step[entry];
            if p[entry] < 0 || p[entry] >= i64::from(r.size[entry]) {
                return limit;
            }
            blocked = s.culls;
        }
    }
}

impl Sparse {
    pub(super) fn build(
        renderer: &StreamingRenderer<'_>,
        scene: &Scene,
        snapshot: &MaterialSnapshot,
    ) -> Self {
        let camera = renderer.camera.clone();
        let (width, height) = (renderer.width as usize, renderer.height as usize);
        let columns = width.div_ceil(TILE);
        let rows = height.div_ceil(TILE);
        let mut side = 2;
        while columns * rows * (TILE / side).pow(2) * 4 > 64 << 20 {
            side *= 2;
        }
        let mut result = Self {
            camera,
            width,
            height,
            columns,
            side,
            tiles: Vec::new(),
            coarse: Vec::new(),
            padding: 1.,
            tiny: renderer.camera.scale() < 0.001,
            uncertain: Vec::new(),
        };
        // Bounding the loaded models also covers arbitrarily long overhangs.
        for key in scene.statistics.blocks.keys() {
            let block = snapshot.resolve(key);
            for &v in block
                .model
                .quads
                .iter()
                .flat_map(|q| q.vertices.iter().flatten())
            {
                result.padding = result.padding.max((f64::from(v) / 16. - 0.5).abs() + 0.5);
            }
        }
        if result.tiny {
            return result;
        }
        // The depth summary uses at most 64 MiB. Bound exception flags,
        // including region headers, separately; missing flags retain owners.
        let mut budget = 8 << 20;
        for r in &scene.regions {
            let bytes = r.palette.len() + 2 * size_of::<Vec<bool>>();
            if bytes > budget {
                break;
            }
            budget -= bytes;
            let mut flags = vec![false; r.palette.len()];
            let mut any = false;
            for (id, key) in r.used_palette() {
                let b = snapshot.resolve(key);
                flags[id] = is_pure_fluid(key)
                    || needs_water_style(key)
                    || b.model.quads.iter().any(|q| {
                        !stable(&result.camera, q.vertices)
                            || (q.layer.unwrap_or(b.layer) == RenderLayer::Translucent
                                && result.camera.scale() < 3.)
                    });
                any |= flags[id];
            }
            result.uncertain.push(if any { flags } else { Vec::new() });
        }
        result.tiles = vec![vec![f32::INFINITY; (TILE / side).pow(2)]; columns * rows];
        let index = blockscope_mesh::owner_index::RegionIndex::new(scene);
        for (batch, group) in scene.regions.chunks(MAX_REGIONS).enumerate() {
            let mut regions = Vec::new();
            let mut states = Vec::new();
            let mut faces = Vec::new();
            for (j, r) in group.iter().enumerate() {
                if r.size.contains(&0) || r.palette.len() > MAX_FLAGS {
                    continue;
                }
                let end = r.max_exclusive().expect("validated region");
                // A later region wins even where it contains only air. Do
                // not use an overwritten region as a source of depth.
                let mut overwritten = false;
                index.visit_box(r.origin, end, |other| {
                    overwritten |= other > batch * MAX_REGIONS + j
                });
                if overwritten {
                    continue;
                }
                if states.len() + r.palette.len() > MAX_FLAGS || faces.len() >= MAX_FACES {
                    result.draw(renderer, &mut regions, &states, &faces);
                    regions.clear();
                    states.clear();
                    faces.clear();
                }
                let offset = states.len();
                states.resize(offset + r.palette.len(), State::default());
                let mut useful = false;
                for (id, key) in r.used_palette() {
                    let block = snapshot.resolve(key);
                    let s = &mut states[offset + id];
                    s.culls = block.occludes();
                    if key.is_air() || is_pure_fluid(key) {
                        continue;
                    }
                    s.cube = full_cube(&block);
                    s.first = faces.len() as u32;
                    for q in &block.model.quads {
                        if faces.len() == MAX_FACES || s.count == 8 {
                            break;
                        }
                        if let Some(face) = Face::new(q, &block, renderer) {
                            faces.push(face);
                            s.count += 1;
                        }
                    }
                    useful |= s.cube || s.count > 0;
                }
                if !useful {
                    continue;
                }
                let mut bounds = [width, height, 0, 0];
                let mut near = f64::INFINITY;
                for k in 0..8 {
                    let p = result.camera.project(std::array::from_fn(|a| {
                        if k & (1 << a) == 0 {
                            r.origin[a] as f64
                        } else {
                            end[a] as f64
                        }
                    }));
                    for a in 0..2 {
                        bounds[a] = bounds[a].min(p[a] as usize);
                        bounds[a + 2] = bounds[a + 2].max(p[a].ceil() as usize);
                    }
                    near = near.min(p[2]);
                }
                regions.push(Projected {
                    region: r,
                    exposed: std::array::from_fn(|a| {
                        if result.camera.forward()[a] > 0. {
                            scene.bounds.min[a] == r.origin[a]
                        } else {
                            scene.bounds.max_exclusive[a] == end[a]
                        }
                    }),
                    bounds,
                    near,
                    offset,
                });
            }
            result.draw(renderer, &mut regions, &states, &faces);
        }
        // A page footprint can cover thousands of fine cells. Reduce the
        // farthest depth once more for page rejection; holes remain open.
        let n = TILE / side;
        result.coarse = result
            .tiles
            .iter()
            .map(|tile| {
                let mut coarse = [f32::NEG_INFINITY; 16];
                for (i, &z) in tile.iter().enumerate() {
                    let j = (i / n * 4 / n) * 4 + i % n * 4 / n;
                    coarse[j] = coarse[j].max(z);
                }
                coarse
            })
            .collect();
        result
    }

    fn draw(
        &mut self,
        renderer: &StreamingRenderer<'_>,
        regions: &mut [Projected<'_>],
        states: &[State],
        faces: &[Face],
    ) {
        if regions.is_empty() {
            return;
        }
        regions.sort_unstable_by(|a, b| a.near.total_cmp(&b.near));
        let mut jobs: Vec<_> = self.tiles.iter_mut().enumerate().collect();
        renderer.workers.for_each_mut(&mut jobs, |(id, tile)| {
            let x0 = *id % self.columns * TILE;
            let y0 = *id / self.columns * TILE;
            let mut depths = [f64::INFINITY; TILE * TILE];
            for region in regions.iter() {
                let [x, y, u, v] = region.bounds;
                let left = x.max(x0);
                let right = u.min(x0 + TILE).min(self.width);
                if left >= right {
                    continue;
                }
                for row in y.max(y0)..v.min(y0 + TILE).min(self.height) {
                    for col in left..right {
                        let z = &mut depths[(row - y0) * TILE + col - x0];
                        if *z > region.near {
                            *z = region.trace(
                                &self.camera,
                                [col as f64 + 0.5, row as f64 + 0.5],
                                *z,
                                states,
                                faces,
                            );
                        }
                    }
                }
            }
            let side = self.side;
            for (i, z) in tile.iter_mut().enumerate() {
                let start = i / (TILE / side) * side * TILE + i % (TILE / side) * side;
                let mut far = f64::NEG_INFINITY;
                for y in 0..side {
                    for x in 0..side {
                        far = far.max(depths[start + y * TILE + x]);
                    }
                }
                *z = z.min((far as f32).next_up());
            }
        });
    }

    fn intersects(&self, origin: [i64; 3], size: f64) -> bool {
        let [x, y, z] = self.camera.project(origin.map(|v| v as f64 + size * 0.5));
        let radius = (size * 0.5 + self.padding) * 1.733;
        let extent = radius * self.camera.scale() + 0.25;
        let left = (x - extent).floor();
        let right = (x + extent).ceil();
        let top = (y - extent).floor();
        let bottom = (y + extent).ceil();
        if self.tiny {
            return ((x - 0.5).round() - (x - 0.5)).abs() <= extent
                && ((y - 0.5).round() - (y - 0.5)).abs() <= extent;
        }
        let nearest = z - radius - 1. - z.abs() * 1e-6;
        let side = if size == 16. { 16 } else { self.side };
        for row in (top as usize / side)..=(bottom as usize).min(self.height - 1) / side {
            for col in (left as usize / side)..=(right as usize).min(self.width - 1) / side {
                let n = TILE / side;
                let index = row / n * self.columns + col / n;
                let tile: &[f32] = if size == 16. {
                    &self.coarse[index]
                } else {
                    &self.tiles[index]
                };
                if f64::from(tile[(row % n) * n + col % n]) >= nearest {
                    return true;
                }
            }
        }
        false
    }
}

impl OwnerFilter for Sparse {
    fn visible(&self, p: [i64; 3], region: usize, palette: usize) -> bool {
        self.intersects(p, 1.)
            || (!self.tiny
                && self
                    .uncertain
                    .get(region)
                    .is_none_or(|flags| !flags.is_empty() && flags[palette]))
    }
    fn page_visible(&self, p: [i32; 3], regions: &[usize]) -> bool {
        self.intersects(p.map(i64::from), 16.)
            || (!self.tiny
                && regions
                    .iter()
                    .any(|&r| self.uncertain.get(r).is_none_or(|flags| !flags.is_empty())))
    }
}
