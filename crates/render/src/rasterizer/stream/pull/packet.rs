use super::*;
mod beam;
pub(super) mod columns;
#[path = "entities.rs"]
pub(super) mod entities;
mod reverse;
mod walk;
mod water;
const PREFIX: usize = 64;

#[derive(Clone, Copy)]
struct Hit {
    additive: bool,
    depth: f64,
    color: Color,
    p: Pos,
    face: usize,
}
#[derive(Clone, Copy)]
struct Layer {
    additive: bool,
    depth: f64,
    color: Color,
    owner: usize,
    key: f64,
    large: bool,
}
pub(super) struct Packet {
    lanes: Vec<beam::Lane>,
    pub(super) occupied: u32,
    pub(super) shape: u16,
    pub(super) sky: u8,
    pub(super) radius: Point,
    pub(super) span: [i64; 2],
    sample: usize,
    coverage: columns::Coverage,
    active: [u32; 32],
    scratch: entities::Scratch,
    origin: [f64; 2],
    w: usize,
    h: usize,
    remaining: usize,
    limit: f64,
    hits: Vec<Hit>,
    glass: Vec<Vec<Layer>>,
    owners: Vec<(Pos, usize)>,
    front: Vec<Color>,
    upper: f64,
    next: usize,
    overflow: Vec<usize>,
    first_missing: i64,
    prefix_limit: f64,
    replay_cache: Vec<reverse::Projection>,
    reverse: bool,
    projected: Vec<reverse::Projection>,
    sheets: Vec<reverse::Sheet>,
    share_planes: bool,
    tail: Vec<reverse::Tail>,
}
impl Packet {
    pub(super) fn new(side: usize) -> Self {
        Self {
            lanes: Vec::new(),
            occupied: 0,
            shape: 0,
            sky: 0,
            span: [0; 2],
            radius: [0.; 3],
            sample: 0,
            coverage: Default::default(),
            active: [u32::MAX; 32],
            scratch: Default::default(),
            origin: [0.; 2],
            w: 0,
            h: 0,
            remaining: 0,
            limit: 0.,
            hits: Vec::with_capacity(side * side),
            glass: vec![vec![]; side * side],
            owners: vec![],
            front: vec![],
            upper: f64::INFINITY,
            next: 24,
            overflow: vec![],
            first_missing: i64::MAX,
            prefix_limit: f64::NEG_INFINITY,
            replay_cache: vec![],
            reverse: false,
            projected: vec![],
            sheets: vec![],
            share_planes: false,
            tail: (0..side * side).map(|_| reverse::Tail::default()).collect(),
        }
    }
    pub(super) fn trace<'a>(
        &mut self,
        g: &Grid<'a>,
        xy: [f64; 2],
        w: usize,
        h: usize,
        s: &mut Stats,
        surfaces: &mut surfaces::Cache<'a>,
    ) {
        self.origin = xy;
        self.w = w;
        self.h = h;
        self.remaining = w * h;
        self.limit = f64::NEG_INFINITY;
        if let Some(index) = &g.entities {
            index.candidates(g, self);
        }
        let solid = !self.scratch.ids.is_empty();

        // Decals test equality against the previously submitted body. Ordinary
        // placements can establish the opaque ray limit before stepping cells.
        let deferred = solid
            && g.textures
                .is_some_and(TextureSet::has_entity_texture_passes);
        self.owners.clear();
        self.overflow.clear();
        self.first_missing = i64::MAX;
        // Fractional area left after fitting the packet inside a projected
        // unit face. Distribute cache admission just like packet grouping.
        let phase = (xy[0] * 0.754877666 + xy[1] * 0.569840296).fract();
        let spare = |n| (g.camera.scale() / n as f64 - 1.).max(0.);
        self.share_planes = g.single_fraction == 0. && phase < spare(w) * spare(h);
        for cache in &mut self.projected {
            cache.valid = false;
        }
        self.hits.clear();
        self.hits.resize(
            w * h,
            Hit {
                additive: false,
                depth: f64::INFINITY,
                color: g.background,
                p: [0; 3],
                face: 0,
            },
        );
        for tail in &mut self.tail[..w * h] {
            tail.large = f64::INFINITY;
        }
        if solid && !deferred {
            g.entities.as_ref().unwrap().opaque(g, self, s);
            {
                for h in &mut self.hits {
                    if h.depth != f64::INFINITY {
                        h.p = [i64::MAX; 3];
                        self.remaining -= 1;
                        self.limit = self.limit.max(h.depth);
                    }
                }
            }
        }
        self.extras(g, s, surfaces);
        if self.span[0] < self.span[1] {
            // Only a complete foreground can certify the remaining suffix.
            self.next = if deferred
                || g.options.texture_filter != blockscope_material::TextureFilter::Nearest
            {
                usize::MAX
            } else if self.glass[..w * h].iter().any(|l| l.len() >= 24) {
                0
            } else {
                24
            };
            // A shallow beam is wider than it is long. Keep adjacent rays
            // together across that footprint, including at subpixel scales.
            let length = (self.span[1] - self.span[0]) as f64 * g.camera.scale();
            let aspect = length / w.max(h) as f64;
            // Below one projected sample, neighboring rays may be entire
            // columns apart. Do not expand the intervening empty rectangle.
            let separated = (1. / g.camera.scale() - 1.).min(1.);
            if phase < (g.single_fraction * (aspect * aspect).min(1.)).max(separated) {
                let next = self.next;
                self.w = 1;
                self.h = 1;
                for k in 0..w * h {
                    self.sample = k;
                    self.origin = [xy[0] + (k % w) as f64, xy[1] + (k / w) as f64];
                    self.remaining = usize::from(self.hits[k].depth == f64::INFINITY);
                    self.limit = if self.remaining == 1 {
                        f64::NEG_INFINITY
                    } else {
                        self.hits[k].depth
                    };
                    self.next = next;
                    self.blocks(g, s, surfaces);
                }
                self.sample = 0;
                self.origin = xy;
                self.w = w;
                self.h = h;
            } else {
                self.blocks(g, s, surfaces);
            }
        }
        for (list, hit) in self.glass.iter_mut().zip(&self.hits) {
            if hit.depth != f64::INFINITY {
                list.retain(|l| l.depth < hit.depth);
            }
        }
        if deferred {
            g.entities.as_ref().unwrap().opaque(g, self, s);
        }
        if !self.sheets.is_empty()
            && (!self.scratch.pending.is_empty()
                || !self.scratch.roots.is_empty()
                || self.tail[..w * h].iter().any(|t| t.large.is_finite()))
        {
            self.expand_sheets(g);
        }
        if !self.scratch.pending.is_empty() || !self.scratch.roots.is_empty() {
            g.entities.as_ref().unwrap().glass(g, self, s);
        }
        if !self.overflow.is_empty() {
            self.reverse = true;
            self.prepare_replay(g);
            std::mem::swap(&mut self.projected, &mut self.replay_cache);
            for cache in &mut self.projected {
                cache.valid = false;
            }
            self.upper = f64::INFINITY;
            self.next = usize::MAX;
            self.extras(g, s, surfaces);
            if self.span[0] < self.span[1] {
                #[cfg(test)]
                let before = s.cells;
                self.blocks(g, s, surfaces);
                #[cfg(test)]
                {
                    s.reverse_cells += s.cells - before;
                    s.cells = before;
                }
            }
            self.flush(g, f64::NEG_INFINITY);
            std::mem::swap(&mut self.projected, &mut self.replay_cache);
            self.reverse = false;
        }
        if !self.sheets.is_empty() {
            self.blend_sheets(g);
        }
        for &k in &self.overflow {
            self.tail[k].active = false;
        }
        for (list, hit) in self.glass.iter_mut().zip(&mut self.hits) {
            if list.is_empty() {
                continue;
            }
            Self::sort(g, list, &self.owners, false);
            for l in list.drain(..).rev() {
                composite(&mut hit.color, l.color, l.additive);
            }
        }
    }
    fn extras<'a>(&mut self, g: &Grid<'a>, s: &mut Stats, surfaces: &mut surfaces::Cache<'a>) {
        if self.shape != 0 && g.footprints[self.shape as usize - 1].key.waterlogged {
            self.water(g, s, surfaces);
        }
        if let Some(extra) = &g.overhangs {
            self.active.fill(u32::MAX);
            for (p, id) in extra.at(self.origin, self.w, self.h) {
                s.cells += 1;
                self.cell::<false>(g, p, id, u64::MAX, s, surfaces);
            }
        }
    }
    fn retire(&mut self, nearest: f64) {
        let samples = &self.hits[self.sample..self.sample + self.w * self.h];
        for (mask, row) in self.active.iter_mut().zip(samples.chunks_exact(self.w)) {
            *mask = row.iter().enumerate().fold(0, |bits, (i, hit)| {
                bits | (u32::from(hit.depth + 0.00001 >= nearest) << i)
            });
        }
    }
    #[inline]
    fn cell<'a, const SINGLE: bool>(
        &mut self,
        g: &Grid<'a>,
        p: Pos,
        id: usize,
        mask: u64,
        s: &mut Stats,
        surfaces: &mut surfaces::Cache<'a>,
    ) {
        if !SINGLE && self.reverse {
            self.raster::<false, true>(g, p, id, mask, s, surfaces);
        } else {
            self.raster::<SINGLE, false>(g, p, id, mask, s, surfaces);
        }
    }
    fn raster<'a, const SINGLE: bool, const REVERSE: bool>(
        &mut self,
        g: &Grid<'a>,
        p: Pos,
        id: usize,
        mut mask: u64,
        s: &mut Stats,
        surfaces: &mut surfaces::Cache<'a>,
    ) {
        let m = &g.models[id];
        if m.dynamic {
            if !self.covered(g, p, m) {
                // Individual rays repeatedly sample the same owner. The
                // position cache avoids decoding its neighbors each time.
                let key = if m.waterlogged && !SINGLE {
                    surfaces::Cache::water_key(g, p)
                } else {
                    None
                };
                let (faces, rejected) = surfaces.faces(g, p, key);
                self.draw_faces::<SINGLE, REVERSE>(g, p, id, u64::MAX, s, faces, rejected, true);
            }
            if !m.waterlogged {
                return;
            }
            if m.faces.len() <= 63 {
                mask &= !(1 << 63);
            }
            if mask == 0 {
                return;
            }
        }
        if g.suppressed.is_some_and(|set| set.contains(&p)) {
            return;
        }
        self.draw_faces::<SINGLE, REVERSE>(g, p, id, mask, s, &m.faces, [0; 3], false);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_faces<const SINGLE: bool, const REVERSE: bool>(
        &mut self,
        g: &Grid,
        p: Pos,
        id: usize,
        mut mask: u64,
        s: &mut Stats,
        faces: &[Face],
        rejected: [u64; 3],
        dynamic: bool,
    ) {
        let m = &g.models[id];
        let center = g.camera.project(p.map(|v| v as f64));
        let pad = g.camera.scale() * g.margin + 0.00001;
        let x0 = self.origin[0] - center[0] - pad;
        let y0 = self.origin[1] - center[1] - pad;
        let x1 = x0 + self.w as f64 - 1. + 2. * pad;
        let y1 = y0 + self.h as f64 - 1. + 2. * pad;
        let mut i = 0;
        let prior = s.hits;
        while mask != 0 {
            if i < 63 {
                i = mask.trailing_zeros() as usize;
                if i < 63 {
                    mask &= mask - 1;
                }
            }
            let Some(f) = faces.get(i) else { break };
            let face = i + if m.waterlogged && !dynamic { 6 } else { 0 };
            if i >= 63 {
                i += 1;
            }
            if REVERSE && !f.glass {
                continue;
            }
            if f.bounds[0] > x1 || f.bounds[1] > y1 || f.bounds[2] < x0 || f.bounds[3] < y0 {
                continue;
            }
            if g.culled(p, id, f) {
                continue;
            }
            s.faces += 1;
            let vertices = f.vertices.map(|corner| {
                std::array::from_fn(|j| {
                    (p[j] & !15) as f64 + f64::from((p[j] & 15) as f32 + corner[j])
                })
            });
            let projected = vertices.map(|v| g.camera.project(v));
            // Match compact triangle replay. A single non-reversible vertex
            // rounds both triangles, but the sort key always uses full depth.
            let points = if g.options.precision != crate::RenderPrecision::Exact
                || (f.glass
                    && crate::rasterizer::project::lossless_points(vertices, &g.camera).is_none())
            {
                projected.map(|p| p.map(|v| f64::from(v as f32)))
            } else {
                projected
            };
            let quad_plane = crate::depth::Plane::through(&vertices, &g.camera);
            let flat = !dynamic && (!f.ao || f.cull.is_none());
            let mut colors = if flat {
                Some([f.colors[3]; 4])
            } else {
                dynamic.then_some(f.colors)
            };
            for (tri, ix) in [[0, 1, 2], [0, 2, 3]].into_iter().enumerate() {
                let [a, b, c] = ix.map(|j| points[j]);
                let area = edge(a, b, c);
                if area.abs() < 1e-12 {
                    continue;
                }
                let range = |j: usize, n: usize| {
                    let lo = a[j].min(b[j]).min(c[j]) - self.origin[j];
                    let hi = a[j].max(b[j]).max(c[j]) - self.origin[j];
                    (lo.ceil() as usize)..((hi.floor() + 1.) as usize).min(n)
                };
                let xs = if SINGLE { 0..1 } else { range(0, self.w) };
                let ys = if SINGLE { 0..1 } else { range(1, self.h) };
                if SINGLE
                    && (0..2).any(|j| {
                        self.origin[j] < a[j].min(b[j]).min(c[j])
                            || self.origin[j] > a[j].max(b[j]).max(c[j])
                    })
                {
                    continue;
                }
                if xs.is_empty() || ys.is_empty() {
                    continue;
                }
                let inv = 1. / area;
                let uv = ix.map(|i| f.uv[i].map(f64::from));
                let positive = area > 0.;
                let open = open_edges([a, b, c], positive);
                let plane = quad_plane.or_else(|| {
                    if f.glass {
                        crate::depth::Plane::through(&ix.map(|j| vertices[j]), &g.camera)
                    } else {
                        None
                    }
                });
                let [da, db, dc] = ix.map(|j| projected[j][2]);
                let key = (da + db + dc) / 3.;
                let owner = self.owners.len();
                let large = f.glass && spans_blocks(&vertices);
                // An axial plane has one depth for the packet. Reuse its
                // exact projected edges, UV samples and AO only when all
                // inputs except depth and submission order still match.
                let cached = if (REVERSE || (f.glass && !large && !SINGLE && self.share_planes))
                    && !m.dynamic
                    && f.portal.is_none()
                    && g.camera.right()[g.axis] == 0.
                    && g.camera.up()[g.axis] == 0.
                    && let Some(plane) = plane
                    && plane.axis() == g.axis
                {
                    let tint = *colors.get_or_insert_with(|| g.colors(f, p));
                    let xy = [a, b, c].map(|v| [v[0], v[1]]);
                    let tag = (id, face * 2 + tri);
                    self.projected.resize_with(8, Default::default);
                    let slot = (id * 2 + tri) % 8;
                    let cache = &self.projected[slot];
                    let depth = plane.depth(&g.camera, self.origin);
                    let same =
                        cache.valid && cache.tag == tag && cache.xy == xy && cache.tint == tint;
                    if !REVERSE && same && self.sheets.len() == PREFIX * 8 {
                        self.first_missing = self.first_missing.min(g.slice(p));
                        for &(k, _) in &cache.samples {
                            self.tail[k].enqueue(&mut self.overflow, k);
                        }
                        continue;
                    }
                    let store =
                        REVERSE || ((!cache.valid || same) && self.sheets.len() < PREFIX * 8);
                    if !REVERSE && store {
                        self.sheets.push(reverse::Sheet {
                            slot,
                            depth,
                            key,
                            p,
                            face: tag.1,
                        });
                        if same {
                            s.hits += cache.samples.len() as u64;
                            s.tests += cache.samples.len() as u64;
                            continue;
                        }
                    }
                    let cache = &mut self.projected[slot];
                    if REVERSE && same {
                        for &(k, color) in &cache.samples {
                            let opaque = self.hits[k].depth;
                            if depth < opaque {
                                s.hits += 1;
                                self.tail[k].push(
                                    Hit {
                                        p,
                                        face: tag.1,
                                        depth,
                                        color,
                                        additive: false,
                                    },
                                    key,
                                    opaque,
                                );
                            }
                        }
                        s.tests += cache.samples.len() as u64;
                        continue;
                    }
                    if !store {
                        None
                    } else {
                        cache.valid = true;
                        cache.tag = tag;
                        cache.xy = xy;
                        cache.tint = tint;
                        cache.samples.clear();
                        Some(cache)
                    }
                } else {
                    None
                };
                let mut cached = cached;
                for y in ys {
                    let py = self.origin[1] + y as f64;
                    let range = if SINGLE {
                        0..1
                    } else {
                        let active = if cached.is_some() {
                            u32::MAX
                        } else {
                            self.active[y]
                        };
                        xs.start.max(active.trailing_zeros() as usize)
                            ..xs.end.min((32 - active.leading_zeros()) as usize)
                    };
                    for x in range {
                        let px = self.origin[0] + x as f64;
                        let pt = [px, py, 0.];
                        let e = [edge(b, c, pt), edge(c, a, pt), edge(a, b, pt)];
                        if if positive {
                            e[0] < 0. || e[1] < 0. || e[2] < 0.
                        } else {
                            e[0] > 0. || e[1] > 0. || e[2] > 0.
                        } {
                            continue;
                        }
                        if f.glass && on_open_edge(e, open) {
                            continue;
                        }
                        let k = self.sample + y * self.w + x;
                        if f.glass && !REVERSE && !large && cached.is_none() && self.tail[k].active
                        {
                            continue;
                        }
                        let best = &mut self.hits[k];
                        s.tests += 1;
                        let [l, t, r] = e.map(|v| v * inv);
                        let depth = plane.map_or_else(
                            || l * a[2] + t * b[2] + r * c[2],
                            |plane| plane.depth(&g.camera, [px, py]),
                        );
                        let seq = face * 2 + tri;
                        if cached.is_none()
                            && (depth > best.depth
                                || depth == best.depth
                                    && (f.glass || g.order(p, seq) >= g.order(best.p, best.face)))
                        {
                            continue;
                        }
                        let interp = |[a, b, c]: [f32; 3]| {
                            (l * f64::from(a) + t * f64::from(b) + r * f64::from(c)) as f32
                        };
                        let texel = if let Some(tex) = f.texture {
                            tex.sample(std::array::from_fn(|j| {
                                (l * uv[0][j] + t * uv[1][j] + r * uv[2][j]) as f32
                            }))
                            .unwrap_or([1.; 4])
                        } else {
                            [1.; 4]
                        };
                        // A transparent cutout cannot need AO or tint. Portal
                        // effects replace the sampled alpha as well as RGB.
                        if f.cutout && texel[3] == 0. && f.portal.is_none() {
                            continue;
                        }
                        let col = colors.get_or_insert_with(|| g.colors(f, p));
                        let color = if let Some(effect) = f.portal {
                            g.camera
                                .sample_portal(effect, [px, py], g.options.texture_filter)
                        } else if !SINGLE
                            && flat
                            && (l + t + r - 1.).abs() < f64::from(f32::EPSILON) / 8.
                        {
                            // With nonnegative weights this close to unity,
                            // a constant f32 tint rounds back to itself.
                            std::array::from_fn(|j| col[0][j] * texel[j])
                        } else {
                            std::array::from_fn(|j| interp(ix.map(|i| col[i][j])) * texel[j])
                        };
                        if f.cutout && color[3] < 0.5 {
                            continue;
                        }
                        s.hits += 1;
                        let hit = Hit {
                            additive: false,
                            p,
                            face: seq,
                            depth,
                            color,
                        };
                        if f.glass {
                            if crate::rasterizer::tile::contributes(color[3], false) {
                                let tail = &mut self.tail[k];
                                if !REVERSE && let Some(cache) = &mut cached {
                                    cache.samples.push((k, color));
                                    continue;
                                }
                                if REVERSE {
                                    if let Some(cache) = &mut cached {
                                        cache.samples.push((k, color));
                                        if depth >= best.depth {
                                            continue;
                                        }
                                    }
                                    tail.push(hit, key, best.depth);
                                    continue;
                                }
                                if large {
                                    tail.large = tail.large.min(depth);
                                }
                                let stack = &mut self.glass[k];
                                if stack.len() == PREFIX {
                                    self.first_missing = self.first_missing.min(g.slice(p));
                                    tail.enqueue(&mut self.overflow, k);
                                    continue;
                                }
                                if self.owners.len() == owner {
                                    self.owners.push((p, seq));
                                }
                                stack.push(Layer {
                                    additive: false,
                                    depth,
                                    color,
                                    owner,
                                    key,
                                    large,
                                });
                                if stack.len() == self.next {
                                    self.next = 0;
                                }
                            }
                        } else {
                            if best.depth == f64::INFINITY {
                                self.remaining -= 1;
                                if self.remaining == 0
                                    && g.entities.is_some()
                                    && self.w * self.h > 1
                                {
                                    // Closer terrain can replace a distant placement.
                                    *best = hit;
                                    self.limit = self
                                        .hits
                                        .iter()
                                        .map(|h| h.depth)
                                        .fold(f64::NEG_INFINITY, f64::max);
                                    continue;
                                }
                                self.limit = self.limit.max(depth);
                            }
                            *best = hit;
                        }
                    }
                }
            }
        }
        if s.hits != prior && !REVERSE {
            g.count(p, id, faces, rejected, s);
        }
    }
    fn sort(g: &Grid, list: &mut [Layer], owners: &[(Pos, usize)], force_depth: bool) {
        let large = force_depth || list.iter().any(|l| l.large);
        let key = |l: &Layer| if large { l.depth } else { l.key };
        let order = |i: usize| {
            let (p, f) = owners[i];
            g.order(p, f)
        };
        let compare = |a: &Layer, b: &Layer| {
            key(a)
                .total_cmp(&key(b))
                .then_with(|| order(b.owner).cmp(&order(a.owner)))
        };
        // Slice order is usually only a few adjacent inversions away
        // from blend order. Bound the repair work for unordered entities.
        let mut budget = list.len();
        for i in 1..list.len() {
            let mut j = i;
            while j > 0 && compare(&list[j], &list[j - 1]).is_lt() {
                list.swap(j, j - 1);
                j -= 1;
                budget -= 1;
                if budget == 0 {
                    list.sort_unstable_by(compare);
                    return;
                }
            }
        }
    }
    fn certify(&mut self, g: &Grid, near: f64, s: &mut Stats) {
        if !self.sheets.is_empty() {
            self.expand_sheets(g);
        }
        let mut bound = near - 3.;
        for &(z, _, _) in &self.scratch.pending {
            bound = bound.min(z);
        }
        if !self.scratch.roots.is_empty() {
            let min = self.origin.map(|v| v as i32);
            let max = [min[0] + self.w as i32 - 1, min[1] + self.h as i32 - 1];
            bound = bound.min(g.entities.as_ref().unwrap().planes.nearest(
                &self.scratch.roots,
                &g.camera,
                min,
                max,
            ));
        }
        self.prove(g, bound, usize::MAX, s, false);
    }
    fn prove(&mut self, g: &Grid, near: f64, seq: usize, s: &mut Stats, entities: bool) {
        self.next = 0;
        let range = self.sample..self.sample + self.w * self.h;
        for ((list, hit), tail) in self.glass[range.clone()]
            .iter_mut()
            .zip(&mut self.hits[range.clone()])
            .zip(&self.tail[range])
        {
            self.next = self.next.max(list.len());
            if list.len() < 20 || tail.active || (!entities && hit.depth != f64::INFINITY) {
                continue;
            }
            let mut proof = |list: &mut [Layer], depth: bool| {
                Self::sort(g, list, &self.owners, depth);
                let ray = depth || list.iter().any(|q| q.large);
                self.front.clear();
                for l in list.iter() {
                    // Nearest sampling multiplies two normalized bytes.
                    // Even the smallest nonzero alpha (1/255²) pushes the
                    // exact RGB upper bound below 2 by >= 0.99/255², more
                    // than the f32 blend error. Alpha one resets both bounds.
                    let key = if ray { l.depth } else { l.key };
                    let owner = self.owners[l.owner];
                    if key > near
                        || (key == near && (owner.0[0] != i64::MAX || owner.1 <= seq))
                        || l.additive
                        || !(0.000015..=1.).contains(&l.color[3])
                        || l.color.iter().any(|&c| !(0.0..=1.01).contains(&c))
                    {
                        break;
                    }
                    self.front.push(l.color);
                    if l.color[3] == 1. {
                        break;
                    }
                }
                deep::certified(&self.front)
            };
            // A later oversized face can change the sort rule. Prove the
            // same bytes in both orders before discarding that suffix.
            if let Some(color) = proof(list, false)
                && ((!g.large_glass
                    && !entities
                    && self.scratch.pending.is_empty()
                    && self.scratch.roots.is_empty())
                    || proof(list, true).map(|c| c.map(to_u8)) == Some(color.map(to_u8)))
            {
                hit.color = color;
                hit.depth = f64::NEG_INFINITY;
                if !entities {
                    self.remaining -= 1;
                }
                s.cert += 1;
                list.clear();
            }
        }
        self.next += 12;
    }
    pub(super) fn write(&mut self, out: &mut [u8]) {
        for (dst, hit) in out.as_chunks_mut::<4>().0.iter_mut().zip(&self.hits) {
            let c = hit.color.map(to_u8);
            dst.copy_from_slice(if c[3] == 0 { &[0; 4] } else { &c });
        }
    }
}

fn composite(dst: &mut Color, src: Color, additive: bool) {
    if additive {
        crate::rasterizer::tile::blend_additive(dst, src)
    } else {
        blend(dst, src)
    }
}
