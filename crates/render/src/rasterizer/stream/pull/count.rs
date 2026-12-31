use super::*;
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering::Relaxed},
};

type Page = [AtomicU64; 64];
const GROUP: usize = 4096;
struct Group {
    touched: [AtomicU64; GROUP / 64],
    pages: Box<[OnceLock<Box<Page>>]>,
}

// Charge a sampled owner once even when a magnified model crosses many
// packets. A subpixel footprint can contain only one sample center.
pub(super) struct Seen {
    origin: Pos,
    size: [usize; 3],
    groups: Vec<OnceLock<Box<Group>>>,
    subpixel: bool,
    sparse: Vec<Mutex<HashMap<Pos, Box<Page>>>>,
}

impl Seen {
    #[cfg(test)]
    pub(super) fn index_bytes(&self) -> usize {
        std::mem::size_of_val(&self.groups[..])
            + self
                .groups
                .iter()
                .filter_map(OnceLock::get)
                .map(|g| std::mem::size_of::<Group>() + std::mem::size_of_val(&g.pages[..]))
                .sum::<usize>()
            + std::mem::size_of_val(&self.sparse[..])
    }
    pub(super) fn new(scene: &Scene, subpixel: bool) -> Self {
        let origin = scene.bounds.min.map(|v| v >> 4);
        let size = std::array::from_fn(|j| {
            (((scene.bounds.max_exclusive[j] - 1) >> 4) - origin[j] + 1) as usize
        });
        let n = size.into_iter().fold(1usize, usize::saturating_mul);
        let dense = n <= 1 << 28;
        Self {
            origin,
            size,
            subpixel,
            groups: if dense {
                (0..n.div_ceil(GROUP)).map(|_| OnceLock::new()).collect()
            } else {
                vec![]
            },
            sparse: if dense {
                vec![]
            } else {
                (0..256).map(|_| Mutex::default()).collect()
            },
        }
    }

    #[inline]
    fn first(&self, p: Pos, pages: &mut u64) -> bool {
        let page = p.map(|v| v >> 4);
        let [x, y, z] = std::array::from_fn(|j| (page[j] - self.origin[j]) as usize);
        let i =
            x.wrapping_add(self.size[0].wrapping_mul(z.wrapping_add(self.size[2].wrapping_mul(y))));
        let local = ((p[0] & 15) + 16 * (p[2] & 15) + 256 * (p[1] & 15)) as usize;
        if self.groups.is_empty() {
            let mut bucket = self.sparse[i % 256].lock().unwrap();
            let bits = bucket.entry(page).or_insert_with(|| {
                *pages += 1;
                Box::new(std::array::from_fn(|_| AtomicU64::new(0)))
            });
            return mark(bits.as_ref(), local);
        }
        let group = self.groups[i / GROUP].get_or_init(|| {
            Box::new(Group {
                touched: std::array::from_fn(|_| AtomicU64::new(0)),
                pages: (0..if self.subpixel { 0 } else { GROUP })
                    .map(|_| OnceLock::new())
                    .collect(),
            })
        });
        let i = i % GROUP;
        if mark(&group.touched, i) {
            *pages += 1;
        }
        self.subpixel
            || mark(
                group.pages[i]
                    .get_or_init(|| Box::new(std::array::from_fn(|_| AtomicU64::new(0))))
                    .as_ref(),
                local,
            )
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
            self.lookup(q)
                .is_some_and(|other| other == id || self.models[other].solid)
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
        if !self.seen.first(p, &mut s.mesh.pages) {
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
