use super::*;

// Along a horizontal axis, screen Y is constant. Even for nominally
// perpendicular views cos(yaw) may be nonzero. Partition each column
// where a vertex's projected X can round differently.
pub(in crate::rasterizer::stream::pull) struct Columns {
    cuts: HashMap<i64, Vec<(i64, usize)>>,
    owners: Vec<Vec<(usize, u64)>>,
    changes: Vec<Changes>,
    suppressed: HashMap<(i64, i64), Vec<i64>>,
}

const SIDE: usize = 8;
#[derive(Default)]
struct Changes {
    // Half-open mixed runs per transverse tile. An empty interval marks
    // the boundary between two different uniform runs.
    runs: Vec<Vec<(i64, i64)>>,
    repeated: bool,
}

impl Changes {
    fn new(r: &blockscope_scene::Region, a: usize) -> Self {
        if r.used_palette().len() == 1 {
            return Self::default();
        }
        let (words, repeats) = r.states.word_pattern();
        if repeats != 1 {
            return Self {
                repeated: true,
                ..Default::default()
            };
        }
        let size = r.size.map(|v| v as usize);
        let [w, _, d] = size;
        let bits = usize::from(r.states.bits());
        let uniform = |lo: [usize; 3]| {
            let end: [usize; 3] = std::array::from_fn(|j| (lo[j] + SIDE).min(size[j]));
            let index = |y, z| lo[0] + w * (z + d * y);
            let slot = r.states.get(index(lo[1], lo[2]) as u64);
            let width = (end[0] - lo[0]) * bits;
            let mut pattern = u64::from(slot);
            let mut n = bits;
            while n < width.min(64) {
                pattern |= pattern << n;
                n *= 2;
            }
            for y in lo[1]..end[1] {
                for z in lo[2]..end[2] {
                    let start = index(y, z);
                    if width > 64 {
                        if (start..start + end[0] - lo[0]).any(|i| r.states.get(i as u64) != slot) {
                            return None;
                        }
                        continue;
                    }
                    let bit = start * bits;
                    let shift = bit % 64;
                    let mut row = (words[bit / 64] as u64) >> shift;
                    if shift + width > 64 {
                        row |= (words[bit / 64 + 1] as u64) << (64 - shift);
                    }
                    if (row ^ pattern) & (u64::MAX >> (64 - width)) != 0 {
                        return None;
                    }
                }
            }
            Some(slot)
        };
        let mut runs = Vec::new();
        let b = 2 - a;
        for y in (0..size[1]).step_by(SIDE) {
            for x in (0..size[b]).step_by(SIDE) {
                let mut row: Vec<(i64, i64)> = Vec::new();
                let mut prev = None;
                for z in (0..size[a]).step_by(SIDE) {
                    let mut p = [0, y, 0];
                    p[b] = x;
                    p[a] = z;
                    let slot = uniform(p);
                    let start = r.origin[a] + z as i64;
                    if slot.is_none() {
                        let end = r.origin[a] + (z + SIDE).min(size[a]) as i64;
                        if let Some(last) = row.last_mut()
                            && last.1 == start
                        {
                            last.1 = end;
                        } else {
                            row.push((start, end));
                        }
                    } else if prev.is_some() && prev != slot {
                        row.push((start, start));
                    }
                    prev = slot;
                }
                runs.push(row);
            }
        }
        Self {
            runs,
            repeated: false,
        }
    }
}

impl Columns {
    pub(in crate::rasterizer::stream::pull) fn new(g: &Grid) -> Self {
        let a = g.axis;
        let b = 2 - a;
        let lo = g.scene.bounds.min;
        let hi = g.scene.bounds.max_exclusive;
        let workers = Workers::new(if BARE_WASM {
            1
        } else {
            worker_count(g.options.threads, g.scene.regions.len())
        });
        let changes = workers.map(g.scene.regions.iter().collect(), |_, r| Changes::new(r, a));
        let mut suppressed = HashMap::<_, Vec<_>>::new();
        for p in g.suppressed.into_iter().flatten() {
            suppressed.entry((p[b], p[1])).or_default().push(p[a]);
        }
        if g.camera.right()[a] == 0. {
            return Self {
                cuts: HashMap::new(),
                owners: vec![],
                changes,
                suppressed,
            };
        }
        let mut coords = Vec::new();
        for m in g.models.iter().filter(|m| m.repeatable) {
            for f in &m.faces {
                coords.extend(f.vertices.iter().map(|p| (p[b], p[a])));
            }
        }
        let compare =
            |x: &(f32, f32), y: &(f32, f32)| x.0.total_cmp(&y.0).then_with(|| x.1.total_cmp(&y.1));
        coords.sort_unstable_by(compare);
        coords.dedup_by(|x, y| compare(x, y).is_eq());
        let mut owners = vec![Vec::new(); coords.len()];
        let mut cuts = HashMap::new();
        {
            for (id, m) in g.models.iter().enumerate().filter(|(_, m)| m.repeatable) {
                for (face, f) in m.faces.iter().enumerate() {
                    for v in f.vertices {
                        let i = coords.partition_point(|x| compare(x, &(v[b], v[a])).is_lt());
                        if let Some((last, mask)) = owners[i].last_mut()
                            && *last == id
                        {
                            *mask |= 1u64 << face;
                        } else {
                            owners[i].push((id, 1u64 << face));
                        }
                    }
                }
            }
            let left = g.camera.ray_origin_component(b, [0., 0.]);
            let right = g
                .camera
                .ray_origin_component(b, [f64::from(g.options.internal_width()), 0.]);
            let first = lo[b].max((left.min(right) - 2.).floor() as i64);
            let last = hi[b].min((left.max(right) + 2.).ceil() as i64);
            for x in first..last {
                let mut breaks = Vec::new();
                for (i, &(dx, dz)) in coords.iter().enumerate() {
                    let project = |z: i64| {
                        let mut p = [0.; 3];
                        p[b] = (x & !15) as f64 + f64::from((x & 15) as f32 + dx);
                        // Page-local rounding preserves monotonicity between
                        // consecutive integer owners of the same vertex.
                        p[a] = (z & !15) as f64 + f64::from((z & 15) as f32 + dz);
                        g.camera.project(p)[0]
                    };
                    let mut start = lo[a];
                    let end = hi[a] - 1;
                    let last = project(end);
                    while project(start) != last {
                        let first = project(start);
                        let mut l = start;
                        let mut h = end;
                        while h - l > 1 {
                            let mid = l + (h - l) / 2;
                            if project(mid) == first {
                                l = mid;
                            } else {
                                h = mid;
                            }
                        }
                        let stop = if g.camera.forward()[a] < 0. { h - 1 } else { h };
                        breaks.push((stop, i));
                        start = h;
                    }
                }
                breaks.sort_unstable();
                breaks.dedup();
                if g.camera.forward()[a] < 0. {
                    breaks.reverse();
                }
                if !breaks.is_empty() {
                    cuts.insert(x, breaks);
                }
            }
        }
        Self {
            cuts,
            owners,
            changes,
            suppressed,
        }
    }
}

#[derive(Default)]
pub(super) struct Coverage {
    entries: Vec<(usize, u64)>,
    columns: Vec<Column>,
    pending: [Vec<(Pos, usize)>; 32],
}
#[derive(Default)]
struct Column {
    cursor: usize,
    next: i64,
    edges: Vec<i64>,
    varying: Vec<(i64, i64)>,
}
impl Column {
    // Every interval has a distinct front and back cap. Interior
    // neighbors stay fixed until a region or a projected vertex changes.
    fn advance(&self, z: i64, step: i64) -> i64 {
        let n = self.varying.partition_point(|&(l, _)| l <= z);
        if n > 0 && z < self.varying[n - 1].1 {
            return 1;
        }
        let i = self.edges.partition_point(|&v| v <= z);
        if step > 0 {
            (self.edges[i] - z - 1).max(1)
        } else {
            (z - self.edges[i - 1]).max(1)
        }
    }
}
impl Coverage {
    pub(super) fn reset(
        &mut self,
        g: &Grid,
        x: std::ops::RangeInclusive<i64>,
        y: std::ops::RangeInclusive<i64>,
    ) {
        self.entries.clear();
        self.entries
            .resize(x.clone().count() * y.clone().count() * 64, (usize::MAX, 0));
        self.columns
            .resize_with(x.clone().count() * y.clone().count(), Column::default);
        let a = g.axis;
        let b = 2 - a;
        let columns = g.columns.as_ref().unwrap();
        for (col, (x, y)) in self
            .columns
            .iter_mut()
            .zip(x.flat_map(|x| y.clone().map(move |y| (x, y))))
        {
            col.edges.clear();
            col.varying.clear();
            col.cursor = 0;
            col.next = 0;
            let mut lo = g.scene.bounds.min;
            let mut hi = g.scene.bounds.max_exclusive;
            lo[b] = x - 1;
            hi[b] = x + 2;
            lo[1] = y - 1;
            hi[1] = y + 2;
            col.edges.extend([lo[a], hi[a]]);
            g.index.visit_box(lo, hi, |i| {
                let r = &g.scene.regions[i];
                let l = r.origin[a];
                let h = l + i64::from(r.size[a]);
                let changes = &columns.changes[i];
                if changes.repeated {
                    col.varying.push((l, h));
                } else if !changes.runs.is_empty() {
                    let tiles = |j: usize| {
                        let start = (lo[j] - r.origin[j]).max(0) as usize;
                        let end = ((hi[j] - r.origin[j]) as usize).min(r.size[j] as usize);
                        start / SIDE..end.div_ceil(SIDE)
                    };
                    let stride = (r.size[b] as usize).div_ceil(SIDE);
                    for y in tiles(1) {
                        for x in tiles(b) {
                            for &(start, end) in &changes.runs[x + y * stride] {
                                col.edges.push(start);
                                if start != end {
                                    col.edges.push(end);
                                    col.varying.push((start, end));
                                }
                            }
                        }
                    }
                }
                col.edges.extend([l, h]);
            });
            if !columns.suppressed.is_empty() {
                for x in lo[b]..hi[b] {
                    for y in lo[1]..hi[1] {
                        for &z in columns.suppressed.get(&(x, y)).into_iter().flatten() {
                            col.edges.extend([z, z + 1]);
                        }
                    }
                }
            }
            // Overlapping tiles and regions may contribute nested intervals.
            col.varying.sort_unstable();
            let mut end = i64::MIN;
            for (_, h) in &mut col.varying {
                end = end.max(*h);
                *h = end;
            }
            col.edges.sort_unstable();
            col.edges.dedup();
        }
    }
    #[inline]
    pub(super) fn mask(&mut self, g: &Grid, p: Pos, id: usize, column: usize) -> u64 {
        let (tag, visited) = &mut self.entries[column * 64 + id % 64];
        if *tag != id {
            *tag = id;
            *visited = 0;
        }
        if *visited == u64::MAX {
            return 0;
        }
        if g.suppressed.is_some_and(|s| s.contains(&p)) {
            return 0;
        }
        let m = &g.models[id];
        let mut mask = (u64::MAX >> (64 - m.faces.len())) & !*visited;
        let mut missing = 0;
        for (j, f) in m.faces.iter().enumerate() {
            if mask & (1 << j) != 0 && g.culled(p, id, f) {
                missing |= 1 << j;
            }
        }
        *visited = !missing;
        mask &= !missing;
        mask
    }
}

impl Packet {
    // Group opaque coverage probes by column within a slab. All other
    // surfaces retain slice order, including the certification frontier.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn slab<'a>(
        &mut self,
        g: &Grid<'a>,
        cols: &Columns,
        xs: std::ops::RangeInclusive<i64>,
        ys: std::ops::RangeInclusive<i64>,
        z: i64,
        step: i64,
        nearest: f64,
        s: &mut Stats,
        surfaces: &mut surfaces::Cache<'a>,
    ) -> i64 {
        let a = g.axis;
        let b = 2 - a;
        let n = if step > 0 {
            self.span[1] - z
        } else {
            z - self.span[0] + 1
        };
        let len = n.min(32);
        let mut jump = n;
        let rows = ys.clone().count();
        let mut p = [0; 3];
        for (i, x) in xs.enumerate() {
            p[b] = x;
            let cuts = cols.cuts.get(&x).map_or(&[][..], Vec::as_slice);
            for (j, y) in ys.clone().enumerate() {
                p[1] = y;
                let col = i * rows + j;
                let mut k = self.coverage.columns[col].next;
                while k < len {
                    p[a] = z + k * step;
                    let c = &mut self.coverage.columns[col];
                    let mut advance = c.advance(p[a], step);
                    let cursor = &mut c.cursor;
                    while let Some(&(stop, coord)) = cuts.get(*cursor) {
                        let d = (stop - p[a]) * step;
                        if d > 0 {
                            advance = advance.min(d);
                            break;
                        }
                        for &(id, mask) in &cols.owners[coord] {
                            self.coverage.entries[col * 64 + id % 64].1 &= !mask;
                        }
                        *cursor += 1;
                    }
                    s.cells += 1;
                    if let Some(id) = g.lookup(p) {
                        let m = &g.models[id];
                        if m.repeatable {
                            let mask = self.coverage.mask(g, p, id, col);
                            if mask != 0 {
                                self.cell::<false>(g, p, id, mask, s, surfaces);
                            }
                        } else if !m.local && (m.dynamic || !m.faces.is_empty()) {
                            self.coverage.pending[k as usize].push((p, id));
                            advance = 1;
                        }
                    }
                    k += advance;
                }
                self.coverage.columns[col].next = k;
                jump = jump.min(k);
            }
        }
        for c in &mut self.coverage.columns {
            c.next -= jump;
        }
        for k in 0..len as usize {
            if self.coverage.pending[k].is_empty() {
                continue;
            }
            let depth = nearest + k as f64;
            if self.remaining < self.hits.len() {
                self.retire(depth);
            }
            for j in 0..self.coverage.pending[k].len() {
                let (p, id) = self.coverage.pending[k][j];
                self.cell::<false>(g, p, id, u64::MAX, s, surfaces);
            }
            self.coverage.pending[k].clear();
            if self.next == 0 {
                self.certify(g, depth, s);
            }
        }
        jump.max(len)
    }
}
