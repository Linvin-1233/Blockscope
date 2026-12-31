use super::*;
use blockscope_scene::Region;

// Project occupied boxes into depth intervals for whole sample packets.
// Empty tiles need neither packet initialization nor a region lookup.
#[derive(Default)]
pub(super) struct Space {
    across: usize,
    spans: Vec<[u32; 2]>,
    radii: Vec<[u8; 3]>,
    intervals: Vec<[i64; 2]>,
    base: i64,
}
impl Space {
    pub(super) fn new(g: &Grid, side: usize) -> Self {
        let across = (g.options.internal_width() as usize).div_ceil(side);
        let down = (g.options.internal_height() as usize).div_ceil(side);
        let base = g.scene.bounds.min[g.axis];
        let mut spans = vec![[u32::MAX, 0]; across * down];
        let mut intervals = Vec::new();
        let mut radii = vec![[0u8; 3]; across * down];
        for r in &g.scene.regions {
            let air: Vec<_> = r.palette.iter().map(BlockStateKey::is_air).collect();
            if r.used_palette().all(|(_, s)| s.is_air()) {
                continue;
            }
            let mut pad = [0f64; 3];
            for (slot, key) in r.used_palette() {
                let m = &g.models[g.palette.get(slot).copied().unwrap_or_else(|| g.ids[key])];
                if !m.local {
                    for (x, r) in pad.iter_mut().zip(m.radius) {
                        if r > 0.50001 {
                            *x = x.max(r - 0.5);
                        }
                    }
                }
            }
            let a = g.axis;
            intervals.push([r.origin[a], r.origin[a] + i64::from(r.size[a])]);
            let end = r.max_exclusive().unwrap();
            let mut project = |min: Pos, max: Pos, pad: Point| {
                let hi: Pos = std::array::from_fn(|j| max[j].min(end[j]));
                let center = g
                    .camera
                    .project(std::array::from_fn(|j| (min[j] + hi[j]) as f64 * 0.5));
                let range = |j: usize, axis: Point, n: usize| {
                    let extent = g.camera.scale()
                        * (g.margin
                            + 0.0001
                            + (0..3)
                                .map(|k| axis[k].abs() * ((hi[k] - min[k]) as f64 * 0.5 + pad[k]))
                                .sum::<f64>());
                    ((center[j] - extent) as usize / side).min(n)
                        ..((center[j] + extent) as usize / side + 1).min(n)
                };
                let xs = range(0, g.camera.right(), across);
                let l = (min[a] - base) as u32;
                let h = (hi[a] - base) as u32;
                for y in range(1, g.camera.up(), down) {
                    let start = y * across;
                    if pad != [0.; 3] {
                        let bytes = pad.map(|v| (v * 255.).ceil() as u8);
                        for r in &mut radii[start + xs.start..start + xs.end] {
                            for j in 0..3 {
                                r[j] = r[j].max(bytes[j]);
                            }
                        }
                    }
                    for slot in &mut spans[start + xs.start..start + xs.end] {
                        slot[0] = slot[0].min(l);
                        slot[1] = slot[1].max(h);
                    }
                }
            };
            let repeated = r.states.word_pattern().1 > 1;
            if repeated || r.used_palette().len() == 1 {
                project(r.origin, end, pad);
                continue;
            }
            if r.used_palette().any(|(_, s)| s.is_air()) {
                occupied(r, &air, &mut |lo, hi| project(lo, hi, [0.; 3]));
            } else {
                project(r.origin, end, [0.; 3]);
            }
            // Only bricks containing a protruding model need its extra
            // footprint. Unit cubes elsewhere keep their own search radius.
            if pad != [0.; 3] {
                let ignore: Vec<_> = r
                    .palette
                    .iter()
                    .map(|s| {
                        g.ids.get(s).is_none_or(|&id| {
                            let m = &g.models[id];
                            m.local || m.radius.iter().all(|&r| r <= 0.50001)
                        })
                    })
                    .collect();
                occupied(r, &ignore, &mut |lo, hi| project(lo, hi, pad));
            }
        }
        intervals.sort_unstable();
        let mut union: Vec<[i64; 2]> = Vec::new();
        for [lo, hi] in intervals {
            if let Some(last) = union.last_mut()
                && last[1] >= lo
            {
                last[1] = last[1].max(hi);
            } else {
                union.push([lo, hi]);
            }
        }
        Self {
            spans,
            radii,
            across,
            intervals: union,
            base,
        }
    }
    pub(super) fn at(&self, x: usize, y: usize) -> ([i64; 2], Point) {
        let i = x + self.across * y;
        (
            self.spans[i].map(|v| self.base + i64::from(v)),
            self.radii[i].map(|v| 0.50001 + f64::from(v) / 255.),
        )
    }
    #[inline]
    pub(super) fn next(&self, z: i64, step: i64) -> i64 {
        if self.intervals.len() <= 1 {
            return z;
        }
        if step > 0 {
            let i = self.intervals.partition_point(|v| v[1] <= z);
            self.intervals.get(i).map_or(i64::MAX, |v| z.max(v[0]))
        } else {
            let i = self.intervals.partition_point(|v| v[0] <= z);
            if i == 0 {
                i64::MIN
            } else {
                z.min(self.intervals[i - 1][1] - 1)
            }
        }
    }
}

// One bit per 4³ brick. Collapse fully occupied siblings before projection;
// packed word boundaries may split a palette index, so include both ends.
fn occupied(r: &Region, air: &[bool], emit: &mut impl FnMut(Pos, Pos)) {
    let [w, h, d] = r.size.map(|n| n as usize);
    let dims = [w, h, d].map(|n| n.div_ceil(16));
    let mut chunks = vec![0u64; dims.iter().product()];
    let bits = r.states.bits() as usize;
    let mut next = 0;
    for (word, &value) in r.states.word_pattern().0.iter().enumerate() {
        if value == 0 && air[0] {
            continue;
        }
        let mut i = next.max(word * 64 / bits);
        next = ((word + 1) * 64).div_ceil(bits).min(r.volume() as usize);
        while i < next {
            let x = i % w;
            let z = i / w % d;
            let y = i / w / d;
            let idx = x / 16 + dims[0] * (z / 16 + dims[2] * (y / 16));
            let bit = 1 << ((x & 15) / 4 + (z & 12) + (y & 12) * 4);
            let last = next.min(i + (4 - x % 4).min(w - x));
            if chunks[idx] & bit == 0 && (i..last).any(|j| !air[r.states.get(j as u64) as usize]) {
                chunks[idx] |= bit;
            }
            i = last;
        }
    }
    for y in (0..dims[1]).step_by(8) {
        for z in (0..dims[2]).step_by(8) {
            for x in (0..dims[0]).step_by(8) {
                let start = [x, y, z];
                let origin: Pos = std::array::from_fn(|j| r.origin[j] + 16 * start[j] as i64);
                let mut macro_bits = [0u64; 8];
                for j in 0..8.min(dims[1] - y) {
                    for k in 0..8.min(dims[2] - z) {
                        for i in 0..8.min(dims[0] - x) {
                            if chunks[x + i + dims[0] * (z + k + dims[2] * (y + j))] != 0 {
                                macro_bits[j] |= 1 << (i + 8 * k);
                            }
                        }
                    }
                }
                if macro_bits == [u64::MAX; 8] {
                    emit(origin, origin.map(|v| v + 128));
                    continue;
                }
                for (j, mut bits) in macro_bits.into_iter().enumerate() {
                    while bits != 0 {
                        let slot = bits.trailing_zeros() as usize;
                        bits &= bits - 1;
                        let [i, k] = [slot % 8, slot / 8];
                        let mut mask = chunks[x + i + dims[0] * (z + k + dims[2] * (y + j))];
                        let pos: Pos =
                            std::array::from_fn(|a| origin[a] + 16 * [i, j, k][a] as i64);
                        if mask == u64::MAX {
                            emit(pos, pos.map(|v| v + 16));
                            continue;
                        }
                        while mask != 0 {
                            let b = mask.trailing_zeros();
                            mask &= mask - 1;
                            let p: Pos = std::array::from_fn(|a| {
                                pos[a] + 4 * i64::from([b % 4, b / 16, b / 4 % 4][a])
                            });
                            emit(p, p.map(|v| v + 4));
                        }
                    }
                }
            }
        }
    }
}
