//! Attach traversal strides to empty cells, reusing the owner grid.

fn bit(p: [i32; 3]) -> u64 {
    let [x, y, z] = p.map(|n| n.rem_euclid(16) / 4);
    1u64 << (x + 4 * (z + 4 * y))
}
#[derive(Default)]
pub(super) struct PageOccupancy(u64);

impl PageOccupancy {
    pub(super) fn mark(&mut self, p: [i32; 3]) {
        self.0 |= bit(p);
    }

    pub(super) fn step(&self, p: [i32; 3]) -> i32 {
        if self.0 == 0 {
            16
        } else if self.0 & bit(p) == 0 {
            4
        } else {
            1
        }
    }
}

pub(super) const AIR: u8 = 255;
pub(in crate::rasterizer::stream) const EMPTY_FOUR: u8 = 254;

pub(super) fn classify(
    cells: &mut [u8],
    [sx, _, sz]: [usize; 3],
    workers: &blockscope_parallel::Workers,
) {
    // Occupancy is page-local. Each slab owns complete 16-cell Y intervals.
    let mut slabs: Vec<_> = cells.chunks_mut(sx * sz * 16).collect();
    workers.for_each_mut(&mut slabs, |cells| classify_slab(cells, sx, sz));
}

fn classify_slab(cells: &mut [u8], sx: usize, sz: usize) {
    let sy = cells.len() / (sx * sz);
    for y in (0..sy).step_by(16) {
        for z in (0..sz).step_by(16) {
            for x in (0..sx).step_by(16) {
                let mut mask = PageOccupancy::default();
                let rows = (y..(y + 16).min(sy)).flat_map(|b| {
                    (z..(z + 16).min(sz)).map(move |c| (b, c, x + sx * (c + sz * b)))
                });
                let len = 16.min(sx - x);
                for (b, c, start) in rows.clone() {
                    for (a, &id) in cells[start..start + len].iter().enumerate() {
                        if id != AIR {
                            mask.mark([a as i32, b as i32, c as i32]);
                        }
                    }
                }
                for (b, c, start) in rows {
                    for (a, id) in cells[start..start + len].iter_mut().enumerate() {
                        if *id == AIR {
                            *id = match mask.step([a as i32, b as i32, c as i32]) {
                                16 => AIR,
                                4 => EMPTY_FOUR,
                                _ => 0,
                            };
                        }
                    }
                }
            }
        }
    }
}

// Stop before the first possible crossing into another subcell. Repeated
// additions preserve the exact per-axis t values of the original walk.
#[inline]
pub(super) fn advance(
    id: u8,
    size: [usize; 3],
    p: &mut [i32; 3],
    t: &mut [f64; 3],
    step: [i32; 3],
    delta: [f64; 3],
) {
    let mask = if id == AIR { 15 } else { 3 };
    let mut exit = f64::INFINITY;
    for a in 0..3 {
        let left = if step[a] > 0 {
            (mask - (p[a] & mask)).min(size[a] as i32 - p[a] - 1)
        } else {
            p[a] & mask
        };
        exit = exit.min(t[a] + delta[a] * f64::from(left));
    }
    for a in 0..3 {
        while t[a] < exit - 0.041 {
            t[a] += delta[a];
            p[a] += step[a];
        }
    }
}
