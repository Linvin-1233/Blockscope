//! Conservative owner selection for the native full-frame CPU stream.
//! The mesh still resolves its complete neighborhood, including skipped cells.
use super::ray_direct::Models;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(test)]
mod cost_test;
pub(super) mod empty;
mod repeated;
mod spans;
mod sparse;
mod thin;
use super::{Camera, RenderPrecision, Scene, StreamingRenderer};
use blockscope_material::MaterialSnapshot;
use blockscope_mesh::OwnerFilter;
use blockscope_mesh::{
    BlockCatalog, FaceDirection, RenderLayer, ResolvedBlock, is_pure_fluid, needs_water_style,
};

const SOLID: u8 = 1;
const OVERHANG: u8 = 2;
const ALWAYS: u8 = 4;
const CULLS_NEIGHBOR: u8 = 8;

mod cost;

fn uncertain_water_surface(camera: &Camera) -> bool {
    // Waterlogged source corners range from (8/9)*10/13 to 1.
    // A shallower view could make either top triangle edge-on.
    let [dx, dy, dz] = camera.forward().map(f64::abs);
    dy < 0.32 * (dx + dz) + 0.02
}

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
    /// Use a screen-space index for sparse or oversized grids.
    pub fn visible_owners(
        &self,
        scene: &Scene,
        snapshot: &MaterialSnapshot,
    ) -> Option<impl OwnerFilter + use<>> {
        self.select_owners(scene, snapshot, false)
    }

    /// Bypass the performance policy only when an unfiltered stream failed.
    pub fn select_owners(
        &self,
        scene: &Scene,
        snapshot: &MaterialSnapshot,
        required: bool,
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
        let volume = sx.checked_mul(sy).and_then(|v| v.checked_mul(sz));
        let samples = u64::from(self.width) * u64::from(self.height);
        // At larger scales every in-frame cell intersects the sample grid.
        // Coverage alone cannot stand in for a required depth pass there.
        let coverage_only = self.camera.scale() < 0.001
            || (self.camera.scale() < 0.5
                && scene.statistics.non_air as f64 * self.camera.scale().powi(2)
                    < samples as f64 * 0.5);
        // Entire pages can fall between samples. Clipping those pages
        // needs no depth allocation or walk.
        let page_clip = coverage_only && self.camera.scale() * 16. * 3f64.sqrt() < 0.5;
        let budget = cost::Budget::new(
            scene,
            snapshot,
            samples,
            required || page_clip,
            &self.workers,
        );
        if budget.is_some()
            && scene.statistics.non_air == scene.statistics.volume
            && let Some(mask) = repeated::select(self, scene, snapshot)
        {
            return Some(Owners::Grid { min, size, mask });
        }
        // A byte per cell and at most two bitmaps coexist. Reserve another
        // MiB for row spans, chunk descriptors and material witnesses.
        if coverage_only
            || volume
                .is_none_or(|n| n > (127 << 20) * 4 / 5 || scene.statistics.non_air < n as u64 / 20)
            || size.iter().any(|&s| s > 4096)
            || (0..3).any(|a| (self.camera.center()[a] - min[a] as f64).abs() > 4096.)
            || self.camera.scale() < 3.
        {
            return sparse::Sparse::build(self, scene, snapshot, coverage_only, &budget?)
                .map(|s| Owners::Sparse(Box::new(s)));
        }
        let n = volume?;
        if n == 0 {
            return None;
        }
        let (budget, projection) = match budget {
            Some(budget) => (budget, None),
            None => {
                let bounds = spans::interior(scene, snapshot)?;
                if scene.statistics.volume - n as u64 > n as u64 / 16 {
                    return None;
                }
                (cost::Budget::limited(n as u64 / 4), Some(bounds))
            }
        };
        // Check material witnesses before allocating a byte per cell. Partial
        // opaque rectangles can stop rays even in a scene without full cubes.
        if projection.is_none()
            && !scene.statistics.blocks.keys().any(|state| {
                if state.is_air() || is_pure_fluid(state) {
                    return false;
                }
                let block = snapshot.resolve(state);
                full_cube(&block) || Models::can_cover(&self.camera, &block)
            })
        {
            if !required {
                return None;
            }
            return sparse::Sparse::build(self, scene, snapshot, false, &budget)
                .map(|s| Owners::Sparse(Box::new(s)));
        }
        // PageGrid resolves overlapping regions last-first, including air.
        let sparse = scene.statistics.non_air < n as u64 / 2;
        let mut overhang = false;
        let mut cells = vec![if sparse { empty::AIR } else { 0 }; n];
        let mut witnesses = Models::new();
        let mut thin = thin::Faces::new(scene);
        let enabled = !(cfg!(all(feature = "diagnostics", not(target_arch = "wasm32")))
            && std::env::var_os("BLOCKSCOPE_SAMPLE_ORACLE").is_some()
            && std::env::var_os("BLOCKSCOPE_RECORD").is_some());
        for (region, r) in scene.regions.iter().enumerate() {
            if projection.is_some() && region == 0 {
                cells.fill(SOLID | CULLS_NEIGHBOR);
                continue;
            }
            if r.palette.len() > 1 << 20 {
                return None;
            }
            let mut props = vec![0; r.palette.len()];
            for (i, state) in r.used_palette() {
                let b = snapshot.resolve(state);
                let fluid = is_pure_fluid(state);
                let solid = !state.is_air() && !fluid && full_cube(&b);
                let mut flag = u8::from(solid) | (u8::from(b.occludes()) * CULLS_NEIGHBOR);
                if fluid || (uncertain_water_surface(&self.camera) && needs_water_style(state)) {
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
                if flag & ALWAYS == 0 && thin.classify(&self.camera, i, &b) {
                    flag |= ALWAYS;
                }
                overhang |= flag & OVERHANG != 0;
                props[i] = if sparse && state.is_air() {
                    empty::AIR
                } else if enabled
                    && !solid
                    && !fluid
                    && !state.is_air()
                    && !state.name.ends_with("end_gateway")
                {
                    witnesses.register(&self.camera, &b, flag)
                } else {
                    flag
                };
            }
            let [rx, _, rz] = r.size.map(|v| v as usize);
            if scene.regions.len() == 1 && r.origin == min && r.size.map(|s| s as usize) == size {
                let mut chunks: Vec<_> = cells.chunks_mut(65536).enumerate().collect();
                self.workers.for_each_mut(&mut chunks, |(part, chunk)| {
                    for (i, dst) in chunk.iter_mut().enumerate() {
                        *dst = props[r.states.get((*part * 65536 + i) as u64) as usize];
                    }
                });
                break;
            }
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
        if sparse {
            // An unmarked air cell may still be needed to retain an adjacent
            // overhang. Preserve the original walk for these models.
            if overhang {
                for c in &mut cells {
                    if *c == empty::AIR {
                        *c = 0;
                    }
                }
            } else {
                empty::classify(&mut cells, size, &self.workers);
            }
        }
        let now = super::timer();
        let words = n.div_ceil(64);
        let (origin, extent) = projection.unwrap_or((min, size));
        let spans = spans::project(&self.camera, origin, extent, self.width, self.height);
        let bits: Vec<_> = (0..words).map(|_| AtomicU64::new(0)).collect();
        if projection.is_none()
            && !budget.probe(self.width, self.height, |xy| {
                let o = std::array::from_fn(|a| {
                    self.camera.ray_origin_component(a, xy) - min[a] as f64
                });
                // Probes use the same integer sample centers as the full pass.
                trace(&self.camera, o, size, &cells, &witnesses, &bits)
            })
        {
            return None;
        }
        let strips: Vec<_> = (0..spans.len()).step_by(8).collect();
        self.workers.for_each(&strips, |&y0| {
            if budget.exhausted() {
                return;
            }
            let rows = &spans[y0..(y0 + 8).min(spans.len())];
            let left = rows.iter().map(|r| r.start).min().unwrap();
            let right = rows.iter().map(|r| r.end).max().unwrap();
            let mut steps = 0;
            for x0 in (left..right).step_by(64) {
                for (j, span) in rows.iter().enumerate() {
                    let y = (y0 + j) as f64 + 0.5;
                    let end = (x0 + 64).min(span.end);
                    for x in (x0.max(span.start)..end).step_by(4) {
                        let origins: [[f64; 4]; 3] = std::array::from_fn(|a| {
                            std::array::from_fn(|l| {
                                self.camera
                                    .ray_origin_component(a, [f64::from(x + l as u32) + 0.5, y])
                                    - min[a] as f64
                            })
                        });
                        for l in 0..(end - x).min(4) as usize {
                            steps += trace(
                                &self.camera,
                                origins.map(|row| row[l]),
                                size,
                                &cells,
                                &witnesses,
                                &bits,
                            );
                        }
                    }
                    if steps >= 4096 && !budget.charge(std::mem::take(&mut steps)) {
                        return;
                    }
                }
            }
            budget.charge(steps);
        });
        if budget.exhausted() {
            return None;
        }
        let mut bits: Vec<u64> = bits.into_iter().map(AtomicU64::into_inner).collect();
        if self.timing {
            eprintln!(
                "ray walk {:?} size={size:?} regions={}",
                super::ResolveTiming::elapsed(now),
                scene.regions.len()
            );
        }
        // The interior projection skips the entire shell during tracing.
        if projection.is_some() {
            // Only full cubes and air: no exceptional owners or overhangs.
            for y in 0..sy {
                for z in 0..sz {
                    let start = sx * (z + sz * y);
                    let end = start + sx - 1;
                    if y == 0 || y + 1 == sy || z == 0 || z + 1 == sz {
                        bits[start / 64..=end / 64].fill(u64::MAX);
                    } else {
                        for i in [start, end] {
                            bits[i / 64] |= 1 << (i % 64);
                        }
                    }
                }
            }
            return Some(Owners::Grid {
                min,
                size,
                mask: bits,
            });
        }
        // A grazing ray that misses the grid can meet a cell only at an
        // entry boundary. Protrusions can also reach beyond an exit face.
        let entry: [usize; 3] = std::array::from_fn(|a| {
            if self.camera.forward()[a] > 0. {
                0
            } else {
                size[a] - 1
            }
        });
        let marked = |i: usize| bits[i / 64] & (1 << (i % 64)) != 0;
        let mut active = vec![0u64; words];
        let mut chunks: Vec<_> = active.chunks_mut(1024).enumerate().collect();
        self.workers.for_each_mut(&mut chunks, |(part, chunk)| {
            let start = *part * 65536;
            for (j, &flag) in cells[start..cells.len().min(start + chunk.len() * 64)]
                .iter()
                .enumerate()
            {
                let i = start + j;
                if marked(i) {
                    chunk[j / 64] |= 1 << (j % 64);
                    continue;
                }
                let flag = witnesses.flags(flag);
                let x = i % sx;
                let z = i / sx % sz;
                let y = i / (sx * sz);
                let border = x
                    .min(sx - x - 1)
                    .min(y.min(sy - y - 1))
                    .min(z.min(sz - z - 1));
                if (flag & ALWAYS != 0 && thin.possible(&self.camera, i, [x, y, z]))
                    || x == entry[0]
                    || y == entry[1]
                    || z == entry[2]
                    || flag & OVERHANG != 0
                        && (border <= 1
                            || (y - 1..=y + 1).any(|b| {
                                (z - 1..=z + 1)
                                    .any(|c| (x - 1..=x + 1).any(|a| marked(a + sx * (c + sz * b))))
                            }))
                {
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
        Some(Owners::Grid {
            min,
            size,
            mask: active,
        })
    }
}

enum Owners {
    Grid {
        min: [i64; 3],
        size: [usize; 3],
        mask: Vec<u64>,
    },
    Sparse(Box<sparse::Sparse>),
}

impl OwnerFilter for Owners {
    fn model_faces(&self, p: [i64; 3], region: usize, palette: usize, count: usize) -> u64 {
        match self {
            Self::Sparse(s) => s.model_faces(p, region, palette, count),
            _ if self.visible(p, region, palette) => u64::MAX,
            _ => 0,
        }
    }
    fn candidates(&self, p: [i32; 3]) -> Option<[u16; 256]> {
        match self {
            Self::Sparse(s) => s.candidates(p),
            _ => None,
        }
    }
    fn rows(&self, origin: [i32; 3]) -> Option<[u16; 256]> {
        let Self::Grid { min, size, mask } = self else {
            return None;
        };
        let p: [i64; 3] = std::array::from_fn(|a| i64::from(origin[a]) - min[a]);
        if (0..3).any(|a| p[a] < 0 || p[a] + 16 > size[a] as i64) {
            return None;
        }
        let [x, y, z] = p.map(|v| v as usize);
        Some(std::array::from_fn(|row| {
            let i = x + size[0] * (z + row % 16 + size[2] * (y + row / 16));
            row_bits(mask, i)
        }))
    }
    fn faces(&self, p: [i64; 3], region: usize, palette: usize) -> u32 {
        match self {
            Self::Sparse(s) => s.faces(p, region, palette),
            _ => {
                if self.visible(p, region, palette) {
                    u32::MAX
                } else {
                    0
                }
            }
        }
    }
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
                        if row_bits(bits, i) != 0 {
                            return true;
                        }
                    }
                }
                false
            }
        }
    }
}

fn row_bits(mask: &[u64], i: usize) -> u16 {
    let shift = i % 64;
    let first = mask[i / 64] >> shift;
    if shift > 48 {
        (first | mask[i / 64 + 1] << (64 - shift)) as u16
    } else {
        first as u16
    }
}

fn trace(
    camera: &Camera,
    o: [f64; 3],
    size: [usize; 3],
    cells: &[u8],
    witnesses: &Models,
    bits: &[AtomicU64],
) -> u64 {
    let mark = |i: usize| {
        let word = &bits[i >> 6];
        let bit = 1 << (i & 63);
        if word.load(Ordering::Relaxed) & bit == 0 {
            word.fetch_or(bit, Ordering::Relaxed);
        }
    };
    let d = camera.forward();
    let mut near = f64::NEG_INFINITY;
    let mut far = f64::INFINITY;
    let mut entry = 0;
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
        return 1;
    }
    let mut p: [i32; 3] =
        std::array::from_fn(|a| ((o[a] + near * d[a]).floor() as i32).clamp(0, size[a] as i32 - 1));
    let step = d.map(|v| if v > 0. { 1 } else { -1 });
    let delta = d.map(|v| v.abs().recip());
    let mut t: [f64; 3] = std::array::from_fn(|a| (f64::from(p[a] + step[a].max(0)) - o[a]) / d[a]);
    let stride = [1, size[0] * size[2], size[0]];
    let mut i = (0..3).map(|a| p[a] as usize * stride[a]).sum::<usize>();
    let mut blocked = false;
    let mut previous = None;
    let mut steps = 1;
    loop {
        steps += 1;
        if cells[i] >= empty::EMPTY_FOUR {
            empty::advance(cells[i], size, &mut p, &mut t, step, delta);
            i = p[0] as usize + size[0] * (p[2] as usize + size[2] * p[1] as usize);
        }
        mark(i);
        let a = if t[0] < t[1] {
            if t[0] < t[2] { 0 } else { 2 }
        } else if t[1] < t[2] {
            1
        } else {
            2
        };
        let edge = t[a];
        let id = cells[i];
        // A boundary face survives should_cull only across a non-occluding
        // neighbor of a different state. Equal states share the same model code.
        let exposed = (!blocked && previous != Some(id)).then_some(entry);
        if witnesses.covers(id, o, d, p, [near, edge], exposed) {
            break;
        }
        // A full cube may have no entry face. Even cutout leaves can cause
        // should_cull to omit the neighboring cube's face behind a hole.
        let flag = witnesses.flags(id);
        if flag & SOLID != 0 && !blocked && edge - near > 0.002 {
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
                break;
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
        blocked = flag & CULLS_NEIGHBOR != 0;
        previous = Some(id);
        entry = a;
        p[a] += step[a];
        if p[a] as usize >= size[a] {
            break;
        }
        i = i.wrapping_add_signed(step[a] as isize * stride[a] as isize);
        near = edge;
        t[a] += delta[a];
    }
    steps
}

#[test]
fn opaque_entry_walls_can_hide_the_exit_wall() {
    use blockscope_scene::{BlockStateKey, PackedIndices, Region};
    let palette = vec![
        BlockStateKey::simple("minecraft:air"),
        BlockStateKey::simple("minecraft:stone"),
    ];
    let snapshot = MaterialSnapshot::color_only(palette.clone()).unwrap();
    let mut values = Vec::new();
    for y in 0..32 {
        for z in 0..32 {
            for x in 0..32 {
                let p = [x, y, z];
                values.push(u32::from(
                    p.contains(&0) || p.contains(&31) || (x + y + z) % 2 == 0,
                ));
            }
        }
    }
    let scene = Scene::new(
        Default::default(),
        vec![Region {
            name: "walls".into(),
            origin: [0; 3],
            size: [32; 3],
            data_version: 3700,
            palette,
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
        width: 224,
        height: 224,
        padding: 0.,
        supersample: 1,
        threads: 1,
        ..Default::default()
    };
    let renderer = StreamingRenderer::new(&scene, &options, None).unwrap();
    // These cubes have no guaranteed faces. Only quota replay walks them.
    assert!(renderer.visible_owners(&scene, &snapshot).is_none());
    let owners = renderer.select_owners(&scene, &snapshot, true).unwrap();
    assert!(owners.visible([0, 3, 3], 0, 1));
    assert!((2..12).any(|z| !owners.visible([31, 3, z], 0, 1)));
}

#[test]
fn a_packed_page_row_matches_unaligned_cell_queries() {
    // An odd row stride puts each new row at a different bit offset.
    let size = [67, 16, 16];
    let mut mask = vec![0u64; 67 * 16 * 16 / 64];
    for (i, word) in mask.iter_mut().enumerate() {
        *word = 0x25a7_34e9_0bad_feedu64.rotate_left(i as u32);
    }
    let index = Owners::Grid {
        min: [-51, 0, 0],
        size,
        mask,
    };
    let rows = index.rows([0, 0, 0]).unwrap();
    for (j, &row) in rows.iter().enumerate() {
        for x in 0..16 {
            assert_eq!(
                row & (1 << x) != 0,
                index.visible([x, j as i64 / 16, j as i64 % 16], 0, 0)
            );
        }
    }
    assert!(index.rows([16, 0, 0]).is_none());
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
        let bits = [AtomicU64::new(0)];
        trace(
            &camera,
            std::array::from_fn(|a| camera.ray_origin_component(a, [50.5, 50.5])),
            [3; 3],
            &cells,
            &Models::new(),
            &bits,
        );
        bits[0].load(Ordering::Relaxed) & (1 << 4) != 0
    };
    assert!(through(CULLS_NEIGHBOR));
    assert!(!through(0));
}
