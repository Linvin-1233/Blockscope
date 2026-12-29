//! Conservative owner selection for the native full-frame CPU stream.
//! The mesh still resolves its complete neighborhood, including skipped cells.
use super::ray_direct::Models;
use super::{Camera, RenderPrecision, Scene, StreamingRenderer};
use blockscope_material::MaterialSnapshot;
use blockscope_mesh::{
    BlockCatalog, FaceDirection, RenderLayer, ResolvedBlock, is_pure_fluid, needs_water_style,
};
use std::sync::atomic::{AtomicU64, Ordering};
mod sparse;
use blockscope_mesh::OwnerFilter;

const SCRATCH: usize = (128 << 20) - (128 << 10);
const MAX_PALETTE: usize = 1 << 20;

pub(in crate::rasterizer) const SOLID: u8 = 1;
const OVERHANG: u8 = 2;
const ALWAYS: u8 = 4;
pub(in crate::rasterizer) const CULLS_NEIGHBOR: u8 = 8;

// Screen coordinates in blocks. Keep triangles whose area might collapse
// after page-local f32 addition or compact glass projection. Each endpoint
// moves by < 0.0005 per component at the scales and dimensions admitted below.
fn stable(camera: &Camera, vertices: [[f32; 3]; 4]) -> bool {
    let points = vertices.map(|v| {
        [camera.right(), camera.up()].map(|basis| {
            (0..3)
                .map(|a| f64::from(v[a]) * basis[a] / 16.)
                .sum::<f64>()
        })
    });
    let diff = |i: usize| [points[i][0] - points[0][0], points[i][1] - points[0][1]];
    let [x, y] = diff(2);
    [1, 3].into_iter().all(|i| {
        let [u, v] = diff(i);
        (x * v - y * u).abs() > 0.001 * (x.abs() + y.abs() + u.abs() + v.abs()) + 0.0001
    })
}

fn full_cube(block: &ResolvedBlock) -> bool {
    block.occludes()
        && block.model.quads.len() == 6
        && FaceDirection::ALL.into_iter().all(|face| {
            let normal = face.normal();
            let (u, v) = face.tangents();
            let axis = 3 - u - v;
            block.model.quads.iter().any(|q| {
                if q.normal != normal
                    || q.cullface.is_some_and(|c| c != face)
                    || q.layer.unwrap_or(block.layer) != RenderLayer::Opaque
                {
                    return false;
                }
                let mut corners = 0;
                for i in 0..4 {
                    let p = q.vertices[i];
                    if p[axis] != if normal[axis] > 0. { 16. } else { 0. }
                        || ![0., 16.].contains(&p[u])
                        || ![0., 16.].contains(&p[v])
                    {
                        return false;
                    }
                    let next = q.vertices[(i + 1) % 4];
                    if p[u] != next[u] && p[v] != next[v] {
                        return false;
                    }
                    corners |= 1 << (u8::from(p[u] > 0.) + 2 * u8::from(p[v] > 0.));
                }
                corners == 15
            })
        })
}

impl StreamingRenderer<'_> {
    /// Return an owner predicate for unquantized, unmerged block models.
    /// Switch to a screen-space index for sparse or oversized grids.
    pub fn visible_owners(
        &self,
        scene: &Scene,
        snapshot: &MaterialSnapshot,
    ) -> Option<impl OwnerFilter + use<>> {
        if cfg!(any(target_arch = "wasm32", target_pointer_width = "32"))
            || self.options.precision != RenderPrecision::Exact
        {
            return None;
        }
        let min = scene.bounds.min;
        if self.camera.forward().iter().any(|d| d.abs() < 0.05)
            || self.camera.scale() > 512.
            || self.width.max(self.height) > 16384
            || self
                .textures
                .is_some_and(|set| set.has_entity_texture_passes())
        {
            return None;
        }
        let size: [usize; 3] =
            std::array::from_fn(|a| scene.bounds.max_exclusive[a].abs_diff(min[a]) as usize);
        let [sx, sy, sz] = size;
        let volume = sx.checked_mul(sy).and_then(|n| n.checked_mul(sz));
        if scene.statistics.non_air < 1_000_000 && volume.is_some_and(|n| n <= 1 << 24) {
            return None;
        }
        if volume
            .is_none_or(|n| n > (SCRATCH - 16) * 4 / 5 || scene.statistics.non_air < n as u64 / 20)
            || size.iter().any(|&s| s > 4096)
            || (0..3).any(|a| (self.camera.center()[a] - min[a] as f64).abs() > 4096.)
            || self.camera.scale() < 3.
        {
            return Some(Owners::Sparse(sparse::Sparse::build(self, scene, snapshot)));
        }
        let n = volume?;
        if n < 1_000_000 {
            return None;
        }
        // PageGrid resolves overlapping regions last-first, including air.
        let mut cells = vec![0u8; n];
        let mut witnesses = Models::new();
        let enabled = !(cfg!(all(feature = "diagnostics", not(target_arch = "wasm32")))
            && std::env::var_os("BLOCKSCOPE_SAMPLE_ORACLE").is_some()
            && std::env::var_os("BLOCKSCOPE_RECORD").is_some());
        for r in &scene.regions {
            if r.palette.len() > MAX_PALETTE {
                return None;
            }
            let mut props = vec![0; r.palette.len()];
            for (i, state) in r.used_palette() {
                let b = snapshot.resolve(state);
                let fluid = is_pure_fluid(state);
                let solid = !state.is_air() && !fluid && full_cube(&b);
                let mut flag = u8::from(solid) | (u8::from(b.occludes()) * CULLS_NEIGHBOR);
                let [dx, dy, dz] = self.camera.forward().map(f64::abs);
                // Waterlogged source corners range from (8/9)*10/13 to 1.
                // A shallower view could make either top triangle edge-on.
                if fluid
                    || (needs_water_style(state) && dy < 0.32 * (dx + dz) + 0.02)
                    || b.model
                        .quads
                        .iter()
                        .any(|q| !stable(&self.camera, q.vertices))
                {
                    flag |= ALWAYS;
                }
                for &v in b
                    .model
                    .quads
                    .iter()
                    .flat_map(|q| q.vertices.iter().flatten())
                {
                    if !(-16.0..=32.0).contains(&v) {
                        flag |= ALWAYS;
                    } else if !(0.0..=16.0).contains(&v) {
                        flag |= OVERHANG;
                    }
                }
                props[i] = if enabled && !solid && !fluid && !state.is_air() {
                    witnesses.register(&self.camera, &b, flag)
                } else {
                    flag
                };
            }
            if scene.regions.len() == 1 && r.origin == min && r.size.map(|s| s as usize) == size {
                if !props.iter().any(|&v| witnesses.flags(v) & SOLID != 0) {
                    return None;
                }
                let mut chunks: Vec<_> = cells.chunks_mut(64 * 1024).enumerate().collect();
                self.workers.for_each_mut(&mut chunks, |(part, chunk)| {
                    for (i, dst) in chunk.iter_mut().enumerate() {
                        *dst = props[r.states.get((*part * 64 * 1024 + i) as u64) as usize];
                    }
                });
                break;
            }
            let [rx, _, rz] = r.size.map(|v| v as usize);
            let offset: [usize; 3] = std::array::from_fn(|a| (r.origin[a] - min[a]) as usize);
            let mut ids = r.states.iter();
            for y in 0..r.size[1] as usize {
                for z in 0..rz {
                    let start = offset[0] + sx * (offset[2] + z + sz * (offset[1] + y));
                    for dst in &mut cells[start..start + rx] {
                        *dst = props[ids.next()? as usize];
                    }
                }
            }
        }
        if !cells.iter().any(|&cell| witnesses.flags(cell) & SOLID != 0) {
            return None;
        }
        let mask = self.dense_owners(scene, min, size, cells, &witnesses);
        Some(Owners::Grid { min, size, mask })
    }

    fn shared_marks(
        &self,
        min: [i64; 3],
        size: [usize; 3],
        words: usize,
        cell: impl Fn(usize) -> u8 + Sync,
        witnesses: &Models,
    ) -> Vec<AtomicU64> {
        let mask: Vec<_> = (0..words).map(|_| AtomicU64::new(0)).collect();
        let rows: Vec<_> = (0..self.threads).collect();
        self.workers.for_each(&rows, |&part| {
            for y in (part..self.height as usize).step_by(self.threads) {
                for x in 0..self.width {
                    let _ = trace(
                        &self.camera,
                        [x as f64 + 0.5, y as f64 + 0.5],
                        min,
                        size,
                        &cell,
                        witnesses,
                        |i| {
                            let word = &mask[i >> 6];
                            let bit = 1 << (i & 63);
                            if word.load(Ordering::Relaxed) & bit == 0 {
                                word.fetch_or(bit, Ordering::Relaxed);
                            }
                        },
                    );
                }
            }
        });
        mask
    }

    fn dense_owners(
        &self,
        scene: &Scene,
        min: [i64; 3],
        size: [usize; 3],
        cells: Vec<u8>,
        witnesses: &Models,
    ) -> Vec<u64> {
        let now = super::timer();
        // Palette scratch is gone; at least two maps fit, including the
        // destination for expansion after merging the private row marks.
        let words = cells.len().div_ceil(64);
        let max_maps = (SCRATCH - cells.len()) / (words * size_of::<u64>());
        if max_maps < self.threads {
            let marks = self.shared_marks(min, size, words, |i| cells[i], witnesses);
            return self.expand(&cells, size, words, witnesses, |j| {
                marks[j / 64].load(Ordering::Relaxed) & (1 << (j % 64)) != 0
            });
        }
        let partitions = self.threads.min(max_maps);
        let mut maps = self.workers.map((0..partitions).collect(), |_, part| {
            let mut bits = vec![0u64; words];
            for y in (part..self.height as usize).step_by(partitions) {
                for x in 0..self.width {
                    let _ = trace(
                        &self.camera,
                        [x as f64 + 0.5, y as f64 + 0.5],
                        min,
                        size,
                        |i| cells[i],
                        witnesses,
                        |i| bits[i >> 6] |= 1 << (i & 63),
                    );
                }
            }
            bits
        });
        let mut bits = maps.pop().expect("at least one row partition");
        for map in maps {
            for (a, b) in bits.iter_mut().zip(map) {
                *a |= b;
            }
        }
        if self.timing {
            eprintln!(
                "ray walk {:?} size={size:?} regions={}",
                super::ResolveTiming::elapsed(now),
                scene.regions.len()
            );
        }
        self.expand(&cells, size, words, witnesses, |i| {
            bits[i / 64] & (1 << (i % 64)) != 0
        })
    }

    fn expand(
        &self,
        cells: &[u8],
        size: [usize; 3],
        words: usize,
        witnesses: &Models,
        marked: impl Fn(usize) -> bool + Sync,
    ) -> Vec<u64> {
        let mut active = vec![0u64; words];
        let mut chunks: Vec<_> = active.chunks_mut(1024).enumerate().collect();
        self.workers.for_each_mut(&mut chunks, |(part, chunk)| {
            let start = *part * 1024 * 64;
            for (j, &flag) in cells[start..cells.len().min(start + chunk.len() * 64)]
                .iter()
                .enumerate()
            {
                if retain(start + j, witnesses.flags(flag), size, &marked) {
                    chunk[j / 64] |= 1 << (j % 64);
                }
            }
        });
        drop(chunks);
        if self.timing {
            eprintln!(
                "owners {}",
                active.iter().map(|v| v.count_ones()).sum::<u32>()
            );
        }
        active
    }
}

enum Owners {
    Grid {
        min: [i64; 3],
        size: [usize; 3],
        mask: Vec<u64>,
    },
    Sparse(sparse::Sparse),
}
impl OwnerFilter for Owners {
    fn visible(&self, p: [i64; 3], region: usize, palette: usize) -> bool {
        match self {
            Self::Sparse(s) => s.visible(p, region, palette),
            Self::Grid { min, size, mask } => {
                let [x, y, z]: [usize; 3] = std::array::from_fn(|a| (p[a] - min[a]) as usize);
                let i = x + size[0] * (z + size[2] * y);
                mask[i / 64] & (1 << (i % 64)) != 0
            }
        }
    }
    fn page_visible(&self, origin: [i32; 3], regions: &[usize]) -> bool {
        match self {
            Self::Sparse(s) => s.page_visible(origin, regions),
            Self::Grid {
                min,
                size,
                mask: bits,
            } => {
                let [x, y, z]: [i64; 3] = std::array::from_fn(|a| i64::from(origin[a]) - min[a]);
                if x < 0 || x + 16 > size[0] as i64 {
                    return true;
                }
                for b in y.max(0)..(y + 16).min(size[1] as i64) {
                    for c in z.max(0)..(z + 16).min(size[2] as i64) {
                        let i = x as usize + size[0] * (c as usize + size[2] * b as usize);
                        let shift = i % 64;
                        if (bits[i / 64] >> shift) & 65535 != 0
                            || shift > 48 && bits[i / 64 + 1] << (64 - shift) & 65535 != 0
                        {
                            return true;
                        }
                    }
                }
                false
            }
        }
    }
}

// Always retain the outer shell for tangencies and rays just outside the
// grid. Protruding models get one more layer.
fn retain(i: usize, flag: u8, [sx, sy, sz]: [usize; 3], marked: impl Fn(usize) -> bool) -> bool {
    if marked(i) || flag & ALWAYS != 0 {
        return true;
    }
    let x = i % sx;
    let z = i / sx % sz;
    let y = i / (sx * sz);
    let border = x
        .min(sx - x - 1)
        .min(y.min(sy - y - 1))
        .min(z.min(sz - z - 1));
    border == 0
        || flag & OVERHANG != 0
            && (border == 1
                || (y - 1..=y + 1).any(|b| {
                    (z - 1..=z + 1).any(|c| (x - 1..=x + 1).any(|a| marked(a + sx * (c + sz * b))))
                }))
}

/// Traverse in sample order. The callback includes conservative edge neighbors.
/// A cube hit returns the packed grid index, entry axis and camera depth. Only the
/// index and axis identify the face; shading must reconstruct exact ray depth.
pub(super) fn trace(
    camera: &Camera,
    xy: [f64; 2],
    min: [i64; 3],
    size: [usize; 3],
    cell: impl Fn(usize) -> u8,
    witnesses: &Models,
    mut mark: impl FnMut(usize),
) -> Option<(usize, usize, f64)> {
    let d = camera.forward();
    let mut near = f64::NEG_INFINITY;
    let mut far = f64::INFINITY;
    let mut entry = 0;
    let o: [f64; 3] = std::array::from_fn(|a| camera.ray_origin_component(a, xy) - min[a] as f64);
    for a in 0..3 {
        let t0 = -o[a] / d[a];
        let t1 = (size[a] as f64 - o[a]) / d[a];
        if t0.min(t1) > near {
            entry = a;
            near = t0.min(t1);
        }
        far = far.min(t0.max(t1));
    }
    if near >= far {
        return None;
    }
    let mut p: [i32; 3] =
        std::array::from_fn(|a| ((o[a] + near * d[a]).floor() as i32).clamp(0, size[a] as i32 - 1));
    let step = d.map(|v| if v > 0. { 1 } else { -1 });
    let delta = d.map(|v| v.abs().recip());
    let mut t: [f64; 3] = std::array::from_fn(|a| (f64::from(p[a] + step[a].max(0)) - o[a]) / d[a]);
    let stride = [1, size[0] * size[2], size[0]];
    let mut i = (0..3).map(|a| p[a] as usize * stride[a]).sum::<usize>();
    let mut blocked = false;
    loop {
        mark(i);
        let id = cell(i);
        let a = if t[0] < t[1] {
            if t[0] < t[2] { 0 } else { 2 }
        } else if t[1] < t[2] {
            1
        } else {
            2
        };
        let edge = t[a];
        if witnesses.covers(id, o, d, p, near, edge) {
            return None;
        }
        let flags = witnesses.flags(id);
        // A full cube may have no entry face. Even cutout leaves can cause
        // should_cull to omit the neighboring cube's face behind a hole.
        if flags & SOLID != 0 && !blocked && edge - near > 0.002 {
            let at = |j: usize| o[j] + d[j] * near - f64::from(p[j]);
            let u = at((entry + 1) % 3);
            let v = at((entry + 2) % 3);
            // Accept only the interior of either possible triangulation.
            if u > 0.002
                && u < 0.998
                && v > 0.002
                && v < 0.998
                && (u - v).abs() > 0.001
                && (u + v - 1.).abs() > 0.001
            {
                return Some((i, entry, near));
            }
        }
        // Include either crossing order. With |direction| >= .05, a
        // .001-block margin on each side changes crossing order only within
        // .04 ray units. At corners the later two can both precede the first.
        let mut alt = 0;
        for b in 0..3 {
            if b != a && t[b] - edge < 0.04 && ((p[b] + step[b]) as usize) < size[b] {
                let offset = step[b] as isize * stride[b] as isize;
                let j = i.wrapping_add_signed(offset);
                mark(j);
                if alt != 0 {
                    let k = j.wrapping_add_signed(alt);
                    mark(k);
                }
                alt = offset;
            }
        }
        blocked = flags & CULLS_NEIGHBOR != 0;
        entry = a;
        p[a] += step[a];
        if p[a] as usize >= size[a] {
            return None;
        }
        i = i.wrapping_add_signed(step[a] as isize * stride[a] as isize);
        near = edge;
        t[a] += delta[a];
    }
}

#[test]
fn a_cutout_neighbor_can_remove_the_solid_entry_face_behind_a_hole() {
    let camera = Camera::new(
        &blockscope_scene::Bounds {
            min: [0; 3],
            max_exclusive: [3; 3],
        },
        &crate::RenderOptions {
            width: 101,
            height: 101,
            supersample: 1,
            camera_target: Some([1., 1.3, 1.45]),
            ..Default::default()
        },
    )
    .unwrap();
    // The center ray crosses from [0,1,1] into [1,1,1], then [1,0,1].
    let through = |neighbor| {
        let mut cells = [0; 27];
        cells[12] = neighbor;
        cells[13] = SOLID | CULLS_NEIGHBOR;
        let mut bits = [0];
        let _ = trace(
            &camera,
            [50.5, 50.5],
            [0; 3],
            [3; 3],
            |i| cells[i],
            &Models::new(),
            |i| bits[i >> 6] |= 1u64 << (i & 63),
        );
        bits[0] & (1 << 4) != 0
    };
    assert!(through(CULLS_NEIGHBOR));
    assert!(!through(0));
}
