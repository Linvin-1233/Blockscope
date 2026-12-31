use super::*;

// Along a horizontal axis, screen Y is constant. Even for nominally
// perpendicular views cos(yaw) may be nonzero. Partition each column
// where a vertex's projected X can round differently.
pub(in crate::rasterizer::stream::pull) struct Columns {
    cuts: HashMap<i64, Vec<(i64, usize)>>,
    owners: Vec<Vec<(usize, u64)>>,
    changes: Vec<Option<(Pos, Pos)>>,
}

// A packed run of the same slot needs no probes between its caps. Bound
// exceptions in all three coordinates, including slots split across words.
fn changes(r: &blockscope_scene::Region) -> Option<(Pos, Pos)> {
    if r.used_palette().len() == 1 {
        return None;
    }
    let (words, repeats) = r.states.word_pattern();
    if repeats != 1 {
        return Some((r.origin, r.max_exclusive().unwrap()));
    }
    let n = r.volume();
    let first = r.states.get(0);
    let mid = r.states.get(n / 2);
    let slot = if first == mid || first == r.states.get(n - 1) {
        first
    } else {
        mid
    };
    let bits = u64::from(r.states.bits());
    let mut pattern = u128::from(slot);
    let mut len = bits;
    while len < 64 + bits {
        pattern |= pattern << len;
        len *= 2;
    }
    // The first and last differing bits delimit a contiguous interval
    // in XZY storage. No interior slot can extend its bounding box.
    let difference = |(j, &word): (usize, &i64)| {
        let start = j as u64 * 64;
        let valid = (n * bits - start).min(64);
        let diff = (word as u64 ^ (pattern >> (start % bits)) as u64) & (u64::MAX >> (64 - valid));
        (diff != 0).then_some((start, diff))
    };
    let words = words.iter().enumerate();
    let (start, a) = words.clone().find_map(difference)?;
    let (end, b) = words.rev().find_map(difference)?;
    let first = (start + u64::from(a.trailing_zeros())) / bits;
    let last = (end + 63 - u64::from(b.leading_zeros())) / bits;
    let [w, _, d] = r.size.map(u64::from);
    let mut lo = r.origin;
    let mut hi = r.max_exclusive().unwrap();
    for (j, stride) in [(1, w * d), (2, w), (0, 1)] {
        let size = u64::from(r.size[j]);
        lo[j] += (first / stride % size) as i64;
        hi[j] = r.origin[j] + (last / stride % size) as i64 + 1;
        if first / stride != last / stride {
            break;
        }
    }
    Some((lo, hi))
}

impl Columns {
    pub(in crate::rasterizer::stream::pull) fn new(g: &Grid) -> Self {
        let a = g.axis;
        let b = 2 - a;
        let lo = g.scene.bounds.min;
        let hi = g.scene.bounds.max_exclusive;
        let mut changes: Vec<_> = g.scene.regions.iter().map(changes).collect();
        for &p in g.suppressed.into_iter().flatten() {
            if let Some((i, _)) = g.index.cell(p) {
                let (min, end) = changes[i].get_or_insert((p, p));
                for j in 0..3 {
                    min[j] = min[j].min(p[j]);
                    end[j] = end[j].max(p[j] + 1);
                }
            }
        }
        if g.camera.right()[a] == 0. {
            return Self {
                cuts: HashMap::new(),
                owners: vec![],
                changes,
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
        if self.varying.iter().any(|&(l, h)| l <= z && z < h) {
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
                if let Some((min, end)) = g.columns.as_ref().unwrap().changes[i]
                    && [b, 1].into_iter().all(|j| min[j] < hi[j] && end[j] > lo[j])
                {
                    col.varying.push((min[a], end[a]));
                    col.edges.extend([min[a], end[a]]);
                }
                col.edges.extend([l, h]);
            });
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
