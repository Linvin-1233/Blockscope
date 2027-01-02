//! Screen-space visibility for scenes whose bounding box is a poor grid.
//! Process clipped region rectangles per screen tile. A sample never walks
//! through the gap between disjoint regions or scans a list of regions.
use super::*;
use blockscope_scene::Region;
mod atlas;
mod phase;
mod rays;

const TILE: usize = 64;
const MAX_REGIONS: usize = 16_384;
const MAX_FLAGS: usize = 1 << 17;

// One ray can span a region larger than the entire speculative budget.
struct Walk<'a> {
    budget: &'a cost::Budget,
    pending: u64,
}

impl Walk<'_> {
    fn step(&mut self) -> bool {
        self.pending += 1;
        self.pending < 4096 || self.budget.charge(std::mem::take(&mut self.pending))
    }
}

pub(super) struct Sparse {
    camera: Camera,
    width: usize,
    height: usize,
    columns: usize,
    side: usize,
    tiles: Vec<Vec<u16>>,
    depth: Depth,
    coarse: Vec<[u16; 16]>,
    padding: f64,
    support: [f64; 3],
    coverage_only: bool,
    segments: bool,
    uncertain: Vec<Vec<bool>>,
    atlas: Option<atlas::Palette>,
}

// Round blocker depths up and candidate depths down. The last code is
// always open, including when a bound lies outside the encoded interval.
#[derive(Clone, Copy)]
struct Depth {
    start: f64,
    unit: f64,
}
impl Depth {
    fn new(scene: &Scene, camera: &Camera) -> Self {
        let d = camera.forward();
        let start = camera.project(std::array::from_fn(|a| {
            if d[a] > 0. {
                scene.bounds.min[a] as f64
            } else {
                scene.bounds.max_exclusive[a] as f64
            }
        }))[2]
            - 2.;
        let span = (0..3)
            .map(|a| {
                d[a].abs() * scene.bounds.max_exclusive[a].abs_diff(scene.bounds.min[a]) as f64
            })
            .sum::<f64>();
        Self {
            start,
            unit: (span + 4.) / 65534.,
        }
    }
    fn encode(self, z: f64) -> u16 {
        ((z - self.start) / self.unit) as u16
    }
    fn decode(self, z: u16) -> f64 {
        if z == u16::MAX {
            f64::INFINITY
        } else {
            self.start + (f64::from(z) + 1.) * self.unit
        }
    }
}

struct Projected<'a> {
    region: &'a Region,
    exposed: [bool; 3],
    open: [bool; 6],
    uniform: Option<usize>,
    bounds: [usize; 4],
    near: f64,
    offset: usize,
    air: Option<Air>,
}

mod air;
use air::{Air, Intervals};
#[derive(Default, Clone, Copy)]
struct State<'a> {
    cube: bool,
    culls: bool,
    culls_same_state: bool,
    witness: u8,
    table: Option<&'a atlas::Table>,
}

impl Projected<'_> {
    fn trace(
        &self,
        camera: &Camera,
        xy: [f64; 2],
        limit: f64,
        interval: [f64; 2],
        models: (&[State], &Models),
        walk: &mut Walk<'_>,
    ) -> f64 {
        let (states, witnesses) = models;
        let d = camera.forward();
        let r = self.region;
        let o: [f64; 3] =
            std::array::from_fn(|a| camera.ray_origin_component(a, xy) - r.origin[a] as f64);
        let mut near = f64::NEG_INFINITY;
        let mut entry = 0;
        let mut far = limit.min(interval[1]);
        for a in 0..3 {
            let first = -o[a] / d[a];
            let last = (f64::from(r.size[a]) - o[a]) / d[a];
            if first.min(last) > near {
                near = first.min(last);
                entry = a;
            }
            far = far.min(first.max(last));
        }
        let clipped = near < interval[0];
        near = near.max(interval[0]);
        if near >= far {
            return limit;
        }
        let mut p: [i64; 3] = std::array::from_fn(|a| {
            ((o[a] + near * d[a]).floor() as i64).clamp(0, i64::from(r.size[a]) - 1)
        });
        let step = d.map(|x| if x > 0. { 1i64 } else { -1 });
        // Only a face on the scene boundary is independent of the adjacent region.
        let mut blocked = clipped || !self.exposed[entry];
        loop {
            if !walk.step() {
                return limit;
            }
            if let Some(air) = &self.air {
                let stride = air.step(p);
                if stride > 1 {
                    let plane: [i64; 3] =
                        std::array::from_fn(|a| (p[a] / stride + i64::from(step[a] > 0)) * stride);
                    let exits: [f64; 3] = std::array::from_fn(|a| (plane[a] as f64 - o[a]) / d[a]);
                    entry = if exits[0] < exits[1] {
                        if exits[0] < exits[2] { 0 } else { 2 }
                    } else if exits[1] < exits[2] {
                        1
                    } else {
                        2
                    };
                    near = exits[entry];
                    if near >= far {
                        return limit;
                    }
                    // Do not undo an earlier negative-axis crossing at a
                    // simultaneous edge when floor rounds to the upper cell.
                    p = std::array::from_fn(|a| {
                        let cell = ((o[a] + near * d[a]).floor() as i64)
                            .clamp(0, i64::from(r.size[a]) - 1);
                        if step[a] < 0 {
                            p[a].min(cell)
                        } else {
                            p[a].max(cell)
                        }
                    });
                    p[entry] = plane[entry] + step[entry].min(0);
                    if p[entry] < 0 || p[entry] >= i64::from(r.size[entry]) {
                        return limit;
                    }
                    // At an edge the neighbor outside the skipped subcell
                    // might have suppressed a face. Ignore ambiguous entries.
                    blocked = false;
                    continue;
                }
            }
            let idx = p[0] + i64::from(r.size[0]) * (p[2] + i64::from(r.size[2]) * p[1]);
            let slot = self
                .uniform
                .unwrap_or_else(|| r.states.get(idx as u64) as usize);
            let s = states[self.offset + slot];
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
            if let Some(table) = s.table {
                let dot = |basis: [f64; 3]| {
                    (relative[0] - 0.5) * basis[0]
                        + (relative[1] - 0.5) * basis[1]
                        + (relative[2] - 0.5) * basis[2]
                };
                let sample = table.sample(dot(camera.right()), -dot(camera.up()));
                if let Some(face) = sample.blocker
                    && face.is_none_or(|face| {
                        let delta = face.offset();
                        let [x, y, z]: [i64; 3] = std::array::from_fn(|a| p[a] + delta[a]);
                        if [x, y, z]
                            .into_iter()
                            .zip(r.size)
                            .any(|(v, n)| v < 0 || v >= i64::from(n))
                        {
                            return self.open[face as usize];
                        }
                        if self.uniform.is_some() {
                            return !s.culls && !s.culls_same_state;
                        }
                        let other = r
                            .states
                            .get((x + i64::from(r.size[0]) * (z + i64::from(r.size[2]) * y)) as u64)
                            as usize;
                        !states[self.offset + other].culls
                            && (!s.culls_same_state
                                || (slot != other && r.palette[slot] != r.palette[other]))
                    })
                {
                    return limit.min(-dot(d) + f64::from(sample.far) * table.extent / 128.);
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
            // A witness precedes the exit. The exit is a conservative upper
            // bound shared with the ordinary sample walk, even at edge ties.
            if witnesses.covers(s.witness, relative, d, [0; 3], [near, next[entry]], None) {
                return next[entry].min(limit);
            }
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
        coverage_only: bool,
        budget: &cost::Budget,
    ) -> Option<Self> {
        let camera = renderer.camera.clone();
        let support = [camera.right(), camera.up(), camera.forward()]
            .map(|axis| axis.into_iter().map(f64::abs).sum());
        let (width, height) = (renderer.width as usize, renderer.height as usize);
        let columns = width.div_ceil(TILE);
        let rows = height.div_ceil(TILE);
        let mut side = if camera.scale() >= 3. { 2 } else { 1 };
        while columns * rows * (TILE / side).pow(2) * 2 > 64 << 20 {
            side *= 2;
        }
        let mut result = Self {
            camera,
            width,
            height,
            columns,
            side,
            tiles: Vec::new(),
            depth: Depth::new(scene, &renderer.camera),
            coarse: Vec::new(),
            padding: 0.,
            support,
            // Widely separated small models seldom hide one another. At
            // low projected density keep page/sample clipping but avoid
            // launching a depth pass over the full image.
            coverage_only,
            segments: false,
            uncertain: Vec::new(),
            atlas: None,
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
                // The unit cell is already in the radius used by intersects.
                // Reserve only the part outside it, plus page-local rounding.
                result.padding = result.padding.max((f64::from(v) / 16. - 0.5).abs() - 0.5);
            }
        }
        if result.coverage_only {
            let half = 0.5 + result.padding + 0.00001;
            let useful = support[..2]
                .iter()
                .any(|axis| half * result.camera.scale() * axis < 0.25);
            return useful.then_some(result);
        }
        result.atlas = atlas::Palette::new(renderer, scene, snapshot);
        // The depth summary uses at most 64 MiB. Bound exception flags,
        // including region headers, separately; missing flags retain owners.
        let mut flag_budget = 8 << 20;
        for (region, r) in scene.regions.iter().enumerate() {
            let bytes = r.palette.len() + 2 * size_of::<Vec<bool>>();
            if bytes > flag_budget {
                break;
            }
            flag_budget -= bytes;
            let mut flags = vec![false; r.palette.len()];
            let mut any = false;
            for (id, key) in r.used_palette() {
                if result
                    .atlas
                    .as_ref()
                    .and_then(|p| p.get(region, id))
                    .is_some()
                {
                    continue;
                }
                let b = snapshot.resolve(key);
                flags[id] = is_pure_fluid(key)
                    || ((result.camera.scale() < 3. || uncertain_water_surface(&result.camera))
                        && needs_water_style(key))
                    || b.model.quads.iter().any(|q| {
                        !stable(&result.camera, q.vertices)
                            || (q.layer.unwrap_or(b.layer) == RenderLayer::Translucent
                                && result.camera.scale() < 3.)
                    });
                any |= flags[id];
            }
            result.uncertain.push(if any { flags } else { Vec::new() });
        }
        result.segments = side == 1
            && result.camera.scale() < 0.4
            && result.padding == 0.
            && result.atlas.is_some()
            && scene.regions.iter().enumerate().all(|(i, r)| {
                r.used_palette().all(|(id, key)| {
                    key.is_air() || result.atlas.as_ref().unwrap().get(i, id).is_some()
                })
            });
        result.tiles = vec![vec![u16::MAX; (TILE / side).pow(2)]; columns * rows];
        let atlas = result.atlas.take();
        let index = blockscope_mesh::owner_index::RegionIndex::new(scene);
        for (batch, group) in scene.regions.chunks(MAX_REGIONS).enumerate() {
            let mut air_budget = 8 << 20;
            let mut regions = Vec::with_capacity(group.len());
            let mut states = Vec::new();
            let mut witnesses = Models::new();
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
                if states.len() + r.palette.len() > MAX_FLAGS {
                    result.draw(renderer, &mut regions, &states, &witnesses, budget);
                    if budget.exhausted() {
                        return None;
                    }
                    regions.clear();
                    states.clear();
                    witnesses = Models::new();
                }
                let offset = states.len();
                states.resize(offset + r.palette.len(), State::default());
                let mut useful = false;
                for (id, key) in r.used_palette() {
                    let block = snapshot.resolve(key);
                    let s = &mut states[offset + id];
                    s.culls = block.occludes();
                    s.culls_same_state = key.culls_same_state();
                    if key.is_air() || is_pure_fluid(key) {
                        continue;
                    }

                    s.table = atlas
                        .as_ref()
                        .and_then(|p| p.get(batch * MAX_REGIONS + j, id))
                        .filter(|t| t.blocks && key.name != "minecraft:end_gateway");
                    // An atlas bin straddling a diagonal can repeat down a
                    // whole column. Resolve that ambiguity on the exact ray
                    // for axis-aligned interiors before stepping farther.
                    s.cube = s.table.is_none() && full_cube(&block);
                    s.witness = witnesses.register(&result.camera, &block, 0);
                    useful |= s.table.is_some();
                    useful |= s.cube || s.witness != 0;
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
                // Even an inset face can be culled against a neighbouring
                // region. Only use it at the boundary if the entire slab is free.
                let open = FaceDirection::ALL.map(|face| {
                    let mut lo = r.origin;
                    let mut hi = end;
                    for (a, v) in face.offset().into_iter().enumerate() {
                        match v {
                            1 => {
                                lo[a] = end[a];
                                hi[a] = end[a].saturating_add(1);
                            }
                            -1 => {
                                hi[a] = r.origin[a];
                                lo[a] = r.origin[a].saturating_sub(1);
                            }
                            _ => {}
                        }
                    }
                    let mut free = true;
                    index.visit_box(lo, hi, |_| free = false);
                    free
                });
                regions.push(Projected {
                    open,
                    uniform: (r.used_palette().len() == 1)
                        .then(|| r.used_palette().next().unwrap().0),
                    region: r,
                    air: Air::build(renderer, r, &mut air_budget),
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
            result.draw(renderer, &mut regions, &states, &witnesses, budget);
            if budget.exhausted() {
                return None;
            }
        }
        result.atlas = atlas;
        // A page footprint can cover thousands of fine cells. Reduce the
        // farthest depth once more for page rejection; holes remain open.
        let n = TILE / side;
        result.coarse = result
            .tiles
            .iter()
            .map(|tile| {
                let mut coarse = [0; 16];
                for (i, &z) in tile.iter().enumerate() {
                    let j = (i / n * 4 / n) * 4 + i % n * 4 / n;
                    coarse[j] = coarse[j].max(z);
                }
                coarse
            })
            .collect();
        Some(result)
    }

    fn draw(
        &mut self,
        renderer: &StreamingRenderer<'_>,
        regions: &mut [Projected<'_>],
        states: &[State],
        witnesses: &Models,
        budget: &cost::Budget,
    ) {
        if regions.is_empty() {
            return;
        }
        regions.sort_unstable_by(|a, b| a.near.total_cmp(&b.near));
        let spans = if regions.len() == 1 {
            Intervals::new(renderer, &regions[0])
        } else {
            None
        };
        let mut jobs: Vec<_> = self.tiles.iter_mut().enumerate().collect();
        renderer.workers.for_each_mut(&mut jobs, |(id, tile)| {
            if budget.exhausted() {
                return;
            }
            let mut walk = Walk { budget, pending: 0 };
            let x0 = *id % self.columns * TILE;
            let y0 = *id / self.columns * TILE;
            let mut depths = [f64::INFINITY; TILE * TILE];
            for region in regions.iter() {
                if !walk.step() {
                    return;
                }
                let [x, y, u, v] = region.bounds;
                let left = x.max(x0);
                let right = u.min(x0 + TILE).min(self.width);
                if left >= right {
                    continue;
                }
                for row in y.max(y0)..v.min(y0 + TILE).min(self.height) {
                    for col in left..right {
                        if !walk.step() {
                            return;
                        }
                        let z = &mut depths[(row - y0) * TILE + col - x0];
                        let interval = spans
                            .as_ref()
                            .map_or([f64::NEG_INFINITY, f64::INFINITY], |s| {
                                s.ranges[row / 16 * s.columns + col / 16].map(f64::from)
                            });
                        if *z > region.near && *z > interval[0] {
                            *z = region.trace(
                                &self.camera,
                                [col as f64 + 0.5, row as f64 + 0.5],
                                *z,
                                interval,
                                (states, witnesses),
                                &mut walk,
                            );
                            if budget.exhausted() {
                                return;
                            }
                        }
                    }
                }
            }
            if !budget.charge(walk.pending) {
                return;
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
                *z = (*z).min(self.depth.encode(far));
            }
        });
    }

    fn depth_at(&self, x: usize, y: usize) -> f64 {
        let tile = &self.tiles[y / TILE * self.columns + x / TILE];
        self.depth
            .decode(tile[y % TILE / self.side * (TILE / self.side) + x % TILE / self.side])
    }

    fn lookup(&self, p: [i64; 3], table: &atlas::Table) -> u64 {
        let [x, y, z] = self.camera.project(p.map(|v| v as f64 + 0.5));
        let scale = self.camera.scale();
        let ex = scale * table.extent * (self.support[0] * 0.5 + 0.00002);
        let ey = scale * table.extent * (self.support[1] * 0.5 + 0.00002);
        let mut faces = 0;
        for j in (y - ey - 0.5).ceil() as usize..((y + ey + 0.5) as usize).min(self.height) {
            for i in (x - ex - 0.5).ceil() as usize..((x + ex + 0.5) as usize).min(self.width) {
                let limit = self.depth_at(i, j);
                if limit < z - 0.87 * table.extent {
                    continue;
                }
                let sample =
                    table.sample((i as f64 + 0.5 - x) / scale, (j as f64 + 0.5 - y) / scale);
                if z + f64::from(sample.near) * table.extent / 128. <= limit {
                    faces |= sample.faces;
                }
            }
        }
        faces
    }

    fn intersects(&self, origin: [i64; 3], size: f64) -> bool {
        let [x, y, z] = self.camera.project(origin.map(|v| v as f64 + size * 0.5));
        // The extremum of dot(axis, corner) is the half-side times
        // sum(abs(axis)). Test half-integer sample centers, with the
        // quarter-pixel edge guard retained on both sides.
        let half = size * 0.5 + self.padding + 0.00001;
        let [dx, dy, dz] = self.support;
        let scale = half * self.camera.scale();
        let ex = scale * dx + 0.25;
        let ey = scale * dy + 0.25;
        let left = (x - ex - 0.5).ceil();
        let right = (x + ex - 0.5).floor();
        let top = (y - ey - 0.5).ceil();
        let bottom = (y + ey - 0.5).floor();
        if left > right || top > bottom {
            return false;
        }
        if self.coverage_only {
            return right >= 0.
                && bottom >= 0.
                && left < self.width as f64
                && top < self.height as f64;
        }
        let nearest = z - half * dz - 1. - z.abs() * 1e-6;
        let coarse = size == 16. && self.atlas.is_none();
        let shift = if coarse {
            4
        } else {
            self.side.trailing_zeros()
        };
        let bits = 6 - shift;
        let mask = (1 << bits) - 1;
        for row in (top as usize >> shift)..=((bottom as usize).min(self.height - 1) >> shift) {
            for col in (left as usize >> shift)..=((right as usize).min(self.width - 1) >> shift) {
                let index = (row >> bits) * self.columns + (col >> bits);
                let tile: &[u16] = if coarse {
                    &self.coarse[index]
                } else {
                    &self.tiles[index]
                };
                if tile[((row & mask) << bits) + (col & mask)] >= self.depth.encode(nearest) {
                    return true;
                }
            }
        }
        false
    }
}

impl OwnerFilter for Sparse {
    fn faces(&self, p: [i64; 3], region: usize, palette: usize) -> u32 {
        let mask = self.model_faces(p, region, palette, 32);
        if mask > u64::from(u32::MAX) {
            u32::MAX
        } else {
            mask as u32
        }
    }
    fn model_faces(&self, p: [i64; 3], region: usize, palette: usize, _: usize) -> u64 {
        if let Some(table) = self.atlas.as_ref().and_then(|t| t.get(region, palette)) {
            return self.lookup(p, table);
        }
        if self.visible(p, region, palette) {
            self.atlas
                .as_ref()
                .and_then(|a| a.wide(region, palette))
                .map_or(u64::MAX, |t| t.lookup(&self.camera, p))
        } else {
            0
        }
    }
    fn visible(&self, p: [i64; 3], region: usize, palette: usize) -> bool {
        if let Some(table) = self.atlas.as_ref().and_then(|t| t.get(region, palette)) {
            return self.lookup(p, table) != 0;
        }
        self.intersects(p, 1.)
            || (!self.coverage_only
                && self
                    .uncertain
                    .get(region)
                    .is_none_or(|flags| !flags.is_empty() && flags[palette]))
    }
    fn candidates(&self, p: [i32; 3]) -> Option<[u16; 256]> {
        self.segments.then(|| {
            let mut rows = [0; 256];
            self.segments(p, Some(&mut rows));
            rows
        })
    }
    fn page_visible(&self, p: [i32; 3], regions: &[usize]) -> bool {
        if self.segments {
            return self.segments(p, None);
        }
        self.intersects(p.map(i64::from), 16.)
            || (!self.coverage_only
                && regions
                    .iter()
                    .any(|&r| self.uncertain.get(r).is_none_or(|flags| !flags.is_empty())))
    }
}

#[test]
fn a_small_projected_box_between_sample_centers_skips_open_depth() {
    let camera = Camera::new(
        &blockscope_scene::Bounds {
            min: [0; 3],
            max_exclusive: [400; 3],
        },
        &crate::RenderOptions {
            width: 64,
            height: 64,
            supersample: 1,
            padding: 0.,
            camera_target: Some([0.5; 3]),
            ..Default::default()
        },
    )
    .unwrap();
    let summary = Sparse {
        support: [2.; 3],
        camera,
        width: 64,
        height: 64,
        columns: 1,
        side: 2,
        depth: Depth {
            start: 0.,
            unit: 1.,
        },
        segments: false,
        tiles: vec![vec![u16::MAX; 1024]],
        coarse: vec![[u16::MAX; 16]],
        padding: 0.,
        coverage_only: false,
        uncertain: Vec::new(),
        atlas: None,
    };
    assert!(!summary.intersects([0; 3], 1.));
    assert!(summary.intersects([0; 3], 16.));
}

#[test]
fn unaligned_sparse_rows_keep_the_last_occupied_subcell() {
    use blockscope_scene::{BlockStateKey, PackedIndices};
    let size = [129, 128, 65];
    let mut values = vec![0; 129 * 128 * 65];
    let last = values.len() - 1;
    values[last] = 1;
    let scene = Scene::new(
        Default::default(),
        vec![Region {
            name: "thin".into(),
            origin: [-3000; 3],
            size,
            data_version: 3700,
            palette: vec![
                BlockStateKey::simple("minecraft:air"),
                BlockStateKey::simple("minecraft:stone"),
            ],
            states: PackedIndices::from_values(2, &values).unwrap(),
            block_entities: vec![],
            entities: vec![],
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        vec![],
    )
    .unwrap();
    let options = crate::RenderOptions {
        width: 32,
        height: 32,
        padding: 0.,
        threads: 1,
        ..Default::default()
    };
    let renderer = StreamingRenderer::new(&scene, &options, None).unwrap();
    let mut budget = 8 << 20;
    let air = Air::build(&renderer, &scene.regions[0], &mut budget).unwrap();
    assert_eq!(air.step([0, 0, 0]), 16);
    assert_eq!(air.step([128, 112, 64]), 4);
    assert_eq!(air.step([128, 127, 64]), 1);
    assert!(Air::build(&renderer, &scene.regions[0], &mut 0).is_none());
}
