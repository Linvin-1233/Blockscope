use super::*;
use std::hash::{Hash, Hasher};

// Compare the actual projected inputs, borrowing faces instead of copying
// every quad into another palette. Only cutout alpha can remove candidates.
#[derive(PartialEq, Eq, Hash)]
struct Shape<'a> {
    dynamic: bool,
    porous: bool,
    faces: Geometry<'a>,
}

struct Geometry<'a>(&'a [Face<'a>]);
impl Geometry<'_> {
    fn inputs(&self) -> impl Iterator<Item = impl Hash + Eq> {
        self.0.iter().map(|f| {
            let alpha = f.texture.filter(|_| f.cutout).and_then(|s| s.texels);
            (
                f.vertices.map(|p| p.map(f32::to_bits)),
                f.glass,
                alpha.map(|t| (std::ptr::from_ref(t), f.uv.map(|p| p.map(f32::to_bits)))),
            )
        })
    }
}
impl PartialEq for Geometry<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.inputs().eq(other.inputs())
    }
}
impl Eq for Geometry<'_> {}
impl Hash for Geometry<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.len().hash(state);
        for input in self.inputs() {
            input.hash(state);
        }
    }
}

// A cell sheared along the dominant axis reaches only the central 3x3
// slots of the 7x7 search window. Overhangs use the wider offsets alone.
type Tables = [Vec<u64>; 9];
const SLOT: [usize; 49] = {
    let mut map = [9; 49];
    let mut i = 0;
    while i < 9 {
        map[16 + i / 3 * 7 + i % 3] = i;
        i += 1;
    }
    map
};
const BUDGET: usize = 4 << 20;
const HEADER: usize = 2 * size_of::<Tables>() + 3 * size_of::<Footprint>() + 64;

#[derive(Default, Clone, Copy)]
pub(super) struct Key {
    index: u32,
    slots: u16,
    pub(super) waterlogged: bool,
}

#[derive(Default)]
pub(super) struct Masks<'a> {
    bins: Option<&'a Bins>,
    tables: Tables,
    slots: u16,
    pub(super) face: usize,
}
impl Masks<'_> {
    pub(super) fn record(&mut self, slot: usize, phase: usize) {
        let Some(bins) = self.bins else { return };
        let i = SLOT[slot];
        self.slots |= 1 << i;
        let bin = bins.index(phase);
        if bin < bins.width {
            let table = &mut self.tables[i];
            if table.is_empty() {
                *table = vec![0; bins.width];
            }
            table[bin] |= 1 << self.face.min(63);
        }
    }
}

pub(super) struct Bins {
    masks: Vec<Tables>,
    tables: usize,
    width: usize,
    map: [u16; PHASES],
}

impl Bins {
    pub(super) fn new() -> Self {
        Self {
            masks: vec![],
            tables: 0,
            width: PHASES,
            map: std::array::from_fn(|i| i as u16),
        }
    }
    pub(super) fn empty(&self) -> bool {
        self.width == 0
    }
    #[inline]
    pub(super) fn index(&self, phase: usize) -> usize {
        self.map[phase] as usize
    }
    #[inline]
    pub(super) fn faces(&self, key: Key, slot: usize, bin: usize) -> u64 {
        let i = SLOT[slot];
        if bin >= self.width {
            return if key.slots & (1 << i) != 0 {
                u64::MAX
            } else {
                0
            };
        }
        self.masks[key.index as usize]
            .get(i)
            .and_then(|t| t.get(bin))
            .copied()
            .unwrap_or(0)
    }
    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.masks.len() * HEADER + self.width * self.tables * 8
    }
    fn layout(&mut self, shapes: usize, tables: usize) {
        // Reverse Morton order makes each removed index join adjacent
        // rectangles. Below one row, keep a dispersed subset; unmapped
        // phases still have the inline slot union and global offsets.
        self.tables = tables;
        self.width = (BUDGET.saturating_sub(shapes * HEADER) / (8 * tables)).min(PHASES);
        if self.width == PHASES {
            return;
        }
        let n = self.width.max(N);
        self.map = std::array::from_fn(|mut p| {
            let mut i = 0;
            for _ in 0..N.ilog2() {
                i = (i << 2) | ((p & 1) << 1) | ((p / N) & 1);
                p >>= 1;
            }
            i &= n.next_power_of_two() - 1;
            if i >= n {
                i ^= 1 << i.ilog2();
            }
            i as u16
        });
    }
    pub(super) fn pack(&self, values: [u64; PHASES]) -> Vec<u64> {
        if self.width == PHASES {
            return values.to_vec();
        }
        let mut result = vec![i64::MIN as u64; self.width];
        for (i, bits) in values.into_iter().enumerate() {
            if let Some(dst) = result.get_mut(self.index(i)) {
                // Any owner wins over an empty run. Two runs can only
                // promise the shorter skip (stored as a negative number).
                *dst = if (bits | *dst) as i64 >= 0 {
                    bits | *dst
                } else {
                    (bits as i64).max(*dst as i64) as u64
                };
            }
        }
        result
    }
}

// Reserve only slots reached by the projected bounding rectangle. A
// full bin covers the triangle padding (3 * margin + 0.01 / N).
fn table_count(g: &Grid, model: &Model) -> usize {
    if model.dynamic {
        return 9 + usize::from(model.shape != 0);
    }
    let a = g.axis;
    let mut count = 1;
    for j in [(a + 1) % 3, (a + 2) % 3] {
        let mut lo = 0.5f64;
        let mut hi = 0.5f64;
        for f in &model.faces {
            for p in f.vertices {
                let x = f64::from(p[j]) - g.slope[j] * (f64::from(p[a]) - 0.5);
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
        count *= 1 + usize::from(lo <= 1. / N as f64) + usize::from(hi >= 1. - 1. / N as f64);
    }
    count + usize::from(model.shape != 0)
}

pub(super) fn build(g: &mut Grid, extent: f64) {
    let mut ids = HashMap::new();
    let mut unique = vec![];
    for (i, m) in g.models.iter_mut().enumerate().filter(|(_, m)| m.masked) {
        let shape = Shape {
            dynamic: m.dynamic,
            porous: m.shape != 0,
            faces: Geometry(&m.faces),
        };
        m.masks.index = *ids.entry(shape).or_insert_with(|| {
            unique.push(i);
            (unique.len() - 1) as u32
        });
        if unique.len() > BUDGET / HEADER {
            break;
        }
    }
    drop(ids);
    if unique.is_empty() {
        return;
    }
    let tables = unique.iter().map(|&i| table_count(g, &g.models[i])).sum();
    g.bins.layout(unique.len(), tables);
    let workers = Workers::new(if BARE_WASM {
        1
    } else {
        worker_count(g.options.threads, unique.len())
    });
    let offsets = Mutex::new([0; PHASES]);
    let mut models = std::mem::take(&mut g.models);
    let project = |m: &Model| {
        let mut own = [0; PHASES];
        let mut masks = Masks {
            bins: Some(&g.bins),
            ..Default::default()
        };
        masks.project(g, m, &mut own);
        let gap = m.shape != 0 && own.contains(&0);
        // Keep the fixed projection for gap traversal. Mixed rays also
        // reach the water layer, which shares the conservative suffix bit.
        let mut all = own;
        if m.waterlogged && g.single_fraction > 0. {
            masks.face = 63;
            masks.include_cell(g, m.radius, &mut all);
        }
        for (dst, bits) in offsets.lock().unwrap().iter_mut().zip(all) {
            *dst |= bits;
        }
        (masks.tables, masks.slots, gap, own)
    };
    if g.bins.empty() {
        // Without a gap proof keep the original packet and visit its
        // projected rectangle. Never expand one ray to a scene-wide union.
        workers.for_each_mut(&mut models, |m| {
            if m.masked {
                let (_, slots, _, _) = project(m);
                m.masks.slots = slots;
                m.shape = 0;
            }
        });
    } else {
        let entries = workers.map(unique, |index, i| {
            let (tables, slots, gap, own) = project(&models[i]);
            let key = Key {
                index: index as u32,
                slots,
                waterlogged: models[i].waterlogged,
            };
            let footprint = gap
                .then(|| Footprint::new(g, own, extent, key))
                .filter(|f| f.offsets.iter().any(|&v| (v as i64) < 0));
            (tables, slots, footprint)
        });
        let mut keys = Vec::with_capacity(entries.len());
        g.bins.masks.reserve_exact(entries.len());
        for (tables, slots, footprint) in entries {
            let shape = if let Some(f) = footprint {
                g.footprints.push(f);
                g.footprints.len() as u16
            } else {
                0
            };
            keys.push((slots, shape));
            g.bins.masks.push(tables);
        }
        for m in models.iter_mut().filter(|m| m.masked) {
            (m.masks.slots, m.shape) = keys[m.masks.index as usize];
        }
    }
    g.models = models;
    g.offsets = offsets.into_inner().unwrap();
    if g.bins.width < N {
        // A mixed packet has no common footprint. Missing bins use its
        // geometric unit-cell stencil; distant models cannot widen it.
        let mut cell = [0; PHASES];
        Masks::default().include_cell(g, [0.50001; 3], &mut cell);
        for (phase, bits) in cell.into_iter().enumerate() {
            if g.bins.index(phase) >= g.bins.width {
                g.offsets[phase] = bits;
            }
        }
    }
}
