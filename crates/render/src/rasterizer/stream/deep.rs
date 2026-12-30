//! Resolve very deep stacks without copying a triangle into every tile.
//! Traverse in reverse draw order, then apply the original f32 operations
//! far-to-near. A prefix is enough only if it determines all four output bytes.
use super::{
    Camera, Mutex, RenderOptions, RenderPrecision, StreamTile, TextureSet, Triangle, Workers,
};
use crate::depth::Plane;
use crate::rasterizer::geometry::{bounds, edge, sample_bounds, to_u8};
use crate::rasterizer::tile::blend;
use blockscope_material::{Texture, TextureFilter};

const LEAF: usize = 16;
const PREFIX: usize = 24;
pub(in crate::rasterizer) const MAX_TRIANGLES: usize = 1 << 20;

pub(super) fn store(
    options: &RenderOptions,
    textures: Option<&TextureSet>,
    camera: &Camera,
    tile_size: u32,
    budget: Option<usize>,
) -> super::TranslucentStore {
    let width = options.internal_width();
    let height = options.internal_height();
    let mut store = super::TranslucentStore::new(
        budget.unwrap_or(super::DEFAULT_TRANSLUCENT_BUDGET),
        width.div_ceil(tile_size),
        height.div_ceil(tile_size),
        tile_size,
        camera,
    );
    if budget.is_none() && eligible(options, textures) {
        store.allow_deep(width, height);
    }
    store
}

fn eligible(options: &RenderOptions, textures: Option<&TextureSet>) -> bool {
    !cfg!(target_arch = "wasm32")
        && options.precision == RenderPrecision::Exact
        && options.texture_filter == TextureFilter::Nearest
        && options.internal_width().max(options.internal_height()) <= 16384
        && textures.is_some_and(|set| !set.has_effects() && !set.has_entity_texture_passes())
}

pub(in crate::rasterizer) fn overlaps(
    triangles: &[Triangle],
    incoming: &[Triangle],
    [width, height]: [u32; 2],
    camera: &Camera,
) -> bool {
    let len = triangles.len() + incoming.len();
    if !(65536..=MAX_TRIANGLES).contains(&len) {
        return false;
    }
    let stride = len.min(super::DEFAULT_TRANSLUCENT_BUDGET) / 128;
    let area = (0..128)
        .map(|i| {
            let index = i * stride;
            let t = triangles
                .get(index)
                .unwrap_or_else(|| &incoming[index - triangles.len()]);
            let [x, y, u, v] = bounds(&t.cpu_geometry(camera).0);
            (u - x) * (v - y)
        })
        .sum::<f64>();
    area >= 0.15 * f64::from(width) * f64::from(height)
}

pub(super) fn render_memory(
    tiles: &[Mutex<StreamTile>],
    triangles: &[Triangle],
    options: &RenderOptions,
    workers: &Workers,
    textures: Option<&TextureSet>,
    camera: &Camera,
    tile_size: u32,
) {
    if triangles.is_empty() {
        return;
    }
    let width = options.internal_width();
    let height = options.internal_height();
    let broad = overlaps(triangles, &[], [width, height], camera) && eligible(options, textures);
    if broad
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
    // A late incompatible triangle can invalidate the fast path after the
    // store has expanded. Bound replication to one index list per worker.
    if broad && triangles.len() > super::DEFAULT_TRANSLUCENT_BUDGET {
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
        return;
    }
    let bins = super::bin_triangles(triangles, width, height, tile_size, camera);
    let touched: Vec<_> = (0..bins.len()).filter(|&i| !bins.is_empty(i)).collect();
    super::render_stream_translucent(
        tiles, triangles, &bins, &touched, options, workers, textures, camera,
    );
}

struct Face<'a> {
    points: [[f64; 3]; 3],
    plane: Plane,
    rect: [i32; 4],
    inv: f64,
    colors: [[f32; 4]; 3],
    uvs: [[f32; 2]; 3],
    texture: &'a Texture,
}

impl Face<'_> {
    #[inline]
    fn sample(&self, p: [f64; 3], camera: &Camera, opaque: f64) -> Option<[f32; 4]> {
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
        if self.plane.depth(camera, [x, y]) >= opaque {
            return None;
        }
        let [b0, b1, b2] = w.map(|v| v * self.inv);
        let interp = |a: f32, b: f32, c: f32| {
            (f64::from(a) * b0 + f64::from(b) * b1 + f64::from(c) * b2) as f32
        };
        let uv = std::array::from_fn(|i| interp(self.uvs[0][i], self.uvs[1][i], self.uvs[2][i]));
        let texel = self.texture.sample(uv, TextureFilter::Nearest)?;
        Some(std::array::from_fn(|i| {
            interp(self.colors[0][i], self.colors[1][i], self.colors[2][i]) * texel[i]
        }))
    }
}

// Each accepted sample satisfies three signed affine half-planes. Take
// component-wise maxima: x and y are nonnegative, so this is an upper
// envelope even if successive triangles have unrelated shapes.
#[derive(Clone, Copy)]
struct Envelope {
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
        nearest[face.plane.axis()] = Some(face.plane);
        let mut strips = [[[f64::INFINITY, f64::NEG_INFINITY]; 3]; 3];
        let [x, y, u, v] = bounds(&face.points);
        let span = (u - x).max(v - y) + 2.;
        // The negative exact barycentric weights at a rounded-in point
        // sum in magnitude to <= 64 eps span² / area. A projected span
        // is at most 2 span. Also cover rounding of both projections.
        let pad = 128. * f64::EPSILON * span * span * span * face.inv.abs() + 1e-8;
        for point in face.points {
            for (range, d) in strips[face.plane.axis()]
                .iter_mut()
                .zip(projections(point, camera))
            {
                range[0] = range[0].min(d - pad);
                range[1] = range[1].max(d + pad);
            }
        }
        Self {
            rect: face.rect,
            edges,
            nearest,
            strips,
        }
    }
    fn include(&mut self, other: Self, camera: &Camera) {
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
        self.nearest.iter().flatten().any(|q| {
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
fn certified(front: &[[f32; 4]]) -> Option<[f32; 4]> {
    let mut lo = [0f32; 4];
    let mut hi = [2., 2., 2., 1.];
    for s in front.iter().rev() {
        let a = s[3];
        let l = lo[3] * (1. - a);
        let h = hi[3] * (1. - a);
        lo[3] = a + l;
        hi[3] = a + h;
        let il = 1. / hi[3];
        let ih = 1. / lo[3];
        for j in 0..3 {
            lo[j] = (s[j] * a + lo[j] * l) * il;
            hi[j] = (s[j] * a + hi[j] * h) * ih;
        }
    }
    (lo.map(to_u8) == hi.map(to_u8)).then_some(lo)
}

struct Stack<'a> {
    nodes: Vec<Node>,
    wide: Vec<usize>,
    narrow: [std::collections::HashMap<i32, Vec<usize>>; 3],
    faces: Vec<Face<'a>>,
    camera: &'a Camera,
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
    ) -> ([f32; 4], usize, bool) {
        let mut front = [[0.; 4]; N];
        let mut ranks = [usize::MAX; N];
        let mut len = 0;
        let mut node = 0;
        let distances = projections(p, self.camera);
        'wide: while node < self.nodes.len() {
            let n = &self.nodes[node];
            if !n.envelope.possible(p, distances, self.camera, opaque) {
                node = n.end;
                continue;
            }
            for &id in &self.wide[n.range.clone()] {
                if let Some(src) = self.faces[id].sample(p, self.camera, opaque) {
                    ranks[len] = id;
                    front[len] = src;
                    len += 1;
                    if len == N {
                        break 'wide;
                    }
                }
            }
            node += 1;
        }
        // Each list is sorted by reverse draw order. Merge only hits that
        // precede the last retained face; never change depth ties.
        for (map, d) in self.narrow.iter().zip(distances) {
            let Some(ids) = map.get(&bin(d)) else {
                continue;
            };
            for &id in ids {
                if id >= ranks[N - 1] {
                    break;
                }
                if let Some(src) = self.faces[id].sample(p, self.camera, opaque) {
                    let i = ranks[..len].partition_point(|&r| r < id);
                    let end = len.min(N - 1);
                    ranks.copy_within(i..end, i + 1);
                    front.copy_within(i..end, i + 1);
                    ranks[i] = id;
                    front[i] = src;
                    len = (len + 1).min(N);
                }
            }
        }
        if len == N {
            if initial[3] >= 0.
                && initial[3] <= 1.
                && initial[..3].iter().all(|&v| (0.0..=2.).contains(&v))
                && let Some(result) = certified(&front)
            {
                return (result, len, false);
            }
            // A byte boundary may need a longer prefix. Keep the same
            // certificate and cap the second attempt before exact replay.
            if N == PREFIX {
                return self.resolve::<{ 2 * PREFIX }>(p, opaque, initial);
            }
            let mut dst = initial;
            len = 0;
            for face in self.faces.iter().rev() {
                if let Some(src) = face.sample(p, self.camera, opaque) {
                    blend(&mut dst, src);
                    len += 1;
                }
            }
            return (dst, len, true);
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
    let mut checked = vec![false; 65536];
    let mut order: Vec<_> = (0..triangles.len()).collect();
    order.sort_unstable_by(|&a, &b| {
        triangles[a]
            .depth_key
            .total_cmp(&triangles[b].depth_key)
            .then_with(|| b.cmp(&a))
    });
    let mut faces = Vec::with_capacity(order.len());
    for id in order {
        let t = &triangles[id];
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
        if !points
            .iter()
            .all(|v| v[0].abs() <= 32768. && v[1].abs() <= 32768.)
            || 128. * f64::EPSILON * span * span > 0.001 * area.abs()
            || colors
                .iter()
                .any(|c| c[3] < 0.9 || c.iter().any(|v| !(0.0..=1.).contains(v)))
        {
            return false;
        }
        let Some(plane) = plane else {
            return false;
        };
        let Some(texture) = set.get(t.texture) else {
            return false;
        };
        let seen = &mut checked[t.texture as usize];
        if !*seen {
            if texture.width == 0
                || texture.height == 0
                || texture
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|v| !(64..=224).contains(&v[3]))
            {
                return false;
            }
            *seen = true;
        }
        let mut rect = sample_bounds(&points, area);
        // Match the bin clipping, including the inclusive upper tile.
        for (k, low, high) in [(0, x, u), (1, y, v)] {
            let bin = |s: f64| (s / f64::from(tile_size)) as i32;
            rect[k] = rect[k].max(bin(low.max(0.)) * tile_size as i32);
            rect[k + 2] = rect[k + 2].min((bin(high) + 1) * tile_size as i32 - 1);
        }
        faces.push(Face {
            points,
            plane,
            rect,
            inv: area.recip(),
            colors,
            uvs: t.uvs(),
            texture,
        });
    }
    if faces.is_empty() {
        return false;
    }
    let mut wide = Vec::new();
    let mut narrow: [std::collections::HashMap<i32, Vec<usize>>; 3] = Default::default();
    let mut clip = [width, height, 0, 0];
    for (i, f) in faces.iter().enumerate() {
        for k in 0..2 {
            clip[k] = clip[k].min(f.rect[k].max(0) as u32);
            clip[k + 2] = clip[k + 2].max((f.rect[k + 2] + 1).max(0) as u32);
        }
        let env = Envelope::of(f, camera);
        let strip = env.strips[f.plane.axis()];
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
        } else {
            wide.push(i);
        }
    }
    let mut nodes = Vec::with_capacity(4 * wide.len().div_ceil(LEAF));
    if !wide.is_empty() {
        build(&mut nodes, &faces, &wide, 0, camera);
    }
    let stack = Stack {
        nodes,
        wide,
        narrow,
        faces,
        camera,
    };
    let fallback = std::sync::atomic::AtomicU64::new(0);
    workers.for_each(tiles, |tile| {
        let mut tile = tile.lock().expect("stream tile mutex poisoned");
        let job = tile.job;
        let mut count = 0;
        let mut slow = 0;
        for y in job.y0.max(clip[1])..(job.y0 + job.height).min(clip[3]) {
            for x in job.x0.max(clip[0])..(job.x0 + job.width).min(clip[2]) {
                let i = ((y - job.y0) * job.width + x - job.x0) as usize;
                let opaque = tile.depths.get(i).copied().unwrap_or(f64::INFINITY);
                let initial = tile.colors.get(i).copied().unwrap_or([0.; 4]);
                let (color, n, full) =
                    stack.resolve::<PREFIX>([x as f64 + 0.5, y as f64 + 0.5, 0.], opaque, initial);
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

#[cfg(test)]
mod tests {
    use super::super::{Background, TileJob, render_translucent_tile};
    use super::*;

    #[test]
    fn a_rounding_boundary_requires_the_tail() {
        // The two possible destinations straddle the 127/128 boundary.
        let front = [[0.5, 0., 0., 0.25]; PREFIX];
        let outputs = [0., 1.].map(|v| {
            let mut dst = [v, v, v, 1.];
            for &s in &front {
                blend(&mut dst, s);
            }
            to_u8(dst[0])
        });
        assert_eq!(outputs, [127, 128]);
        assert!(certified(&front).is_none());
    }

    #[test]
    fn closed_edges_and_equal_depth_follow_the_tile_order() {
        let options = RenderOptions {
            width: 8,
            height: 8,
            padding: 0.,
            supersample: 1,
            ..Default::default()
        };
        let camera = Camera::new(
            &blockscope_scene::Bounds {
                min: [0; 3],
                max_exclusive: [1; 3],
            },
            &options,
        )
        .unwrap();
        let mut set = TextureSet::new();
        let texture = set.insert_rgba(1, 1, vec![255, 255, 255, 102]).unwrap();
        let triangles: Vec<_> = (0..100)
            .map(|i| Triangle {
                points: [[0., 0., 0.], [8., 0., 0.], [0., 8., 0.]],
                plane: 3,
                color: if i % 2 == 0 {
                    [255, 0, 0, 255]
                } else {
                    [0, 255, 0, 255]
                },
                shade: 1.,
                ao: [3; 3],
                uvs: [[0; 2]; 3],
                texture,
                depth_key: 1.,
            })
            .collect();
        let make = || {
            StreamTile::new(
                TileJob {
                    index: 0,
                    x0: 0,
                    y0: 0,
                    width: 8,
                    height: 8,
                },
                Background::Transparent,
            )
        };
        let mut reference = make();
        render_translucent_tile(
            &mut reference,
            &triangles,
            0..triangles.len(),
            &options,
            Some(&set),
            &camera,
        );
        let tile = Mutex::new(make());
        assert!(resolve(
            std::slice::from_ref(&tile),
            &triangles,
            &Workers::new(1),
            &set,
            &camera,
            8
        ));
        let actual = tile.into_inner().unwrap();
        assert!(actual.counters.pixels_written < reference.counters.pixels_written);
        for (a, b) in actual.colors.iter().zip(&reference.colors) {
            assert_eq!(a.map(to_u8), b.map(to_u8));
        }
    }
}
