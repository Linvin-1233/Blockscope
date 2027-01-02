use super::*;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

type Page = [AtomicU64; 64];
type Entry = (Pos, Arc<Page>);
type Shard = Mutex<HashMap<Pos, Arc<Page>>>;
const SHARDS: usize = 256;

// Workers share the same owner bits. Hold recent pages across packets
// so only cache misses take a directory lock.
pub(super) struct Seen {
    pages: Box<[Shard; SHARDS]>,
}

pub(super) struct Cache(Box<[Option<Entry>; SHARDS]>);

impl Default for Cache {
    fn default() -> Self {
        Self(Box::new(std::array::from_fn(|_| None)))
    }
}

impl Seen {
    #[cfg(test)]
    pub(super) fn index_bytes(&self) -> usize {
        std::mem::size_of_val(&self.pages[..])
            + self
                .pages
                .iter()
                .map(|shard| {
                    let map = shard.lock().unwrap();
                    map.capacity() * std::mem::size_of::<Entry>()
                        + map.len() * std::mem::size_of::<Page>()
                })
                .sum::<usize>()
    }
    pub(super) fn new() -> Self {
        Self {
            pages: Box::new(std::array::from_fn(|_| Mutex::default())),
        }
    }

    #[inline]
    fn first(&self, p: Pos, cache: &mut Cache, pages: &mut u64) -> bool {
        let page @ [x, y, z] = p.map(|v| v >> 4);
        let i = (x ^ y.wrapping_mul(73) ^ z.wrapping_mul(151)) as usize % SHARDS;
        let local = ((p[0] & 15) + 16 * (p[2] & 15) + 256 * (p[1] & 15)) as usize;
        let slot = &mut cache.0[i];
        if let Some((tag, bits)) = slot
            && *tag == page
        {
            return mark(bits.as_ref(), local);
        }
        let (_, bits) = slot.insert((page, self.load(i, page, pages)));
        mark(bits.as_ref(), local)
    }

    // Keep locking, allocation and table growth out of the per-hit loop.
    #[inline(never)]
    fn load(&self, i: usize, page: Pos, pages: &mut u64) -> Arc<Page> {
        let mut shard = self.pages[i].lock().unwrap();
        let bits = shard.entry(page).or_insert_with(|| {
            *pages += 1;
            Arc::new(std::array::from_fn(|_| AtomicU64::new(0)))
        });
        Arc::clone(bits)
    }
}

fn mark(bits: &[AtomicU64], i: usize) -> bool {
    let word = &bits[i >> 6];
    let mask = 1 << (i & 63);
    word.load(Relaxed) & mask == 0 && word.fetch_or(mask, Relaxed) & mask == 0
}

impl Grid<'_> {
    // Inventory is independent of which samples and faces survived culling.
    pub(super) fn inventory(&self, mesh: &mut MeshStatistics) {
        let unknown =
            |state: &BlockStateKey| !state.is_air() && !self.models[self.ids[state]].known;
        let scene = self.scene;
        mesh.blocks_rendered = scene.statistics.non_air;
        mesh.unknown_blocks = scene
            .statistics
            .blocks
            .iter()
            .filter(|(s, _)| unknown(s))
            .map(|(_, n)| *n)
            .sum();
        if let Some(address) = &self.address {
            for (i, r) in scene.regions.iter().enumerate() {
                let first = r.used_palette().next().unwrap().1;
                let homogeneous = r
                    .used_palette()
                    .all(|(_, s)| first.is_air() == s.is_air() && unknown(first) == unknown(s));
                let mut subtract = |state: &BlockStateKey, n: u64| {
                    if !state.is_air() {
                        mesh.blocks_rendered -= n;
                        if unknown(state) {
                            mesh.unknown_blocks -= n;
                        }
                    }
                };
                address.overwritten(self, i, |lo, hi| {
                    if homogeneous {
                        let n = (0..3).map(|j| hi[j].abs_diff(lo[j])).product();
                        subtract(first, n);
                    } else if lo == r.origin && hi == r.max_exclusive().unwrap() {
                        let stats = blockscope_scene::BlockStatistics::from_regions(
                            std::slice::from_ref(r),
                        )
                        .expect("validated region");
                        for (state, n) in stats.blocks {
                            subtract(&state, n);
                        }
                    } else {
                        for y in lo[1]..hi[1] {
                            for z in lo[2]..hi[2] {
                                for x in lo[0]..hi[0] {
                                    let slot =
                                        blockscope_mesh::region_palette_id(r, [x, y, z]).unwrap();
                                    subtract(&r.palette[slot as usize], 1);
                                }
                            }
                        }
                    }
                });
            }
        }
    }
    pub(super) fn culled(&self, p: Pos, id: usize, face: &Face) -> bool {
        self.hidden(p, id, face.cull)
    }

    fn hidden(&self, p: Pos, id: usize, cull: Option<blockscope_mesh::FaceDirection>) -> bool {
        cull.is_some_and(|cull| {
            let q = std::array::from_fn(|j| p[j] + cull.offset()[j]);
            self.lookup(q).is_some_and(|other| {
                self.models[other].solid || (other == id && self.models[id].culls_same_state)
            })
        })
    }

    pub(super) fn count(
        &self,
        p: Pos,
        id: usize,
        faces: &[Face],
        dynamic: [u64; 3],
        s: &mut Stats,
    ) {
        if !self.seen.first(p, &mut s.cache, &mut s.mesh.pages) {
            return;
        }
        if self.models[id].dynamic {
            for (total, n) in s.backfaces.iter_mut().zip(dynamic) {
                *total += n;
            }
        } else {
            for &(cull, layer) in &self.models[id].backfaces {
                s.backfaces[layer.index()] += u64::from(!self.hidden(p, id, cull));
            }
        }
        for f in faces {
            if self.culled(p, id, f) {
                continue;
            }
            s.mesh.quads += 1;
            s.mesh.vertices += 4;
            s.textured += u64::from(f.texture.is_some());
            if f.glass {
                s.mesh.translucent_quads += 1;
            } else if f.cutout {
                s.mesh.cutout_quads += 1;
            } else {
                s.mesh.opaque_quads += 1;
            }
        }
    }
}

// Both traversal and full page projection have resolved later air by now.
pub(super) fn finish(mesh: &mut MeshStatistics, progress: Option<PageProgress<'_>>, total: u64) {
    mesh.blocks_visited = mesh.blocks_rendered;
    if let Some(report) = progress {
        report(total, total);
    }
}
