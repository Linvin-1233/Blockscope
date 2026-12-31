use super::*;
use std::collections::BTreeSet;

// Compress world coordinates at region boundaries. Fixed caps bound both
// the coordinate cache and its Cartesian product; uncached queries always
// have the bounded RegionIndex available.
pub(super) struct Address {
    direct: bool,
    min: Pos,
    axes: [Vec<usize>; 3],
    cuts: [Vec<i64>; 3],
    strides: [usize; 3],
    slots: Vec<[u32; 2]>,
    palettes: Vec<Vec<usize>>,
}
impl Address {
    pub(super) fn new(g: &Grid) -> Option<Self> {
        let scene = g.scene;
        let min = scene.bounds.min;
        let mut cuts: [BTreeSet<i64>; 3] = Default::default();
        for r in &scene.regions {
            for j in 0..3 {
                if cuts[j].len() < 65536 {
                    cuts[j].insert(r.origin[j]);
                    cuts[j].insert(r.origin[j] + i64::from(r.size[j]));
                }
            }
        }
        for (j, c) in cuts.iter_mut().enumerate() {
            c.insert(min[j]);
            c.insert(scene.bounds.max_exclusive[j]);
        }
        let mut cuts = cuts.map(|c| c.into_iter().collect::<Vec<_>>());
        // Coarsen only the longest axis. A partial intersection will check
        // its owner at query time, without invalidating unrelated entries.
        while cuts.iter().map(|c| (c.len() - 1) as u64).product::<u64>() > 1 << 22 {
            let row = cuts.iter_mut().max_by_key(|c| c.len()).unwrap();
            let last = *row.last()?;
            *row = row.iter().step_by(2).copied().collect();
            if row.last() != Some(&last) {
                row.push(last);
            }
        }
        let mut slots = 1usize;
        let mut axes: [Vec<usize>; 3] = Default::default();
        let mut strides = [0; 3];
        for j in 0..3 {
            let n = scene.bounds.max_exclusive[j] - min[j];
            strides[j] = slots;
            if n <= 1 << 20 {
                axes[j].resize(n as usize, 0);
                for (i, pair) in cuts[j].windows(2).enumerate() {
                    axes[j][(pair[0] - min[j]) as usize..(pair[1] - min[j]) as usize]
                        .fill(i * slots);
                }
            }
            slots = slots.checked_mul(cuts[j].len() - 1)?;
        }
        let mut addr = Self {
            direct: axes.iter().all(|a| !a.is_empty()),
            min,
            axes,
            strides,
            cuts,
            slots: vec![[u32::MAX; 2]; slots],
            palettes: vec![],
        };
        let mut ids = HashMap::new();
        let mut entries = 0;
        for (i, r) in scene.regions.iter().enumerate() {
            let pal = ids.entry(&r.palette).or_insert_with(|| {
                if entries + r.palette.len() > 1 << 20 {
                    return u32::MAX as usize;
                }
                entries += r.palette.len();
                addr.palettes.push(
                    r.palette
                        .iter()
                        .map(|s| g.ids.get(s).copied().unwrap_or(0))
                        .collect(),
                );
                addr.palettes.len() - 1
            });
            let [xs, ys, zs] = addr.ranges(r);
            addr.direct &=
                [xs.clone(), ys.clone(), zs.clone()]
                    .iter()
                    .enumerate()
                    .all(|(j, range)| {
                        addr.cuts[j][range.start] == r.origin[j]
                            && addr.cuts[j][range.end] == r.origin[j] + i64::from(r.size[j])
                    });
            for z in zs {
                for y in ys.clone() {
                    for x in xs.clone() {
                        addr.slots[x + addr.strides[1] * y + addr.strides[2] * z] =
                            [i as u32, *pal as u32];
                    }
                }
            }
        }
        Some(addr)
    }
    fn ranges(&self, r: &blockscope_scene::Region) -> [std::ops::Range<usize>; 3] {
        [0, 1, 2].map(|a| {
            let lo = self.cuts[a].partition_point(|&v| v <= r.origin[a]) - 1;
            let hi = self.cuts[a].partition_point(|&v| v < r.origin[a] + i64::from(r.size[a]));
            lo..hi
        })
    }

    // Each address box has one last writer. Only a coarsened box can
    // straddle that writer's edge and require a finer ownership query.
    pub(super) fn overwritten(&self, g: &Grid, id: usize, mut visit: impl FnMut(Pos, Pos)) {
        let r = &g.scene.regions[id];
        let end = r.max_exclusive().unwrap();
        let [xs, ys, zs] = self.ranges(r);
        for z in zs {
            for y in ys.clone() {
                for x in xs.clone() {
                    let owner =
                        self.slots[x + self.strides[1] * y + self.strides[2] * z][0] as usize;
                    if owner == id {
                        continue;
                    }
                    let at = [x, y, z];
                    let lo: Pos = std::array::from_fn(|j| self.cuts[j][at[j]].max(r.origin[j]));
                    let hi: Pos = std::array::from_fn(|j| self.cuts[j][at[j] + 1].min(end[j]));
                    let other = &g.scene.regions[owner];
                    let high = other.max_exclusive().unwrap();
                    if (0..3).all(|j| other.origin[j] <= lo[j] && high[j] >= hi[j]) {
                        visit(lo, hi);
                    } else {
                        Self::covered(g, id, lo, hi, &mut visit);
                    }
                }
            }
        }
    }
    // Split only at actual writer boundaries. Each removed piece is
    // disjoint, even when several later regions cover the same cells.
    fn covered(g: &Grid, id: usize, lo: Pos, hi: Pos, visit: &mut impl FnMut(Pos, Pos)) {
        let mut pending = vec![(lo, hi)];
        while let Some((mut lo, mut hi)) = pending.pop() {
            let mut owner = id;
            g.index.visit_box(lo, hi, |i| owner = owner.max(i));
            if owner == id {
                continue;
            }
            let r = &g.scene.regions[owner];
            let end = r.max_exclusive().unwrap();
            for j in 0..3 {
                if lo[j] < r.origin[j] {
                    let mut edge = hi;
                    edge[j] = r.origin[j];
                    pending.push((lo, edge));
                    lo[j] = r.origin[j];
                }
                if hi[j] > end[j] {
                    let mut edge = lo;
                    edge[j] = end[j];
                    pending.push((edge, hi));
                    hi[j] = end[j];
                }
            }
            visit(lo, hi);
        }
    }
    #[inline]
    pub(super) fn get(&self, g: &Grid, p: Pos) -> Option<usize> {
        let [id, slot, pal] = self.cell(g, p)?;
        if pal == u32::MAX {
            return Some(g.ids[&g.scene.regions[id as usize].palette[slot as usize]]);
        }
        Some(self.palettes[pal as usize][slot as usize])
    }

    #[inline]
    pub(super) fn cell(&self, g: &Grid, p: Pos) -> Option<[u32; 3]> {
        // Exact cuts make the address lookup itself a containment proof.
        if self.direct {
            let [x, y, z] = std::array::from_fn(|j| (p[j] - self.min[j]) as usize);
            let index = self.axes[0].get(x)? + self.axes[1].get(y)? + self.axes[2].get(z)?;
            let [id, pal] = self.slots[index];
            let r = g.scene.regions.get(id as usize)?;
            let [x, y, z] = std::array::from_fn(|j| (p[j] - r.origin[j]) as u64);
            let slot = r
                .states
                .get(x + u64::from(r.size[0]) * (z + u64::from(r.size[2]) * y));
            return Some([id, slot, pal]);
        }
        let mut index = 0;
        for (j, &v) in p.iter().enumerate() {
            index += if self.axes[j].is_empty() {
                if v < self.min[j] || v >= g.scene.bounds.max_exclusive[j] {
                    return None;
                }
                (self.cuts[j].partition_point(|&a| a <= v) - 1) * self.strides[j]
            } else {
                *self.axes[j].get((v - self.min[j]) as usize)?
            };
        }
        let [id, pal] = self.slots[index];
        if id == u32::MAX {
            return None;
        }
        let r = &g.scene.regions[id as usize];
        let [x, y, z] = std::array::from_fn(|j| (p[j] - r.origin[j]) as u64);
        if x >= u64::from(r.size[0]) || y >= u64::from(r.size[1]) || z >= u64::from(r.size[2]) {
            let (id, slot) = g.index.cell(p)?;
            return Some([id as u32, slot, u32::MAX]);
        }
        let slot = r
            .states
            .get(x + u64::from(r.size[0]) * (z + u64::from(r.size[2]) * y));
        Some([id, slot, pal])
    }
}
