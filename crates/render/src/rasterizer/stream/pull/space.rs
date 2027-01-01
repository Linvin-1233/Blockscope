use super::*;
use blockscope_scene::Region;
use std::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, Ordering::Relaxed};

// A packet with one footprint needs no padding. Reuse those fifteen
// bits for its one-based mask index (bounded by the mask cache).
const BROAD: u16 = 1 << 15;

fn merge(old: u16, incoming: u16) -> u16 {
    if old == 0 || old == incoming {
        return incoming;
    }
    if old < BROAD {
        return incoming.max(BROAD);
    }
    if incoming < BROAD {
        return old;
    }
    (old & 31).max(incoming & 31)
        | (old & (31 << 5)).max(incoming & (31 << 5))
        | (old & (31 << 10)).max(incoming & (31 << 10))
        | BROAD
}

fn class(m: &Model) -> u16 {
    if !m.in_grid {
        0
    } else if m.shape == 0 {
        BROAD
    } else {
        m.shape
    }
}

fn padded(pad: Point) -> u16 {
    let bytes = pad.map(|v| (v * 31.).ceil() as u16);
    BROAD | bytes[0] | bytes[1] << 5 | bytes[2] << 10
}

fn padding(code: u16) -> Point {
    [0, 5, 10].map(|n| f64::from((code >> n) & 31) / 31.)
}

// Project occupied boxes into depth intervals for whole sample packets.
// Empty tiles need neither packet initialization nor a region lookup.
#[derive(Default)]
pub(super) struct Space {
    across: usize,
    spans: Vec<Span>,
    radii: Vec<AtomicU16>,
    uniform: u16,
    sky: Vec<AtomicU8>,
    intervals: Vec<[i64; 2]>,
    base: i64,
    end: i64,
    shift: u32,
}
struct Span {
    lo: AtomicU16,
    hi: AtomicU16,
    occupied: AtomicU32,
}
impl Space {
    pub(super) fn new(
        g: &Grid,
        side: usize,
        masks: Option<&[blockscope_mesh::occupancy::Occupancy]>,
    ) -> Self {
        let across = (g.options.internal_width() as usize).div_ceil(side);
        let down = (g.options.internal_height() as usize).div_ceil(side);
        let base = g.scene.bounds.min[g.axis];
        let depth = (g.scene.bounds.max_exclusive[g.axis] - base) as u64;
        // Round endpoints outwards in the smallest units that fit.
        // The occupancy mask shares the original eight bytes per span.
        let shift = (64 - depth.saturating_sub(1).leading_zeros()).saturating_sub(16);
        let spans: Vec<_> = (0..across * down)
            .map(|_| Span {
                lo: AtomicU16::new(u16::MAX),
                hi: AtomicU16::new(0),
                occupied: AtomicU32::new(0),
            })
            .collect();
        let narrow = g.models.iter().any(|m| m.shape != 0);
        let water = g.footprints.iter().any(|f| f.key.waterlogged);
        let mixed = narrow
            && (g.bins.empty()
                || g.footprints.len() > 1
                || water && g.models.iter().any(|m| !m.waterlogged)
                || g.models.iter().any(|m| class(m) == BROAD));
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
        let mut intervals = workers.map(g.scene.regions.iter().collect(), |index, r| {
            if r.used_palette().all(|(_, s)| s.is_air()) {
                return [base, base];
            }
            let mut pad = [0f64; 3];
            let mut shape = 0;
            let mut split = false;
            for (slot, key) in r.used_palette() {
                let m = &g.models[g.palette.get(slot).copied().unwrap_or_else(|| g.ids[key])];
                if !m.local {
                    if mixed && class(m) != 0 {
                        split |= shape != 0 && shape != class(m);
                        shape = class(m);
                    }
                    for (x, r) in pad.iter_mut().zip(m.radius) {
                        if r > 0.50001 {
                            *x = x.max(r - 0.5);
                        }
                    }
                }
                split |= water && class(m) == 0;
            }
            let a = g.axis;
            let end = r.max_exclusive().unwrap();
            let project = |min: Pos, max: Pos, pad: Point, incoming: u16| {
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
                let l = ((min[a] - base) >> shift) as u16;
                let h = ((hi[a] - 1 - base) >> shift) as u16;
                // Fold four-layer bricks modulo 32. Aliases can only
                // fill a gap, never hide an occupied layer.
                let first = min[a] >> 2;
                let last = (hi[a] - 1) >> 2;
                let bits = (u32::MAX >> (31 - (last - first)).max(0)).rotate_left(first as u32);
                let empty = (g.scene.bounds.max_exclusive[1] - hi[1]).min(255) as u8;
                for y in range(1, g.camera.up(), down) {
                    let start = y * across;
                    for v in &sky[start + xs.start..start + xs.end] {
                        if v.load(Relaxed) < !empty {
                            v.fetch_max(!empty, Relaxed);
                        }
                    }
                    if incoming != 0 {
                        for r in &radii[start + xs.start..start + xs.end] {
                            let _ = r.try_update(Relaxed, Relaxed, |old| {
                                let new = merge(old, incoming);
                                (new != old).then_some(new)
                            });
                        }
                    }
                    for slot in &spans[start + xs.start..start + xs.end] {
                        if l < slot.lo.load(Relaxed) {
                            slot.lo.fetch_min(l, Relaxed);
                        }
                        if h > slot.hi.load(Relaxed) {
                            slot.hi.fetch_max(h, Relaxed);
                        }
                        if slot.occupied.load(Relaxed) & bits != bits {
                            slot.occupied.fetch_or(bits, Relaxed);
                        }
                    }
                }
            };
            let repeated = r.states.word_pattern().1 > 1;
            if repeated || r.used_palette().len() == 1 {
                let code = if split || pad != [0.; 3] {
                    padded(pad)
                } else {
                    shape
                };
                project(r.origin, end, pad, code);
                return [r.origin[a], end[a]];
            }
            // Shared occupancy has no view-specific shape information.
            // Resolve mixed bricks from the packed source in either case.
            if split {
                let mut classes = vec![0; r.palette.len()];
                for (slot, key) in r.used_palette() {
                    let m = &g.models[g.palette.get(slot).copied().unwrap_or_else(|| g.ids[key])];
                    classes[slot] = if !m.local && m.radius.iter().any(|&r| r > 0.50001) {
                        padded(m.radius.map(|v| v - 0.5))
                    } else {
                        class(m)
                    };
                }
                if water {
                    let holes = r.used_palette().any(|(i, _)| classes[i] == 0);
                    project_shapes(&workers, r, &classes, |lo, hi, mut id| {
                        let pad = if id > BROAD { padding(id) } else { [0.; 3] };
                        // Certify water only around wet owners. Air must not
                        // widen the depth or footprint of a sparse packet.
                        if id < BROAD && g.footprints[id as usize - 1].key.waterlogged {
                            if holes && !surrounded(r, &classes, lo, hi, id) {
                                id = BROAD;
                            }
                            project(lo, hi, pad, id);
                        } else if holes {
                            project(lo, hi, pad, id);
                        } else {
                            let min = std::array::from_fn(|j| (lo[j] - 1).max(r.origin[j]));
                            project(min, hi.map(|v| v + 1), pad, id);
                        }
                    });
                } else if g.single_fraction == 1.
                    && pad == [0.; 3]
                    && r.used_palette().all(|(i, _)| classes[i] != 0)
                {
                    project_solid(&workers, r, &classes, |lo, hi, id| {
                        project(lo, hi, [0.; 3], id)
                    });
                } else {
                    project_shapes(&workers, r, &classes, |lo, hi, id| {
                        let pad = if id > BROAD { padding(id) } else { [0.; 3] };
                        project(lo, hi, pad, id);
                    });
                }
                return [r.origin[a], end[a]];
            }
            let owned;
            let mask = if let Some(cached) = masks {
                &cached[index]
            } else {
                owned = blockscope_mesh::occupancy::Occupancy::build_region(r, &workers, |key| {
                    let m = &g.models[g.ids[key]];
                    !m.local && m.radius.iter().any(|&r| r > 0.50001)
                });
                &owned
            };
            if !mask.occupied.is_empty() {
                occupied(&workers, r, &mask.occupied, |lo, hi| {
                    project(lo, hi, [0.; 3], shape)
                });
            } else {
                project(r.origin, end, [0.; 3], shape);
            }
            // Only bricks containing a protruding model need its extra
            // footprint. Unit cubes elsewhere keep their own search radius.
            if pad != [0.; 3] {
                occupied(&workers, r, &mask.protruding, |lo, hi| {
                    project(lo, hi, pad, padded(pad))
                });
            }
            [r.origin[a], end[a]]
        });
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
            uniform: u16::from(narrow && !mixed),
            sky,
            across,
            intervals: union,
            base,
            end: g.scene.bounds.max_exclusive[g.axis],
            shift,
        }
    }
    pub(super) fn at(&self, x: usize, y: usize) -> ([i64; 2], Point, u8, u16, u32) {
        let i = x + self.across * y;
        let code = self.radii.get(i).map_or(self.uniform, |r| r.load(Relaxed));
        let (radius, shape) = if code >= BROAD { (code, 0) } else { (0, code) };
        let span = &self.spans[i];
        // The last quantization bin can extend past the final column edge.
        // Clip both endpoints here, including the empty span sentinel.
        let decode = |bin: i64| (self.base + (bin << self.shift)).min(self.end);
        (
            [
                decode(i64::from(span.lo.load(Relaxed))),
                decode(i64::from(span.hi.load(Relaxed)) + 1),
            ],
            padding(radius).map(|r| 0.50001 + r),
            !self.sky[i].load(Relaxed),
            shape,
            span.occupied.load(Relaxed),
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

fn surrounded(r: &Region, classes: &[u16], lo: Pos, hi: Pos, id: u16) -> bool {
    let range = |i: usize| {
        (lo[i] - r.origin[i] - 1).max(0)..(hi[i] - r.origin[i] + 1).min(i64::from(r.size[i]))
    };
    for y in range(1) {
        for z in range(2) {
            let start = (y * i64::from(r.size[2]) + z) * i64::from(r.size[0]);
            for x in range(0) {
                if classes[r.states.get((start + x) as u64) as usize] != id {
                    return false;
                }
            }
        }
    }
    true
}

// In a full page with no overhangs, depth and radius are already known.
// For individual rays only the common footprint remains to be proved.
// A second distinct owner settles the question for this page.
fn project_solid(
    workers: &Workers,
    r: &Region,
    classes: &[u16],
    emit: impl Fn(Pos, Pos, u16) + Sync,
) {
    let [w, h, d] = r.size.map(|v| v as usize);
    let nz = d.div_ceil(16);
    workers.for_each_index(h.div_ceil(16) * nz, |row| {
        let y = row / nz * 16;
        let z = row % nz * 16;
        for x in (0..w).step_by(16) {
            let lo: Pos = std::array::from_fn(|i| r.origin[i] + [x, y, z][i] as i64);
            let mut id = classes[r.states.get(((y * d + z) * w + x) as u64) as usize];
            if id != BROAD {
                'page: for j in y..h.min(y + 16) {
                    for k in z..d.min(z + 16) {
                        let start = (j * d + k) * w;
                        for i in x..w.min(x + 16) {
                            if classes[r.states.get((start + i) as u64) as usize] != id {
                                id = BROAD;
                                break 'page;
                            }
                        }
                    }
                }
            }
            emit(lo, lo.map(|v| v + 16), id);
        }
    });
}

// Group owners within a brick by their projection requirements. A single
// exceptional cell keeps its own bounds even in an otherwise full brick.
fn project_shapes(
    workers: &Workers,
    r: &Region,
    classes: &[u16],
    emit: impl Fn(Pos, Pos, u16) + Sync,
) {
    let [w, h, d] = r.size.map(|n| n as usize);
    let nz = d.div_ceil(4);
    let (words, _) = r.states.word_pattern();
    let bits = u64::from(r.states.bits());
    workers.for_each_index(h.div_ceil(4) * nz, |row| {
        let y = row / nz * 4;
        let z = row % nz * 4;
        // Test whole packed words along X before decoding sparse bricks.
        // The boundary words can include neighbors, which only costs work.
        for first in (0..w).step_by(64) {
            let end = (first + 64).min(w);
            if classes[0] == 0
                && (y..h.min(y + 4)).all(|j| {
                    (z..d.min(z + 4)).all(|k| {
                        let start = (j * d + k) * w;
                        let l = (start + first) as u64 * bits / 64;
                        let h = ((start + end) as u64 * bits).div_ceil(64);
                        words[l as usize..h as usize].iter().all(|&v| v == 0)
                    })
                })
            {
                continue;
            }
            for x in (first..end).step_by(4) {
                let lo: Pos = std::array::from_fn(|i| r.origin[i] + [x, y, z][i] as i64);
                let mut shapes = [0u16; 64];
                let mut masks = [0u64; 64];
                let mut len = 0;
                for j in y..h.min(y + 4) {
                    for k in z..d.min(z + 4) {
                        let start = (j * d + k) * w;
                        for i in x..w.min(x + 4) {
                            let slot = r.states.get((start + i) as u64) as usize;
                            let id = classes[slot];
                            if id == 0 {
                                continue;
                            }
                            let bit = (j - y) * 16 + (k - z) * 4 + i - x;
                            let mut group = 0;
                            while group < len && shapes[group] != id {
                                group += 1;
                            }
                            if group == len {
                                shapes[group] = id;
                                len += 1;
                            }
                            masks[group] |= 1 << bit;
                        }
                    }
                }
                for group in 0..len {
                    // Fold the other two axes out of the 4x4x4 bitmap.
                    let m = masks[group];
                    let plane = m | (m >> 32);
                    let plane = plane | (plane >> 16);
                    let line = plane | (plane >> 8);
                    let x = (line | (line >> 4)) & 15;
                    let axes = [(x, 0), (m, 4), (plane & 65535, 2)];
                    let min = std::array::from_fn(|i| {
                        lo[i] + i64::from(axes[i].0.trailing_zeros() >> axes[i].1)
                    });
                    let max = std::array::from_fn(|i| {
                        lo[i] + 1 + i64::from((63 - axes[i].0.leading_zeros()) >> axes[i].1)
                    });
                    emit(min, max, shapes[group]);
                }
            }
        }
    });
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
