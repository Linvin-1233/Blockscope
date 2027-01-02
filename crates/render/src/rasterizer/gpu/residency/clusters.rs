//! Capture fixed-pose opaque geometry during the report pass. The GPU uses
//! the page builder's exact floats. Only identical runs can share storage.
use super::super::instance::page_offset;
use blockscope_entity_mesh::EntityQuad;
use blockscope_mesh::{RenderLayer, encode_uv};
use blockscope_parallel::Workers;
use std::collections::BTreeMap;
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

// Four positions, normal, UVs, tint and flags. Placement and order belong to
// the leaf. The page builder uses [3; 4] AO throughout the supplement.
const GEOMETRY: usize = 15;
const MATERIAL: usize = 6;
const SHARDS: usize = 256;
const RUN: usize = 9;
const LEAF_WORDS: usize = 14;
const BRANCH_WORDS: usize = 8;
const MAX_CAPTURE_BYTES: usize = 512 << 20;

// Sign text often uses the same quads for different glyphs. Intern their
// coordinates and colors independently, without rounding or fitting glyphs.
#[derive(Default)]
struct Pool {
    geometry: Dictionary<GEOMETRY>,
    materials: Dictionary<MATERIAL>,
}

#[derive(Default)]
struct Dictionary<const N: usize> {
    entries: Vec<[u32; N]>,
    slots: Vec<u32>,
}

impl<const N: usize> Dictionary<N> {
    fn insert(&mut self, values: &[[u32; N]], slot: usize, bytes: &mut usize) -> u32 {
        if self.slots.is_empty() {
            self.slots.resize(4096, u32::MAX);
        }
        let cached = self.slots[slot] as usize;
        if cached < self.entries.len()
            && self.entries.get(cached..cached + values.len()) == Some(values)
        {
            return cached as u32;
        }
        let start = self.entries.len() as u32;
        self.slots[slot] = start;
        self.entries.extend_from_slice(values);
        *bytes += size_of_val(values);
        start
    }
}

// Shard by geometry, not by worker. A direct-map collision only loses
// sharing: compare the full slice including normal, UVs, tint and flags.
pub(crate) struct Capture {
    pools: Vec<Mutex<Pool>>,
    bytes: AtomicUsize,
    split_normals: bool,
}

impl Capture {
    pub(crate) fn new(split_normals: bool) -> Self {
        Self {
            pools: (0..SHARDS).map(|_| Mutex::default()).collect(),
            bytes: AtomicUsize::new(0),
            split_normals,
        }
    }

    pub(crate) fn push(&self, batch: &mut Batch, origin: [i32; 3], q: &EntityQuad) -> bool {
        if q.layer == RenderLayer::Translucent {
            return false;
        }
        let local = |v: [f64; 3]| -> [f32; 3] {
            std::array::from_fn(|a| (v[a] - f64::from(origin[a])) as f32)
        };
        let first = local(q.positions[0]);
        let normal = q.normal.map(|n| (n as f32).to_bits());
        let n = batch.current.count as usize;
        // Keep nine-face glyphs together. For entity models keep the six
        // faces of a box in phase, even after an unrelated item or overlay.
        let flags =
            u32::from(q.texture) | (q.layer.index() as u32) << 16 | u32::from(q.shade) << 20;
        let (split, gap) = if self.split_normals {
            (n == RUN || batch.geometry[0][12..15] != normal, 0.5)
        } else {
            (n == 6 || batch.materials[0][5] != flags, 1.)
        };
        if n != 0
            && (split
                || (0..3).any(|a| {
                    first[a] < batch.current.low[a] - gap || first[a] > batch.current.high[a] + gap
                }))
            && !self.flush(batch)
        {
            return false;
        }
        let leaf = &mut batch.current;
        if leaf.count == 0 {
            leaf.low = first;
            leaf.high = first;
            // Sign runs share one exact normal. A negative dot product
            // requires at least one component opposing the ray. Mixed
            // runs keep all directions; the triangle test is authoritative.
            leaf.facing = if self.split_normals {
                let mut mask = 0;
                for (axis, bits) in normal.into_iter().enumerate() {
                    let n = f32::from_bits(bits);
                    if n != 0. {
                        mask |= 1 << (2 * axis + usize::from(n < 0.));
                    }
                }
                mask
            } else {
                63
            };
        }
        let index = leaf.count as usize;
        let face = &mut batch.geometry[index];
        leaf.count += 1;
        for (i, p) in q.positions.into_iter().enumerate() {
            let v = if i == 0 { first } else { local(p) };
            for (a, value) in v.into_iter().enumerate() {
                leaf.low[a] = leaf.low[a].min(value);
                leaf.high[a] = leaf.high[a].max(value);
                face[i * 3 + a] = value.to_bits();
            }
        }
        face[12..15].copy_from_slice(&normal);
        // An outlined glyph repeats the four UVs for all eight offsets and
        // the foreground. Compare the source values, never tint or placement.
        if self.split_normals && index != 0 && batch.first_uv == q.uv {
            batch.materials[index] = batch.materials[0];
        } else {
            if self.split_normals && index == 0 {
                batch.first_uv = q.uv;
            }
            for (word, uv) in batch.materials[index][..4].iter_mut().zip(q.uv) {
                let [u, v] = encode_uv(uv);
                *word = u as u16 as u32 | ((v as u16 as u32) << 16);
            }
        }
        batch.materials[index][4] = u32::from_le_bytes(q.color);
        batch.materials[index][5] = flags;
        true
    }

    fn flush(&self, batch: &mut Batch) -> bool {
        let leaf = &mut batch.current;
        if leaf.count == 0 {
            return true;
        }
        let n = leaf.count as usize;
        let mut hash = u32::from(leaf.count);
        // Opposing signs can share a first edge, as can successive lines
        // with different spacing. Include the normal and the final corner.
        for &word in batch.geometry[0][..6]
            .iter()
            .chain(&batch.geometry[0][12..])
            .chain(&batch.geometry[n - 1][6..9])
        {
            hash = hash
                .rotate_left(5)
                .wrapping_add(word)
                .wrapping_mul(0x9e3779b1);
        }
        let index = (hash >> 24) as usize;
        let slot = ((hash >> 12) & 4095) as usize;
        let mut pool = self.pools[index].lock().unwrap();
        leaf.shard = index as u16;
        let mut bytes = 4 * (LEAF_WORDS + BRANCH_WORDS);
        let material = batch.materials[0];
        let key = (material[0].rotate_left(7) ^ material[5] ^ material[4]).wrapping_mul(0x9e3779b1);
        leaf.start = pool.geometry.insert(&batch.geometry[..n], slot, &mut bytes);
        leaf.material =
            pool.materials
                .insert(&batch.materials[..n], (key >> 20) as usize, &mut bytes);
        drop(pool);
        if self.bytes.fetch_add(bytes, Ordering::Relaxed) + bytes > MAX_CAPTURE_BYTES {
            return false;
        }
        batch.leaves.push(std::mem::take(leaf));
        true
    }
}

#[derive(Default)]
struct Leaf {
    low: [f32; 3],
    high: [f32; 3],
    start: u32,
    material: u32,
    order: u32,
    shard: u16,
    count: u8,
    facing: u8,
}

#[derive(Default)]
pub(crate) struct Batch {
    geometry: [[u32; GEOMETRY]; RUN],
    materials: [[u32; MATERIAL]; RUN],
    first_uv: [[f32; 2]; 4],
    current: Leaf,
    leaves: Vec<Leaf>,
}

#[derive(Default)]
pub(crate) struct Clusters {
    pages: BTreeMap<[i32; 3], Vec<Leaf>>,
    pools: Vec<Pool>,
    words: usize,
}

impl Clusters {
    pub(crate) fn candidate(scene: &blockscope_scene::Scene) -> bool {
        let n = scene.statistics.entities + scene.statistics.block_entities;
        n >= 8192
            && scene.statistics.entities < 1_000_000
            && scene
                .bounds
                .size()
                .iter()
                .map(|n| n + 2)
                .try_fold(1u64, u64::checked_mul)
                .is_some_and(|cells| cells <= 1 << 24)
    }

    pub(crate) fn merge(&mut self, origin: [i32; 3], mut batch: Batch, capture: &Capture) -> bool {
        if !capture.flush(&mut batch) {
            return false;
        }
        let page = self.pages.entry(origin).or_default();
        page.append(&mut batch.leaves);
        true
    }

    pub(crate) fn complete(&mut self, quads: u64, capture: Capture) -> bool {
        self.words = capture.bytes.into_inner() / 4;
        if quads < 65536 {
            return false;
        }
        self.pools = capture
            .pools
            .into_iter()
            .map(|p| p.into_inner().unwrap())
            .collect();
        true
    }

    pub(super) fn append(
        self,
        data: &mut Vec<u32>,
        header: usize,
        origin: [i32; 3],
        threads: u32,
        limit: u64,
        tiled: bool,
    ) -> bool {
        let words = self.words - BRANCH_WORDS;
        let addresses = if tiled {
            self.pages.values().map(Vec::len).sum()
        } else {
            0
        };
        if (data.len() + words) as u64 * 4 > limit
            || (data.try_reserve_exact(words + addresses).is_err()
                && (addresses == 0 || data.try_reserve_exact(words).is_err()))
        {
            return false;
        }
        let mut starts = [[0; 2]; SHARDS];
        let end = data.len() + words;
        for (base, pool) in starts.iter_mut().zip(self.pools) {
            base[0] = (data.len() - 8) as u32;
            data.extend_from_slice(pool.geometry.entries.as_flattened());
            base[1] = (data.len() - 8) as u32;
            data.extend_from_slice(pool.materials.entries.as_flattened());
        }
        let root = data.len();
        data.resize(end, 0);
        let mut order = 0;
        let mut pages = Vec::with_capacity(self.pages.len());
        // PageIndex uses lexicographic origin order. Assign the tie breaker
        // before any spatial partition and regardless of pool insertion order.
        for (page, mut leaves) in self.pages {
            for leaf in &mut leaves {
                leaf.order = order;
                order += u32::from(leaf.count);
            }
            pages.push(Page {
                offset: page_offset(page, origin),
                leaves,
            });
        }
        let workers = Workers::new(blockscope_scene::worker_count(threads, pages.len()));
        write_pages(&mut pages, &mut data[root..], root - 8, &starts, &workers);
        data[header + 45] = (root - 8) as u32;
        data[header + 46] = (end - 8) as u32;
        data[header + 47] = data[header + 46];
        data[header + 61] = 1;
        true
    }
}

// The tree remains intact for overloaded tiles and close-ups. The projection
// pass needs just one extra word per leaf, in the same spatial order.
pub(super) fn append_addresses(data: &mut Vec<u32>, header: usize, limit: u64) {
    let mut node = data[header + 45] as usize + 8;
    let end = data.len();
    let count = (end - node + BRANCH_WORDS) / (LEAF_WORDS + BRANCH_WORDS);
    if (end + count) as u64 * 4 > limit || data.try_reserve_exact(count).is_err() {
        return;
    }
    while node < end {
        if data[node + 7] & 255 == 0 {
            node += BRANCH_WORDS;
        } else {
            data.push((node - 8) as u32);
            node += LEAF_WORDS;
        }
    }
    data[header + 61] = count as u32;
}

struct Page {
    offset: [f32; 3],
    leaves: Vec<Leaf>,
}

// A full binary tree for n runs has n-1 branches. This fixes both output
// slices and absolute skip addresses before the children run concurrently.
fn write_pages(
    pages: &mut [Page],
    out: &mut [u32],
    base: usize,
    starts: &[[u32; 2]; SHARDS],
    workers: &Workers,
) {
    if let [page] = pages {
        for leaf in &mut page.leaves {
            let [geometry, material] = starts[leaf.shard as usize];
            leaf.start = geometry + leaf.start * GEOMETRY as u32;
            leaf.material = material + leaf.material * MATERIAL as u32;
            for (a, &value) in page.offset.iter().enumerate() {
                leaf.low[a] += value;
                leaf.high[a] += value;
            }
        }
        write_tree(&mut page.leaves, out, base, page.offset);
        return;
    }
    let mut lo = pages[0].offset;
    let mut hi = lo;
    for p in &pages[1..] {
        for a in 0..3 {
            lo[a] = lo[a].min(p.offset[a]);
            hi[a] = hi[a].max(p.offset[a]);
        }
    }
    let axis = longest(lo, hi);
    let mid = pages.len() / 2;
    pages.select_nth_unstable_by(mid, |a, b| a.offset[axis].total_cmp(&b.offset[axis]));
    let (a, b) = pages.split_at_mut(mid);
    let (head, body) = out.split_at_mut(BRANCH_WORDS);
    let (x, y) = body.split_at_mut(tree_words(a.iter().map(|p| p.leaves.len()).sum()));
    let left = base + BRANCH_WORDS;
    let right = left + x.len();
    workers.join(
        || write_pages(a, x, left, starts, workers),
        || write_pages(b, y, right, starts, workers),
    );
    for i in 0..3 {
        head[i] = f32::from_bits(x[i]).min(f32::from_bits(y[i])).to_bits();
        head[3 + i] = f32::from_bits(x[3 + i])
            .max(f32::from_bits(y[3 + i]))
            .to_bits();
    }
    head[6] = y[6];
    head[7] = (x[7] | y[7]) & !255;
}

fn longest(lo: [f32; 3], hi: [f32; 3]) -> usize {
    (0..3)
        .max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b])))
        .unwrap()
}

fn tree_words(n: usize) -> usize {
    (LEAF_WORDS + BRANCH_WORDS) * n - BRANCH_WORDS
}

fn write_tree(leaves: &mut [Leaf], out: &mut [u32], base: usize, offset: [f32; 3]) {
    let n = leaves.len();
    let mut lo = leaves[0].low;
    let mut hi = leaves[0].high;
    for v in &leaves[1..] {
        for a in 0..3 {
            lo[a] = lo[a].min(v.low[a]);
            hi[a] = hi[a].max(v.high[a]);
        }
    }
    out[..3].copy_from_slice(&lo.map(f32::to_bits));
    out[3..6].copy_from_slice(&hi.map(f32::to_bits));
    out[6] = (base + out.len()) as u32;
    if n == 1 {
        let v = &leaves[0];
        out[7] = u32::from(v.count) | (u32::from(v.facing) << 8);
        out[8..11].copy_from_slice(&offset.map(f32::to_bits));
        out[11] = v.start;
        out[12] = v.order;
        out[13] = v.material;
        return;
    }
    let axis = longest(lo, hi);
    let pivot = lo[axis] + hi[axis];
    let center = |v: &Leaf| v.low[axis] + v.high[axis];
    let mut mid = 0;
    for i in 0..n {
        if center(&leaves[i]) < pivot {
            leaves.swap(i, mid);
            mid += 1;
        }
    }
    if mid.min(n - mid) * 4 < n {
        mid = n / 2;
        leaves.select_nth_unstable_by(mid, |a, b| center(a).total_cmp(&center(b)));
    }
    let (a, b) = leaves.split_at_mut(mid);
    let (x, y) = out[BRANCH_WORDS..].split_at_mut(tree_words(mid));
    write_tree(a, x, base + BRANCH_WORDS, offset);
    write_tree(b, y, base + BRANCH_WORDS + x.len(), offset);
    out[7] = (x[7] | y[7]) & !255;
}
