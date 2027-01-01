use super::*;

// A masked model is contained in its cell. Shearing along the dominant
// axis can only reach the central 3x3 slots of the 7x7 search window.
#[derive(Default)]
pub(super) struct Masks {
    slots: [Vec<u64>; 9],
}

impl Masks {
    pub(super) fn mark(&mut self, slot: usize, phase: usize, face: usize) {
        let table = &mut self.slots[(slot / 7 - 2) * 3 + slot % 7 - 2];
        if table.is_empty() {
            table.resize(PHASES, 0);
        }
        table[phase] |= 1 << face.min(63);
    }
}

// Number bins in reverse Morton order. Removing the highest remaining
// index joins two adjacent rectangles. Every prefix is a partition, so
// we can spend the same number of bins on every table, one bin at a time.
const fn order(mut phase: usize) -> usize {
    let mut index = 0;
    let mut n = N;
    while n > 1 {
        index = (index << 2) | ((phase & 1) << 1) | ((phase / N) & 1);
        phase >>= 1;
        n >>= 1;
    }
    index
}

const ORDER: [usize; PHASES] = {
    let mut map = [0; PHASES];
    let mut i = 0;
    while i < PHASES {
        map[i] = order(i);
        i += 1;
    }
    map
};

fn fold<const SKIPS: bool>(table: &mut Vec<u64>, bins: usize) {
    if table.is_empty() {
        return;
    }
    if table.len() == PHASES && bins < PHASES {
        let mut packed = [0; PHASES];
        for (&index, &bits) in ORDER.iter().zip(table.iter()) {
            packed[index] = bits;
        }
        table.copy_from_slice(&packed);
    }
    while table.len() > bins.max(N) {
        let bits = table.pop().unwrap();
        let i = table.len();
        let dst = &mut table[i ^ (1 << i.ilog2())];
        // Negative footprint entries encode skips. Any candidate wins
        // over a skip; two skips can only promise the shorter distance.
        *dst = if !SKIPS || (bits | *dst) as i64 >= 0 {
            bits | *dst
        } else {
            (bits as i64).max(*dst as i64) as u64
        };
    }
    // Below a row of storage, retain a dispersed subset of the coarse
    // bins. The remaining bins use the inline union of reachable slots.
    table.truncate(bins);
    table.shrink_to_fit();
}

// Keep the reachable slots inline even when no phase bins fit. The
// low 17 bits cover rows 2..4 and columns 2..4 of the search window.
#[derive(Clone, Copy, Default)]
pub(super) struct Key {
    slots: u32,
    index: u32,
}

impl Key {
    pub(super) fn class(self) -> u16 {
        let v = self.slots;
        1 + ((v & 7) | ((v >> 4) & 56) | ((v >> 8) & 448)) as u16
    }
}

pub(super) struct Bins {
    masks: Vec<Box<[Vec<u64>]>>,
    tables: usize,
    width: usize,
    map: [u16; PHASES],
}

impl Bins {
    pub(super) fn empty(&self) -> bool {
        self.width == 0
    }
    pub(super) fn new() -> Self {
        Self {
            masks: vec![],
            tables: 0,
            width: PHASES,
            map: std::array::from_fn(|i| i as u16),
        }
    }

    #[inline]
    pub(super) fn index(&self, phase: usize) -> usize {
        self.map[phase] as usize
    }

    #[inline]
    pub(super) fn faces(&self, key: Key, slot: usize, bin: usize) -> u64 {
        let slots = u64::from(key.slots) << 16;
        let bit = 1u64 << slot;
        if slots & bit == 0 {
            return 0;
        }
        if bin >= self.width {
            return u64::MAX;
        }
        self.masks[key.index as usize][(slots & (bit - 1)).count_ones() as usize][bin]
    }

    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.tables * self.width * 8
    }

    pub(super) fn insert(
        &mut self,
        masks: Masks,
        footprint: Option<Footprint>,
        footprints: &mut Vec<Footprint>,
    ) -> (Key, u16) {
        let mut slots = 0u32;
        let mut faces: Box<[_]> = masks
            .slots
            .into_iter()
            .enumerate()
            .filter_map(|(i, v)| {
                if v.is_empty() {
                    return None;
                }
                slots |= 1 << (i / 3 * 7 + i % 3);
                Some(v)
            })
            .collect();
        let key = Key {
            slots,
            index: self.masks.len() as u32,
        };
        self.tables += faces.len() + usize::from(footprint.is_some());
        // Include table headers and both growing directories. Even a
        // shape with no projected faces must fit its directory entry.
        let headers = 24 * self.tables
            + 64 * (self.masks.len() + 1)
            + 64 * (footprints.len() + usize::from(footprint.is_some()));
        let available = (4usize << 20).saturating_sub(headers) / 8;
        let width = (available / self.tables.max(1)).min(PHASES);
        if width == 0 || self.width == 0 {
            self.width = 0;
            self.masks = vec![];
            *footprints = vec![];
            return (key, u16::from(footprint.is_some()));
        }
        if width < self.width {
            for m in &mut self.masks {
                for slot in m {
                    fold::<false>(slot, width);
                }
            }
            for f in &mut *footprints {
                fold::<true>(&mut f.offsets, width);
            }
            self.width = width;
            self.map = ORDER.map(|i| {
                let j = i & (width.max(N).next_power_of_two() - 1);
                if j < width.max(N) {
                    j as u16
                } else {
                    (j ^ (1 << j.ilog2())) as u16
                }
            });
        }
        for slot in &mut faces {
            fold::<false>(slot, width);
        }
        self.masks.push(faces);
        let shape = if let Some(mut f) = footprint {
            fold::<true>(&mut f.offsets, width);
            footprints.push(f);
            footprints.len() as u16
        } else {
            0
        };
        (key, shape)
    }
}
