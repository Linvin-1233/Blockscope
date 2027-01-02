//! Resolve very deep stacks without copying a triangle into every tile.
//! Retain the nearest hits, then apply the original f32 operations far-to-near.
//! A prefix is enough only if it determines all four output bytes.
use super::{
    Camera, Mutex, RenderOptions, RenderPrecision, StreamTile, TextureSet, Triangle, Workers,
};
use crate::depth::Plane;
use crate::rasterizer::geometry::{bounds, edge, on_open_edge, open_edges, sample_rect, to_u8};
use crate::rasterizer::tile::blend;
use crate::rasterizer::tile::sampler::Sampler;
use blockscope_material::TextureFilter;
mod blocks;
mod rows;
pub(super) use rows::render_rows;

const LEAF: usize = 16;
const PREFIX: usize = 24;

pub(super) fn eligible(options: &RenderOptions, textures: Option<&TextureSet>) -> bool {
    !cfg!(target_arch = "wasm32")
        && options.precision == RenderPrecision::Exact
        && options.texture_filter == TextureFilter::Nearest
        && options.internal_width().max(options.internal_height()) <= 16384
        && textures.is_some_and(|set| !set.has_effects() && !set.has_entity_texture_passes())
}

pub(super) fn render_memory(
    tiles: &[Mutex<StreamTile>],
    triangles: &[Triangle],
    options: &RenderOptions,
    workers: &Workers,
    textures: Option<&TextureSet>,
    camera: &Camera,
    bins: Option<super::BinSet>,
) {
    if triangles.is_empty() {
        return;
    }
    if let Some(bins) = bins {
        let first = tiles[0].lock().unwrap().job.index;
        let touched: Vec<_> = (0..bins.len())
            .filter(|&i| !bins.is_empty(first + i))
            .collect();
        if blocks::draw_resident(
            tiles, triangles, workers, textures, camera, options, &bins, &touched,
        ) {
            return;
        }
        super::render_stream_translucent(
            tiles, triangles, &bins, &touched, options, workers, textures, camera,
        );
        return;
    }
    let tile_size = super::effective_tile_size(
        options.internal_width(),
        options.internal_height(),
        options.tile_size,
    );
    if eligible(options, textures)
        && resolve(
            tiles,
            triangles,
            workers,
            textures.unwrap(),
            camera,
            tile_size,
        )
    {
        return;
    }
    // Bound replication to one index list per worker for broad triangles
    // that require the general shader.
    let boxes: Vec<_> = triangles
        .iter()
        .map(|t| bounds(&t.cpu_geometry(camera).0))
        .collect();
    workers.for_each(tiles, |tile| {
        let mut tile = tile.lock().expect("stream tile mutex poisoned");
        let job = tile.job;
        let indices: Vec<_> = boxes
            .iter()
            .enumerate()
            .filter_map(|(i, &[x, y, u, v])| {
                (u >= f64::from(job.x0)
                    && v >= f64::from(job.y0)
                    && x < f64::from(job.x0 + job.width)
                    && y < f64::from(job.y0 + job.height))
                .then_some(i)
            })
            .collect();
        if !indices.is_empty() {
            super::render_translucent_tile(
                &mut tile,
                triangles,
                indices.into_iter(),
                options,
                textures,
                camera,
            );
        }
    });
}

mod planes;
pub(super) use planes::Planes;
pub(super) struct Face<'a> {
    source: usize,
    large: bool,
    open: [bool; 3],
    depth_key: f64,
    points: [[f64; 3]; 3],
    plane: Option<Plane>,
    rect: [i32; 4],
    inv: f64,
    colors: [[f32; 4]; 3],
    uvs: [[f32; 2]; 3],
    texture: Sampler<'a>,
}

impl Face<'_> {
    #[inline]
    pub(super) fn sample(
        &self,
        p: [f64; 3],
        camera: &Camera,
        opaque: f64,
    ) -> Option<(f64, [f32; 4])> {
        let [x, y, _] = p;
        if x < self.rect[0] as f64
            || x >= self.rect[2] as f64 + 1.
            || y < self.rect[1] as f64
            || y >= self.rect[3] as f64 + 1.
        {
            return None;
        }
        let [a, b, c] = self.points;
        let w = [edge(b, c, p), edge(c, a, p), edge(a, b, p)];
        if if self.inv > 0. {
            w.iter().any(|&v| v < 0.)
        } else {
            w.iter().any(|&v| v > 0.)
        } {
            return None;
        }
        let [b0, b1, b2] = w.map(|v| v * self.inv);
        let depth = match self.plane {
            Some(plane) => plane.depth(camera, [x, y]),
            None => b0 * a[2] + b1 * b[2] + b2 * c[2],
        };
        if depth >= opaque {
            return None;
        }
        if on_open_edge(w, self.open) {
            return None;
        }
        let interp = |a: f32, b: f32, c: f32| {
            (f64::from(a) * b0 + f64::from(b) * b1 + f64::from(c) * b2) as f32
        };
        let uv = std::array::from_fn(|i| interp(self.uvs[0][i], self.uvs[1][i], self.uvs[2][i]));
        let texel = self.texture.sample(uv)?;
        Some((
            depth,
            std::array::from_fn(|i| {
                interp(self.colors[0][i], self.colors[1][i], self.colors[2][i]) * texel[i]
            }),
        ))
    }
}

// Each accepted sample satisfies three signed affine half-planes. Take
// component-wise maxima: x and y are nonnegative, so this is an upper
// envelope even if successive triangles have unrelated shapes.
#[derive(Clone, Copy)]
struct Envelope {
    interpolated: bool,
    rect: [i32; 4],
    edges: [[f64; 3]; 3],
    nearest: [Option<Plane>; 3],
    strips: [[[f64; 2]; 3]; 3],
}

// Screen normals of the three projected block axes. Opposite triangles
// of a thin strip can have incompatible edge order but share these bounds.
fn projections([x, y, _]: [f64; 3], camera: &Camera) -> [f64; 3] {
    std::array::from_fn(|i| camera.up()[i] * x + camera.right()[i] * y)
}

impl Envelope {
    fn of(face: &Face<'_>, camera: &Camera) -> Self {
        let [a, b, c] = face.points;
        let s = face.inv.signum();
        let edges = [(b, c), (c, a), (a, b)].map(|(u, v)| {
            let dx = (v[0] - u[0]) * s;
            let dy = (v[1] - u[1]) * s;
            [-dy, dx, dy * u[0] - dx * u[1]]
        });
        let mut nearest = [None; 3];
        let mut strips = [[[f64::INFINITY, f64::NEG_INFINITY]; 3]; 3];
        let Some(plane) = face.plane else {
            // Sloping water still has screen edge bounds, but cannot use
            // the parallel-plane depth or projected strip tests.
            return Self {
                interpolated: true,
                rect: face.rect,
                edges,
                nearest,
                strips,
            };
        };
        nearest[plane.axis()] = Some(plane);
        let [x, y, u, v] = bounds(&face.points);
        let span = (u - x).max(v - y) + 2.;
        // The negative exact barycentric weights at a rounded-in point
        // sum in magnitude to <= 64 eps span² / area. A projected span
        // is at most 2 span. Also cover rounding of both projections.
        let pad = 128. * f64::EPSILON * span * span * span * face.inv.abs() + 1e-8;
        for point in face.points {
            for (range, d) in strips[plane.axis()]
                .iter_mut()
                .zip(projections(point, camera))
            {
                range[0] = range[0].min(d - pad);
                range[1] = range[1].max(d + pad);
            }
        }
        Self {
            interpolated: false,
            rect: face.rect,
            edges,
            nearest,
            strips,
        }
    }
    fn include(&mut self, other: Self, camera: &Camera) {
        self.interpolated |= other.interpolated;
        for j in 0..2 {
            self.rect[j] = self.rect[j].min(other.rect[j]);
            self.rect[j + 2] = self.rect[j + 2].max(other.rect[j + 2]);
        }
        for j in 0..3 {
            for k in 0..3 {
                self.edges[j][k] = self.edges[j][k].max(other.edges[j][k]);
            }
            if let Some(p) = other.nearest[j] {
                self.nearest[j] = Some(self.nearest[j].map_or(p, |q| p.nearer(q, camera)));
                for (range, [lo, hi]) in self.strips[j].iter_mut().zip(other.strips[j]) {
                    range[0] = range[0].min(lo);
                    range[1] = range[1].max(hi);
                }
            }
        }
    }
    #[inline]
    fn possible(
        &self,
        [x, y, _]: [f64; 3],
        distances: [f64; 3],
        camera: &Camera,
        opaque: f64,
    ) -> bool {
        if x < self.rect[0] as f64
            || x >= self.rect[2] as f64 + 1.
            || y < self.rect[1] as f64
            || y >= self.rect[3] as f64 + 1.
        {
            return false;
        }
        // Coordinates are bounded by 2^15. Even 128 eps * (2^16)^2
        // is below the margin for reassociation and endpoint rounding.
        for [u, v, c] in self.edges {
            if u * x + v * y + c < -0.001 {
                return false;
            }
        }
        self.interpolated
            || self.nearest.iter().flatten().any(|q| {
                self.strips[q.axis()]
                    .iter()
                    .zip(distances)
                    .all(|(&[lo, hi], d)| d >= lo && d <= hi)
                    && (opaque == f64::INFINITY || q.depth(camera, [x, y]) < opaque)
            })
    }
}

struct Node {
    envelope: Envelope,
    // Preorder: a hit advances to the next node, a miss skips its entire range.
    end: usize,
    range: std::ops::Range<usize>,
}

fn build(
    nodes: &mut Vec<Node>,
    faces: &[Face<'_>],
    ids: &[usize],
    start: usize,
    camera: &Camera,
) -> Envelope {
    let id = nodes.len();
    let mut envelope = Envelope::of(&faces[ids[0]], camera);
    nodes.push(Node {
        envelope,
        end: id + 1,
        range: 0..0,
    });
    if ids.len() <= LEAF {
        nodes[id].range = start..start + ids.len();
        for &i in &ids[1..] {
            envelope.include(Envelope::of(&faces[i], camera), camera);
        }
    } else {
        let mid = ids.len() / 2;
        envelope = build(nodes, faces, &ids[..mid], start, camera);
        envelope.include(
            build(nodes, faces, &ids[mid..], start + mid, camera),
            camera,
        );
    }
    nodes[id].envelope = envelope;
    nodes[id].end = nodes.len();
    envelope
}

// Before this prefix the destination alpha is in [0,1] and RGB in [0,2].
// For sources in [0,1.01] with alpha in [0.2,0.9], the exact normalized
// blend stays below 1.81 even from 2; f32 roundoff is < 1e-5. Alpha cannot
// exceed one: at destination alpha one, fl(a + fl(1-a)) is one.
// Positive floating operations are monotone. Use the opposite alpha bound
// in the reciprocal. No algebraic regrouping or transmittance approximation.
fn valid_destination(initial: [f32; 4]) -> bool {
    (0.0..=1.).contains(&initial[3]) && initial[..3].iter().all(|&v| (0.0..=2.).contains(&v))
}

pub(super) fn certified(front: &[[f32; 4]]) -> Option<[f32; 4]> {
    let mut lo = [0f32; 4];
    let mut hi = [2., 2., 2., 1.];
    for s in front.iter().rev() {
        let a = s[3];
        // The upper alpha starts at one and stays exactly one (above).
        let h = 1. - a;
        let l = lo[3] * h;
        lo[3] = a + l;
        let ih = 1. / lo[3];
        for j in 0..3 {
            lo[j] = s[j] * a + lo[j] * l;
            hi[j] = (s[j] * a + hi[j] * h) * ih;
        }
    }
    (lo.map(to_u8) == hi.map(to_u8)).then_some(lo)
}

pub(super) struct Stack<'a> {
    nodes: Vec<Node>,
    small_start: usize,
    wide: Vec<usize>,
    narrow: [std::collections::HashMap<i32, Vec<usize>>; 3],
    faces: Vec<Face<'a>>,
    camera: Camera,
}
fn bin(d: f64) -> i32 {
    (d * 64.).floor() as i32
}

impl Stack<'_> {
    fn resolve<const N: usize>(
        &self,
        p: [f64; 3],
        opaque: f64,
        initial: [f32; 4],
        local: &[usize],
        terrain: &[(f64, [f32; 4])],
    ) -> ([f32; 4], usize, bool) {
        let mut front = [[0.; 4]; N];
        let mut ranks = [(f64::INFINITY, 0usize); N];
        let mut len = 0;
        let mut node = 0;
        let distances = projections(p, &self.camera);
        let mut hits = Vec::new();
        let mut insert =
            |id: usize, exact: bool, len: &mut usize, ranks: &mut [(f64, usize); N]| {
                let face = &self.faces[id];
                let Some((depth, src)) = face.sample(p, &self.camera, opaque) else {
                    return;
                };
                let depth = if exact { depth } else { face.depth_key };
                if N == 0 {
                    hits.push((depth, id + terrain.len(), src));
                    *len += 1;
                    return;
                }
                // Faces stay in submission order. Reverse that order on ties
                // because the prefix is nearest first.
                let before = |&(d, index): &(f64, usize)| {
                    d.total_cmp(&depth).then_with(|| id.cmp(&index)).is_lt()
                };
                let i = if *len == 0 || before(&ranks[*len - 1]) {
                    *len
                } else {
                    ranks[..*len].partition_point(before)
                };
                if i == N {
                    return;
                }
                let end = (*len).min(N - 1);
                if i < end {
                    ranks.copy_within(i..end, i + 1);
                    front.copy_within(i..end, i + 1);
                }
                ranks[i] = (depth, id);
                front[i] = src;
                *len = (*len + 1).min(N);
            };
        // Once a large face selects ray depth, the same strict bound
        // applies to both trees. Keep ties for submission ordering.
        let limit = |len: usize, ranks: &[(f64, usize); N]| {
            if N != 0 && len == N {
                ranks[N - 1].0.next_up().min(opaque)
            } else {
                opaque
            }
        };
        while node < self.small_start {
            let n = &self.nodes[node];
            if !n
                .envelope
                .possible(p, distances, &self.camera, limit(len, &ranks))
            {
                node = n.end;
                continue;
            }
            for &id in &self.wide[n.range.clone()] {
                insert(id, true, &mut len, &mut ranks);
            }
            node += 1;
        }
        for (map, d) in self.narrow.iter().zip(distances) {
            let Some(ids) = map.get(&bin(d)) else {
                continue;
            };
            for &id in ids {
                insert(id, true, &mut len, &mut ranks);
            }
        }
        // Only a hit on a large face selects sample depth. Otherwise the
        // small-face tree is already in reverse draw order.
        let exact = len != 0;
        while node < self.nodes.len() && (exact || len < N || N == 0) {
            let n = &self.nodes[node];
            if !n
                .envelope
                .possible(p, distances, &self.camera, limit(len, &ranks))
            {
                node = n.end;
                continue;
            }
            for &id in &self.wide[n.range.clone()] {
                insert(id, exact, &mut len, &mut ranks);
            }
            node += 1;
        }
        for &id in local {
            insert(id, exact, &mut len, &mut ranks);
        }
        // When a sheet hits, the packet's terrain list is already in ray
        // order. At equal depth terrain was submitted first, so its entry
        // comes after every sheet in the nearest-first prefix.
        if exact && !terrain.is_empty() {
            for (j, &(d, c)) in terrain.iter().enumerate() {
                if N == 0 {
                    hits.push((d, terrain.len() - 1 - j, c));
                    continue;
                }
                if len == N && d >= ranks[N - 1].0 {
                    break;
                }
                let i = ranks[..len].partition_point(|r| !r.0.total_cmp(&d).is_gt());
                if i == N {
                    break;
                }
                let end = len.min(N - 1);
                if i < end {
                    ranks.copy_within(i..end, i + 1);
                    front.copy_within(i..end, i + 1);
                }
                ranks[i] = (d, 0);
                front[i] = c;
                len = (len + 1).min(N);
            }
        }
        if N == 0 {
            let mut dst = initial;
            hits.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            for &(_, _, src) in &hits {
                blend(&mut dst, src);
            }
            return (dst, hits.len(), true);
        }
        if len == N {
            if valid_destination(initial)
                && let Some(result) = certified(&front)
            {
                return (result, len, false);
            }
            // A byte boundary may need a longer prefix. Keep the same
            // certificate and cap the second attempt before exact replay.
            if N == PREFIX {
                return self.resolve::<{ 2 * PREFIX }>(p, opaque, initial, local, terrain);
            }
            return self.resolve::<0>(p, opaque, initial, local, terrain);
        }
        let mut dst = initial;
        for &s in front[..len].iter().rev() {
            blend(&mut dst, s);
        }
        (dst, len, false)
    }
}

fn resolve(
    tiles: &[Mutex<StreamTile>],
    triangles: &[Triangle],
    workers: &Workers,
    set: &TextureSet,
    camera: &Camera,
    tile_size: u32,
) -> bool {
    let last = tiles.last().unwrap().lock().unwrap().job;
    let (width, height) = (last.x0 + last.width, last.y0 + last.height);
    let Some(faces) = prepare_faces(triangles, set, camera, tile_size, width, height, None) else {
        return false;
    };
    if faces.is_empty() {
        return true;
    }
    if blocks::render(tiles, &faces, workers, camera, tile_size) {
        return true;
    }
    let (stack, local, clip) = build_stack(faces, camera, tile_size, width, height);
    let fallback = std::sync::atomic::AtomicU64::new(0);
    workers.for_each(tiles, |tile| {
        let mut tile = tile.lock().expect("stream tile mutex poisoned");
        let job = tile.job;
        let mut count = 0;
        let mut slow = 0;
        let mut nearby = Vec::new();
        for &id in local.get(job.index) {
            if nearby.is_empty() {
                nearby.resize_with((job.width * job.height) as usize, Vec::new);
            }
            let [x0, y0, x1, y1] = stack.faces[id as usize].rect;
            for y in job.y0.max(y0.max(0) as u32)..(job.y0 + job.height).min((y1 + 1).max(0) as u32)
            {
                for x in
                    job.x0.max(x0.max(0) as u32)..(job.x0 + job.width).min((x1 + 1).max(0) as u32)
                {
                    nearby[((y - job.y0) * job.width + x - job.x0) as usize].push(id as usize);
                }
            }
        }
        for y in job.y0.max(clip[1])..(job.y0 + job.height).min(clip[3]) {
            for x in job.x0.max(clip[0])..(job.x0 + job.width).min(clip[2]) {
                let i = ((y - job.y0) * job.width + x - job.x0) as usize;
                let opaque = tile.depths.get(i).copied().unwrap_or(f64::INFINITY);
                let initial = tile.colors.get(i).copied().unwrap_or([0.; 4]);
                let p = [x as f64 + 0.5, y as f64 + 0.5, 0.];
                let ids = nearby.get(i).map_or(&[][..], Vec::as_slice);
                let (color, n, full) = stack.resolve::<PREFIX>(p, opaque, initial, ids, &[]);
                if n != 0 {
                    // This is the last pass and glass never writes depth.
                    if tile.colors.is_empty() {
                        tile.colors
                            .resize((job.width * job.height) as usize, [0.; 4]);
                    }
                    tile.colors[i] = color;
                    count += n as u64;
                }
                slow += u64::from(full);
            }
        }
        tile.counters.pixels_tested += count;
        tile.counters.pixels_written += count;
        if tile.counters.samples_enabled {
            tile.counters.samples[2].tested += count;
            tile.counters.samples[2].written += count;
        }
        fallback.fetch_add(slow, std::sync::atomic::Ordering::Relaxed);
    });
    if std::env::var_os("BLOCKSCOPE_STREAM_TIMING").is_some() {
        eprintln!(
            "deep {} input, {} faces, {} nodes, {} full samples",
            triangles.len(),
            stack.faces.len(),
            stack.nodes.len(),
            fallback.into_inner()
        );
    }
    true
}

fn prepare_faces<'a>(
    triangles: &[Triangle],
    set: &'a TextureSet,
    camera: &Camera,
    tile_size: u32,
    width: u32,
    height: u32,
    mut regular: Option<&mut Vec<usize>>,
) -> Option<Vec<Face<'a>>> {
    let samplers: Vec<_> = (0..set.len().min(65536))
        .map(|id| Sampler::new(set, id as u16, TextureFilter::Nearest).unwrap())
        .collect();
    let mut checked = vec![false; samplers.len()];
    let mut faces = Vec::with_capacity(triangles.len());
    for (i, t) in triangles.iter().enumerate() {
        if !t.large
            && let Some(ids) = &mut regular
        {
            ids.push(i);
            continue;
        }
        let (points, plane) = t.cpu_geometry(camera);
        let [a, b, c] = points;
        let area = edge(a, b, c);
        if area.abs() < 1e-12 {
            continue;
        }
        let [x, y, u, v] = bounds(&points);
        if u < 0. || v < 0. || x >= f64::from(width) || y >= f64::from(height) {
            continue;
        }
        let span = (u - x).max(v - y) + 2.;
        let colors = t.colors();
        if regular.is_some() && (set.entity_texture_pass(t.texture).is_some() || set.portal_effect(t.texture).is_some())
            || !points
            .iter()
            .all(|v| v[0].abs() <= 32768. && v[1].abs() <= 32768.)
            || 128. * f64::EPSILON * span * span > 0.001 * area.abs()
            // Alpha is uniform. Byte RGB and AO are already in [0,1]
            // before shading, so only exceptional shades need a full scan.
            || colors[0][3] < 0.9
            || (!(0.0..=1.).contains(&t.shade)
                && colors.iter().flatten().any(|v| !(0.0..=1.).contains(v)))
        {
            regular.as_mut()?.push(i);
            continue;
        }
        let Some(mut sampler) = samplers.get(t.texture as usize).copied() else {
            regular.as_mut()?.push(i);
            continue;
        };
        let seen = &mut checked[t.texture as usize];
        if !*seen {
            let texture = set.get(t.texture).unwrap();
            if texture.width == 0
                || texture.height == 0
                || texture
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|v| !(64..=224).contains(&v[3]))
            {
                regular.as_mut()?.push(i);
                continue;
            }
            *seen = true;
        }
        let uvs = t.uvs();
        if t.sampling.filtered() {
            sampler = Sampler::display(
                set,
                t.texture,
                TextureFilter::Nearest,
                &points,
                &uvs,
                camera.supersample,
                t.sampling,
            )?;
        }
        let mut rect = sample_rect([x, y, u, v], area);
        // Match the bin clipping, including the inclusive upper tile.
        for (k, low, high) in [(0, x, u), (1, y, v)] {
            let bin = |s: f64| (s / f64::from(tile_size)) as i32;
            rect[k] = rect[k].max(bin(low.max(0.)) * tile_size as i32);
            rect[k + 2] = rect[k + 2].min((bin(high) + 1) * tile_size as i32 - 1);
        }
        faces.push(Face {
            source: i,
            large: t.large,
            open: open_edges(points, area > 0.),
            depth_key: t.depth_key,
            points,
            plane,
            rect,
            inv: area.recip(),
            colors,
            uvs,
            texture: sampler,
        });
    }
    Some(faces)
}
type Strips = [std::collections::HashMap<i32, Vec<usize>>; 3];
fn index_strip(f: &Face, camera: &Camera, narrow: &mut Strips, i: usize) -> bool {
    let Some(plane) = f.plane else {
        return false;
    };
    let env = Envelope::of(f, camera);
    let strip = env.strips[plane.axis()];
    // Each narrow face has at most two references. Near-zero normals
    // offer no spatial discrimination, so keep them in the tree.
    if let Some((axis, lo, hi)) = strip.iter().enumerate().find_map(|(axis, &[a, b])| {
        let (lo, hi) = (bin(a), bin(b));
        (hi - lo <= 1 && camera.up()[axis].abs() + camera.right()[axis].abs() > 0.1)
            .then_some((axis, lo, hi))
    }) {
        for key in lo..=hi {
            narrow[axis].entry(key).or_default().push(i);
        }
        true
    } else {
        false
    }
}

fn build_stack<'a>(
    faces: Vec<Face<'a>>,
    camera: &Camera,
    tile_size: u32,
    width: u32,
    height: u32,
) -> (Stack<'a>, super::BinSet, [u32; 4]) {
    let mut wide = Vec::new();
    let mut small = Vec::new();
    let mut local = super::BinSet::new(width, height, tile_size);
    let mut narrow: [std::collections::HashMap<i32, Vec<usize>>; 3] = Default::default();
    let mut clip = [width, height, 0, 0];
    for (i, f) in faces.iter().enumerate() {
        for k in 0..2 {
            clip[k] = clip[k].min(f.rect[k].max(0) as u32);
            clip[k + 2] = clip[k + 2].max((f.rect[k + 2] + 1).max(0) as u32);
        }
        if !f.large {
            // Block faces interleave in depth across the whole projection.
            // Expand only short scan windows into tile-local sample lists.
            if (f.rect[2] - f.rect[0]) < 16 && (f.rect[3] - f.rect[1]) < 16 {
                local.push_bounds(bounds(&f.points), i as u32);
                continue;
            }
            small.push(i);
            continue;
        }
        if !index_strip(f, camera, &mut narrow, i) {
            wide.push(i);
        }
    }
    let mut nodes = Vec::with_capacity(4 * wide.len().div_ceil(LEAF));
    if !wide.is_empty() {
        wide.sort_unstable_by(|&a, &b| {
            let key = |i: usize| {
                faces[i]
                    .plane
                    .map_or((3, faces[i].depth_key), |p| (p.axis(), p.order(camera)))
            };
            let (p, q) = (key(a), key(b));
            p.0.cmp(&q.0)
                .then_with(|| p.1.total_cmp(&q.1))
                .then_with(|| b.cmp(&a))
        });
        build(&mut nodes, &faces, &wide, 0, camera);
    }
    let split = nodes.len();
    if !small.is_empty() {
        small.sort_unstable_by(|&a, &b| {
            faces[a]
                .depth_key
                .total_cmp(&faces[b].depth_key)
                .then_with(|| b.cmp(&a))
        });
        build(&mut nodes, &faces, &small, wide.len(), camera);
        wide.extend(small);
    }
    let stack = Stack {
        nodes,
        small_start: split,
        wide,
        narrow,
        faces,
        camera: camera.clone(),
    };
    (stack, local, clip)
}

#[cfg(test)]
mod tests;
