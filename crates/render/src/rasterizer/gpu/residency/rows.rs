//! Exact, position-independent models. Intern aligned X runs by their packed
//! source words, so a repeated run never needs decoding a second time.
use super::*;
use blockscope_material::MaterialSnapshot;
use blockscope_mesh::{BlockCatalog, ResolvedBlock};
use std::collections::HashMap;

pub(super) const ROWS: u32 = 5;
const RUN: usize = 256;

// Position-dependent models can share complete tiles once their fluid,
// suppression and overhang links are known. A later page touching the same
// tile gets a private copy, including any halo written by an earlier page.
#[derive(Default)]
pub(super) struct SharedTiles {
    page: Option<[i32; 3]>,
    dirty: Vec<usize>,
    committed: usize,
    offsets: HashMap<u64, usize>,
}

impl SharedTiles {
    pub fn begin(&mut self, p: [i32; 3], data: &mut [u32], bricks: &mut Vec<u32>) {
        let page = p.map(|v| v >> 4);
        if self.page != Some(page) {
            self.finish(data, bricks);
            self.page = Some(page);
        }
    }

    pub fn edit(
        &mut self,
        tile: usize,
        data: &mut [u32],
        bricks: &mut Vec<u32>,
        limit: usize,
    ) -> Option<()> {
        let address = data[tile] as usize;
        if address <= self.committed {
            if data.len() + bricks.len() + 512 > limit {
                return None;
            }
            self.dirty.push(tile);
            data[tile] = bricks.len() as u32 + 1;
            if address == 0 {
                bricks.resize(bricks.len() + 512, 0);
            } else {
                bricks.extend_from_within(address - 1..address - 1 + 512);
            }
        }
        Some(())
    }

    pub fn finish(&mut self, data: &mut [u32], bricks: &mut Vec<u32>) {
        use std::hash::{DefaultHasher, Hash, Hasher};
        for tile in self.dirty.drain(..) {
            let start = data[tile] as usize - 1;
            let words = &bricks[start..start + 512];
            let mut hash = DefaultHasher::new();
            words.hash(&mut hash);
            let key = hash.finish();
            let offset = if let Some(&offset) = self.offsets.get(&key)
                && bricks[offset..offset + 512] == *words
            {
                offset
            } else {
                let offset = self.committed;
                bricks.copy_within(start..start + 512, offset);
                self.committed += 512;
                self.offsets.insert(key, offset);
                offset
            };
            data[tile] = offset as u32 + 1;
        }
        bricks.truncate(self.committed);
    }
}

pub(super) struct Rows<'a> {
    pub scene: &'a Scene,
    pub snapshot: &'a MaterialSnapshot,
}

// Some exports repeat a layer whose end falls inside a packed word. Compare
// each meaningful bit with the bit one layer later, ignoring trailing padding.
pub(super) fn repeated(r: &blockscope_scene::Region) -> bool {
    let [w, h, d] = r.size;
    if r.states.word_pattern().1 == h as usize || r.used_palette().len() == 1 {
        return true;
    }
    let bits = u64::from(w) * u64::from(d) * u64::from(r.states.bits());
    let offset = (bits / 64) as usize;
    let shift = bits % 64;
    let total = bits * (u64::from(h) - 1);
    let mut remaining = total;
    for i in 0..total.div_ceil(64) as usize {
        let mut next = (r.states.word(i + offset) as u64) >> shift;
        if shift > 0 && remaining > 64 - shift {
            next |= (r.states.word(i + offset + 1) as u64) << (64 - shift);
        }
        let mask = u64::MAX >> (64 - remaining.min(64));
        if (next ^ r.states.word(i) as u64) & mask != 0 {
            return false;
        }
        remaining = remaining.saturating_sub(64);
    }
    true
}

impl Rows<'_> {
    pub fn visit(&self, mut visit: impl FnMut(u32, &ResolvedBlock)) -> Option<()> {
        if self.snapshot.has_model_suppression() || self.scene.statistics.blocks.len() > 65536 {
            return None;
        }
        for (i, state) in self.scene.statistics.blocks.keys().enumerate() {
            if state.is_air() {
                continue;
            }
            if blockscope_mesh::is_pure_fluid(state) || blockscope_mesh::needs_water_style(state) {
                return None;
            }
            visit(i as u32, &self.snapshot.resolve(state));
        }
        Some(())
    }

    pub fn append(&self, data: &mut Vec<u32>, words: &[u32], limit: usize) -> Option<()> {
        let scene = self.scene;
        let [width, height, depth] = scene.bounds.size().map(|v| v as usize);
        let stride = width.div_ceil(RUN);
        let mut occupied = scene
            .statistics
            .blocks
            .keys()
            .zip(words)
            .filter(|(s, _)| !s.is_air());
        let (_, &word) = occupied.next()?;
        let extruded = occupied.next().is_none()
            && scene
                .regions
                .iter()
                .all(|r| r.size[1] as usize == height && repeated(r));
        let layers = if extruded { 1 } else { height };
        let len = stride.checked_mul(depth)?.checked_mul(layers)?;
        let start = data.len();
        if len + start + 1 > limit {
            return None;
        }
        data.try_reserve_exact(len + 1).ok()?;
        data[3] = start as u32 - 8;
        data.push(layers as u32);
        data.resize(start + 1 + len, 0);
        let dir = start + 1;
        if extruded {
            // Union disjoint box footprints, including runs split across regions.
            let mut masks = HashMap::<usize, [u64; RUN / 64]>::new();
            let full = data.len() as u32 - 8;
            if data.len() + RUN > limit {
                return None;
            }
            data.extend([word; RUN]);
            for r in &scene.regions {
                let x = (r.origin[0] - scene.bounds.min[0]) as usize;
                let z = (r.origin[2] - scene.bounds.min[2]) as usize;
                let end = x + r.size[0] as usize;
                let solid = r.used_palette().all(|(_, s)| !s.is_air());
                for row in z..z + r.size[2] as usize {
                    let mut at = x;
                    while at < end {
                        let index = dir + row * stride + at / RUN;
                        let n = (RUN - at % RUN).min(end - at);
                        if n == RUN && solid {
                            data[index] = full;
                        } else {
                            if masks.len() >= 1 << 20 {
                                return None;
                            }
                            let mask = masks.entry(index).or_default();
                            for bit in at % RUN..at % RUN + n {
                                let cell = (row - z) * r.size[0] as usize + at - x + bit - at % RUN;
                                if solid || !r.palette[r.states.get(cell as u64) as usize].is_air()
                                {
                                    mask[bit / 64] |= 1 << (bit % 64);
                                }
                            }
                        }
                        at += n;
                    }
                }
            }
            let mut unique = HashMap::new();
            for (index, mask) in masks {
                if data.len() + RUN > limit {
                    return None;
                }
                data[index] = *unique.entry(mask).or_insert_with(|| {
                    let at = data.len() as u32 - 8;
                    data.extend((0..RUN).map(|bit| {
                        if mask[bit / 64] >> (bit % 64) & 1 != 0 {
                            word
                        } else {
                            0
                        }
                    }));
                    at
                });
            }
            return Some(());
        }
        let ids: BTreeMap<_, _> = scene.statistics.blocks.keys().zip(words).collect();
        for r in &scene.regions {
            let [x, y, z]: [usize; 3] =
                std::array::from_fn(|i| (r.origin[i] - scene.bounds.min[i]) as usize);
            let [w, h, d] = r.size.map(|v| v as usize);
            let palette: Vec<_> = r
                .palette
                .iter()
                .map(|s| ids.get(s).copied().copied().unwrap_or(0))
                .collect();
            let (pattern, _) = r.states.word_pattern();
            let count = RUN * r.states.bits() as usize / 64;
            if !x.is_multiple_of(RUN)
                || !w.is_multiple_of(RUN)
                || !pattern.len().is_multiple_of(count)
            {
                // A boundary run may already contain cells from an adjacent
                // region. Merge only this region's interval before interning.
                let mut unique = HashMap::new();
                for j in 0..h {
                    for k in 0..d {
                        let row = dir + stride * ((j + y) * depth + k + z);
                        for i in x / RUN..(x + w).div_ceil(RUN) {
                            let mut run = [0; RUN];
                            let old = data[row + i] as usize;
                            if old != 0 {
                                run.copy_from_slice(&data[old + 8..old + 8 + RUN]);
                            }
                            for p in x.max(i * RUN)..(x + w).min((i + 1) * RUN) {
                                let cell = (j * d + k) * w + p - x;
                                run[p % RUN] = palette[r.states.get(cell as u64) as usize];
                            }
                            let address = if let Some(&a) = unique.get(&run) {
                                a
                            } else {
                                if data.len() + RUN > limit {
                                    return None;
                                }
                                let a = data.len() as u32 - 8;
                                data.extend(run);
                                unique.insert(run, a);
                                a
                            };
                            data[row + i] = address;
                        }
                    }
                }
                continue;
            }
            let mut cache = HashMap::new();
            for j in 0..h {
                for k in 0..d {
                    let row = dir + stride * ((j + y) * depth + k + z) + x / RUN;
                    for i in 0..w / RUN {
                        let first = ((j * d + k) * w + i * RUN) as u64;
                        let at = ((first as usize / RUN) * count) % pattern.len();
                        let key = &pattern[at..at + count];
                        let address = if let Some(&a) = cache.get(key) {
                            a
                        } else {
                            if data.len() + RUN > limit || cache.len() >= 1 << 18 {
                                return None;
                            }
                            let address = data.len() as u32 - 8;
                            data.extend(
                                (0..RUN).map(|p| palette[r.states.get(first + p as u64) as usize]),
                            );
                            cache.insert(key, address);
                            address
                        };
                        data[row + i] = address;
                    }
                }
            }
        }
        Some(())
    }
}
