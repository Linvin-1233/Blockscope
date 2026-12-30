//! Screen-space visibility for scenes whose bounding box is a poor grid.
//! Process clipped region rectangles per screen tile. A sample never walks
//! through the gap between disjoint regions or scans a list of regions.
use super::*;
use blockscope_scene::Region;
mod phase;

const TILE: usize = 64;
const MAX_REGIONS: usize = 16_384;
const MAX_FLAGS: usize = 1 << 20;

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
    tiles: Vec<Vec<f32>>,
    coarse: Vec<[f32; 16]>,
    padding: f64,
    support: [f64; 3],
    coverage_only: bool,
    uncertain: Vec<Vec<bool>>,
    phase: Option<phase::Palette>,
}

struct Projected<'a> {
    region: &'a Region,
    exposed: [bool; 3],
    bounds: [usize; 4],
    near: f64,
    offset: usize,
    air: Option<Air>,
}

// A region-local hierarchy only for sparse packed arrays. Inspect groups
// of 16 contiguous palette indices at once; unaligned border bits can
// conservatively turn an empty row into an occupied one.
struct Air {
    width: usize,
    depth: usize,
    cells: Vec<crate::dda::Occupancy>,
}

// Range of possible occupied depths per 16x16 screen patch. Skipping a
// candidate blocker can only retain extra geometry, never remove it.
struct Intervals {
    columns: usize,
    ranges: Vec<[f32; 2]>,
}

impl Intervals {
    fn new(renderer: &StreamingRenderer<'_>, region: &Projected<'_>) -> Option<Self> {
        let air = region.air.as_ref()?;
        let columns = renderer.width.div_ceil(16) as usize;
        let rows = renderer.height.div_ceil(16) as usize;
        let mut ranges = vec![[f32::INFINITY, f32::NEG_INFINITY]; columns * rows];
        let radius = 8. * 3f64.sqrt();
        let extent = radius * renderer.camera.scale() + 1.;
        for (i, mask) in air.cells.iter().enumerate() {
            if mask.step([0; 3]) == 16 {
                continue;
            }
            let page = [
                i % air.width,
                i / air.width / air.depth,
                i / air.width % air.depth,
            ];
            let [x, y, z] = renderer.camera.project(std::array::from_fn(|a| {
                region.region.origin[a] as f64 + (page[a] * 16 + 8) as f64
            }));
            let near = ((z - radius) as f32).next_down();
            let far = ((z + radius) as f32).next_up();
            for b in (y - extent) as usize / 16..=((y + extent) as usize / 16).min(rows - 1) {
                for a in (x - extent) as usize / 16..=((x + extent) as usize / 16).min(columns - 1)
                {
                    let v = &mut ranges[b * columns + a];
                    v[0] = v[0].min(near);
                    v[1] = v[1].max(far);
                }
            }
        }
        Some(Self { columns, ranges })
    }
}

impl Air {
    fn build(
        renderer: &StreamingRenderer<'_>,
        region: &Region,
        budget: &mut usize,
    ) -> Option<Self> {
        if region.volume() < 1 << 20 || !region.palette.first()?.is_air() {
            return None;
        }
        let [sx, sy, sz] = region.size.map(|v| v as usize);
        let [width, height, depth] = [sx, sy, sz].map(|v| v.div_ceil(16));
        let n = width.checked_mul(height)?.checked_mul(depth)?;
        let bytes = n.checked_mul(size_of::<crate::dda::Occupancy>())?;
        if bytes > *budget {
            return None;
        }
        let (words, repeats) = region.states.word_pattern();
        if repeats > 1
            || words
                .iter()
                .step_by((words.len() / 1024).max(1))
                .filter(|&&v| v == 0)
                .count()
                < 512
        {
            return None;
        }
        *budget -= bytes;
        let bits = u64::from(region.states.bits());
        let mut cells = Vec::with_capacity(n);
        cells.resize_with(n, crate::dda::Occupancy::default);
        let mut slices: Vec<_> = cells.chunks_mut(512).enumerate().collect();
        renderer.workers.for_each_mut(&mut slices, |(chunk, dst)| {
            for (i, mask) in dst.iter_mut().enumerate() {
                let page = *chunk * 512 + i;
                let ox = page % width * 16;
                let oz = page / width % depth * 16;
                let oy = page / width / depth * 16;
                for y in oy..sy.min(oy + 16) {
                    for z in oz..sz.min(oz + 16) {
                        let row = sx * (z + sz * y);
                        let first = (row + ox) as u64 * bits / 64;
                        let last = ((row + sx.min(ox + 16)) as u64 * bits).div_ceil(64);
                        if words[first as usize..last as usize].iter().all(|&v| v == 0) {
                            continue;
                        }
                        for x in ox..sx.min(ox + 16) {
                            if region.states.get((row + x) as u64) != 0 {
                                mask.mark([x as i32, y as i32, z as i32]);
                            }
                        }
                    }
                }
            }
        });
        drop(slices);
        Some(Self {
            width,
            depth,
            cells,
        })
    }

    fn step(&self, p: [i64; 3]) -> i64 {
        let [x, y, z] = p.map(|a| a as usize / 16);
        i64::from(self.cells[x + self.width * (z + self.depth * y)].step(p.map(|v| v as i32)))
    }
}

#[derive(Default, Clone, Copy)]
struct State {
    cube: bool,
    culls: bool,
    witness: u8,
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
            if witnesses.covers(s.witness, relative, d, [0; 3], near, next[entry]) {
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
            padding: 0.,
            support,
            // Widely separated small models seldom hide one another. At
            // low projected density keep page/sample clipping but avoid
            // launching a depth pass over the full image.
            coverage_only,
            uncertain: Vec::new(),
            phase: None,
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
        result.phase = phase::Palette::new(&result.camera, scene, snapshot);
        // The depth summary uses at most 64 MiB. Bound exception flags,
        // including region headers, separately; missing flags retain owners.
        let mut flag_budget = 8 << 20;
        for r in &scene.regions {
            let bytes = r.palette.len() + 2 * size_of::<Vec<bool>>();
            if bytes > flag_budget {
                break;
            }
            flag_budget -= bytes;
            let mut flags = vec![false; r.palette.len()];
            let mut any = false;
            for (id, key) in r.used_palette() {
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
        result.tiles = vec![vec![f32::INFINITY; (TILE / side).pow(2)]; columns * rows];
        let index = blockscope_mesh::owner_index::RegionIndex::new(scene);
        for (batch, group) in scene.regions.chunks(MAX_REGIONS).enumerate() {
            let mut air_budget = 8 << 20;
            let mut regions = Vec::new();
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
                    if key.is_air() || is_pure_fluid(key) {
                        continue;
                    }
                    s.cube = full_cube(&block);
                    s.witness = witnesses.register(&result.camera, &block, 0);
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
                regions.push(Projected {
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
                *z = z.min((far as f32).next_up());
            }
        });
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
        let coarse = size == 16. && self.phase.is_none();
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
                let tile: &[f32] = if coarse {
                    &self.coarse[index]
                } else {
                    &self.tiles[index]
                };
                if f64::from(tile[((row & mask) << bits) + (col & mask)]) >= nearest {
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
        if !self.visible(p, region, palette) {
            return 0;
        }
        self.phase.as_ref().map_or(u64::MAX, |tables| {
            tables.lookup(&self.camera, p, region, palette)
        })
    }
    fn visible(&self, p: [i64; 3], region: usize, palette: usize) -> bool {
        self.intersects(p, 1.)
            || (!self.coverage_only
                && self
                    .uncertain
                    .get(region)
                    .is_none_or(|flags| !flags.is_empty() && flags[palette]))
    }
    fn page_visible(&self, p: [i32; 3], regions: &[usize]) -> bool {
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
        tiles: vec![vec![f32::INFINITY; 1024]],
        coarse: vec![[f32::INFINITY; 16]],
        padding: 0.,
        coverage_only: false,
        uncertain: Vec::new(),
        phase: None,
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
