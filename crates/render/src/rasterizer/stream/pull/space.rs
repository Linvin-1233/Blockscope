use super::*;
use blockscope_scene::Region;
use std::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, Ordering::Relaxed};

// Project occupied boxes into depth intervals for whole sample packets.
// Empty tiles need neither packet initialization nor a region lookup.
#[derive(Default)]
pub(super) struct Space {
    across: usize,
    spans: Vec<[AtomicU32; 2]>,
    radii: Vec<AtomicU16>,
    narrow: bool,
    sky: Vec<AtomicU8>,
    intervals: Vec<[i64; 2]>,
    base: i64,
}
impl Space {
    pub(super) fn new(
        g: &Grid,
        side: usize,
        masks: &[blockscope_mesh::occupancy::Occupancy],
    ) -> Self {
        let across = (g.options.internal_width() as usize).div_ceil(side);
        let down = (g.options.internal_height() as usize).div_ceil(side);
        let base = g.scene.bounds.min[g.axis];
        let spans: Vec<_> = (0..across * down)
            .map(|_| [AtomicU32::new(u32::MAX), AtomicU32::new(0)])
            .collect();
        let narrow = g.narrow.is_some();
        let mixed = narrow
            && g.models
                .iter()
                .any(|m| !m.local && !m.porous && (m.dynamic || !m.faces.is_empty()));
        let radii: Vec<_> = if mixed || g.radius.iter().any(|&r| r > 0.50001) {
            (0..across * down).map(|_| AtomicU16::new(0)).collect()
        } else {
            Vec::new()
        };
        let sky: Vec<_> = (0..across * down).map(|_| AtomicU8::new(0)).collect();
        let workers = Workers::new(if BARE_WASM {
            1
        } else {
            worker_count(g.options.threads, usize::MAX)
        });
        // All updates are monotone. Workers join before any packet reads
        // its bounds, so independent extrema need no publication ordering.
        let mut intervals = workers.map(
            g.scene.regions.iter().zip(masks).collect(),
            |_, (r, mask)| {
                if r.used_palette().all(|(_, s)| s.is_air()) {
                    return [base, base];
                }
                let mut pad = [0f64; 3];
                let mut broad = false;
                for (slot, key) in r.used_palette() {
                    let m = &g.models[g.palette.get(slot).copied().unwrap_or_else(|| g.ids[key])];
                    if !m.local {
                        broad |= narrow && !m.porous && (m.dynamic || !m.faces.is_empty());
                        for (x, r) in pad.iter_mut().zip(m.radius) {
                            if r > 0.50001 {
                                *x = x.max(r - 0.5);
                            }
                        }
                    }
                }
                let a = g.axis;
                let end = r.max_exclusive().unwrap();
                let project = |min: Pos, max: Pos, pad: Point, broad: bool| {
                    let hi: Pos = std::array::from_fn(|j| max[j].min(end[j]));
                    let center = g
                        .camera
                        .project(std::array::from_fn(|j| (min[j] + hi[j]) as f64 * 0.5));
                    let range = |j: usize, axis: Point, n: usize| {
                        let extent = g.camera.scale()
                            * (g.margin
                                + 0.0001
                                + (0..3)
                                    .map(|k| {
                                        axis[k].abs() * ((hi[k] - min[k]) as f64 * 0.5 + pad[k])
                                    })
                                    .sum::<f64>());
                        ((center[j] - extent) as usize / side).min(n)
                            ..((center[j] + extent) as usize / side + 1).min(n)
                    };
                    let xs = range(0, g.camera.right(), across);
                    let l = (min[a] - base) as u32;
                    let h = (hi[a] - base) as u32;
                    let empty = (g.scene.bounds.max_exclusive[1] - hi[1]).min(255) as u8;
                    for y in range(1, g.camera.up(), down) {
                        let start = y * across;
                        for v in &sky[start + xs.start..start + xs.end] {
                            if v.load(Relaxed) < !empty {
                                v.fetch_max(!empty, Relaxed);
                            }
                        }
                        if pad != [0.; 3] || broad {
                            // Round each extent outwards, leaving a byte per packet
                            // for the guaranteed empty layers above its highest brick.
                            let bytes = pad.map(|v| (v * 31.).ceil() as u16);
                            for r in &radii[start + xs.start..start + xs.end] {
                                let _ = r.try_update(Relaxed, Relaxed, |old| {
                                    let new = (old & 31).max(bytes[0])
                                        | (old & (31 << 5)).max(bytes[1] << 5)
                                        | ((old >> 10) & 31).max(bytes[2]) << 10
                                        | (old & 0x8000)
                                        | (u16::from(broad) << 15);
                                    (new != old).then_some(new)
                                });
                            }
                        }
                        for slot in &spans[start + xs.start..start + xs.end] {
                            if l < slot[0].load(Relaxed) {
                                slot[0].fetch_min(l, Relaxed);
                            }
                            if h > slot[1].load(Relaxed) {
                                slot[1].fetch_max(h, Relaxed);
                            }
                        }
                    }
                };
                let repeated = r.states.word_pattern().1 > 1;
                if repeated || r.used_palette().len() == 1 {
                    project(r.origin, end, pad, broad);
                    return [r.origin[a], end[a]];
                }
                // Reusable occupancy predates the view-dependent masks.
                // Without a per-brick proof keep the ordinary owner set.
                let shared = broad && matches!(g.ids, model::Ids::Shared(_));
                if !mask.occupied.is_empty() {
                    occupied(&workers, r, &mask.occupied, |lo, hi| {
                        project(lo, hi, [0.; 3], shared)
                    });
                } else {
                    project(r.origin, end, [0.; 3], shared);
                }
                // Only bricks containing a protruding model need its extra
                // footprint. Unit cubes elsewhere keep their own search radius.
                if pad != [0.; 3] || (broad && !shared) {
                    occupied(&workers, r, &mask.protruding, |lo, hi| {
                        project(lo, hi, pad, broad)
                    });
                }
                [r.origin[a], end[a]]
            },
        );
        intervals.retain(|v| v[0] < v[1]);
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
            narrow,
            sky,
            across,
            intervals: union,
            base,
        }
    }
    pub(super) fn at(&self, x: usize, y: usize) -> ([i64; 2], Point, u8, bool) {
        let i = x + self.across * y;
        let radius = self.radii.get(i).map_or(0, |r| r.load(Relaxed));
        (
            self.spans[i]
                .each_ref()
                .map(|v| self.base + i64::from(v.load(Relaxed))),
            [0, 5, 10].map(|n| 0.50001 + f64::from((radius >> n) & 31) / 31.),
            !self.sky[i].load(Relaxed),
            self.narrow && radius & 0x8000 == 0,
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

// Collapse fully occupied siblings before projection.
fn occupied(workers: &Workers, r: &Region, chunks: &[u64], emit: impl Fn(Pos, Pos) + Sync) {
    let [w, h, d] = r.size.map(|n| n as usize);
    let dims = [w, h, d].map(|n| n.div_ceil(16));
    let [nx, ny, nz] = dims.map(|n| n.div_ceil(8));
    workers.for_each_index(nx * ny * nz, |index| {
        let start @ [x, y, z] = [index % nx, index / nx / nz, index / nx % nz].map(|i| i * 8);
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
            return;
        }
        for (j, mut bits) in macro_bits.into_iter().enumerate() {
            while bits != 0 {
                let slot = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let [i, k] = [slot % 8, slot / 8];
                let mut mask = chunks[x + i + dims[0] * (z + k + dims[2] * (y + j))];
                let pos: Pos = std::array::from_fn(|a| origin[a] + 16 * [i, j, k][a] as i64);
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
    });
}
