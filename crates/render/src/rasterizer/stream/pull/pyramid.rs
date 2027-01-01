use super::*;

// Each reference belongs to one level. The smallest cell covers a whole
// raster tile, so a tile only has to read one bin at each level.
pub(super) struct Pyramid {
    levels: [(BinSet, usize, usize); 4],
}

fn level(b: [f64; 4], sizes: [usize; 4]) -> usize {
    sizes
        .into_iter()
        .position(|n| (0..2).all(|j| (b[j + 2] as usize / n) <= b[j] as usize / n + 1))
        .unwrap_or(3)
}

pub(super) type Rect = (usize, [u32; 4]);

impl Pyramid {
    fn sizes(w: u32, h: u32, side: usize) -> [usize; 4] {
        let root = (w.max(h) as usize).div_ceil(2 * side).max(16);
        [1, 2, 16, root].map(|n| n * side)
    }
    pub(super) fn new(g: &Grid, side: usize) -> Self {
        let w = g.options.internal_width();
        let h = g.options.internal_height();
        Self {
            levels: std::array::from_fn(|i| {
                // A projected cube can straddle three adjacent tile columns.
                // Keep its parent close; otherwise most parent-bin candidates
                // are rejected by every tile except the two at either edge.
                let n = Self::sizes(w, h, side)[i];
                (BinSet::new(w, h, n as u32), n, (w as usize).div_ceil(n))
            }),
        }
    }
    pub(super) fn push(&mut self, b: [f64; 4], id: u32) -> bool {
        let i = level(b, self.levels.each_ref().map(|v| v.1));
        self.levels[i].0.push_bounds(b, id) > 0
    }
    pub(super) fn rect(g: &Grid, side: usize, b: [f64; 4]) -> Option<Rect> {
        let (w, h) = (g.options.internal_width(), g.options.internal_height());
        let sizes = Self::sizes(w, h, side);
        let i = level(b, sizes);
        BinSet::tile_rect(b, f64::from(w), f64::from(h), sizes[i] as u32).map(|r| (i, r))
    }
    pub(super) fn push_rect(&mut self, (i, r): Rect, id: u32) {
        self.levels[i].0.push_rect(r, id);
    }
    pub(super) fn at(&self, xy: [f64; 2]) -> impl Iterator<Item = u32> + '_ {
        self.levels.iter().flat_map(move |(bins, n, w)| {
            bins.get(xy[0] as usize / n + xy[1] as usize / n * w)
                .iter()
                .copied()
        })
    }
}

pub(super) struct Overhangs {
    bins: Pyramid,
    cells: Vec<(Pos, usize, [f64; 4])>,
}
impl Overhangs {
    pub(super) fn new(g: &Grid, side: usize) -> Option<Self> {
        let mut index = None;
        for (region, r) in g.scene.regions.iter().enumerate() {
            if !r.used_palette().any(|(slot, s)| {
                g.models[g.palette.get(slot).copied().unwrap_or_else(|| g.ids[s])].local
            }) {
                continue;
            }
            let pal: Vec<_> = r
                .palette
                .iter()
                .map(|s| g.ids.get(s).copied().filter(|&id| g.models[id].local))
                .collect();
            let [w, _, d] = r.size.map(usize::try_from).map(Result::unwrap);
            let mut visit = |i: usize, id: usize| {
                let offset = [i % w, i / w / d, i / w % d];
                let p = std::array::from_fn(|j| r.origin[j] + offset[j] as i64);
                if g.index.cell(p).map(|(owner, _)| owner) != Some(region) {
                    return;
                }
                let [x, y, _] = g.camera.project(p.map(|v| v as f64));
                let mut rect = [
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ];
                for face in &g.models[id].faces {
                    for j in 0..2 {
                        rect[j] = rect[j].min(face.bounds[j]);
                        rect[j + 2] = rect[j + 2].max(face.bounds[j + 2]);
                    }
                }
                let pad = g.margin * g.camera.scale() + 0.00001;
                let b = [
                    x + rect[0] - pad,
                    y + rect[1] - pad,
                    x + rect[2] + pad,
                    y + rect[3] + pad,
                ];
                let table = index.get_or_insert_with(|| Self {
                    bins: Pyramid::new(g, side),
                    cells: vec![],
                });
                if table.bins.push(b, table.cells.len() as u32) {
                    table.cells.push((p, id, b));
                }
            };
            let bits = usize::from(r.states.bits());
            if 64usize.is_multiple_of(bits) || pal[0].is_none() {
                let mut next = 0;
                let (pattern, count) = r.states.word_pattern();
                // A word containing only ordinary cells stays irrelevant at
                // every aligned repetition. Straddling indices, by contrast,
                // depend on both words and must include the boundary cells.
                let mut empty = pal[0].is_none().then_some(0);
                for (j, &word) in pattern
                    .iter()
                    .cycle()
                    .take(pattern.len() * count)
                    .enumerate()
                {
                    if empty == Some(word) {
                        continue;
                    }
                    let start = next.max(j * 64 / bits);
                    next = ((j + 1) * 64).div_ceil(bits).min(r.volume() as usize);
                    let mut found = false;
                    for i in start..next {
                        let slot = r.states.get(i as u64);
                        if let Some(id) = pal[slot as usize] {
                            found = true;
                            visit(i, id);
                        }
                    }
                    if !found && 64usize.is_multiple_of(bits) {
                        empty = Some(word);
                    }
                }
            } else {
                for (i, slot) in r.states.iter().enumerate() {
                    if let Some(id) = pal[slot as usize] {
                        visit(i, id);
                    }
                }
            }
        }
        index
    }
    pub(super) fn at(
        &self,
        xy: [f64; 2],
        w: usize,
        h: usize,
    ) -> impl Iterator<Item = (Pos, usize)> + '_ {
        self.bins.at(xy).filter_map(move |i| {
            let (p, id, [x, y, u, v]) = self.cells[i as usize];
            (x < xy[0] + w as f64 && y < xy[1] + h as f64 && u >= xy[0] && v >= xy[1])
                .then_some((p, id))
        })
    }
}
