use super::*;

pub(super) struct Lane {
    origin: Point,
    sample: usize,
    next: i64,
}

impl Footprint {
    // Whole-cell translation preserves phase. An empty stripe rules out
    // all owners when drift and roundoff keep the ray inside the stripe.
    pub(super) fn clear(&self, g: &Grid, origin: Point, span: [i64; 2]) -> bool {
        let a = g.axis;
        let t = span[0].unsigned_abs().max(span[1].unsigned_abs()) as f64;
        [1, 2].into_iter().zip(self.stripes).any(|(i, bits)| {
            if bits == u32::MAX {
                return false;
            }
            let j = (a + i) % 3;
            let slope = g.slope[j];
            let drift = t * (slope - slope.round()).abs()
                + 32. * f64::EPSILON * (1. + t + origin[j].abs() + origin[a].abs());
            let x = origin[j] + (0.5 - origin[a]) * slope;
            let bin = (x * N as f64).floor();
            (x - (bin + 0.5) / N as f64).abs() + drift < 0.5 / N as f64
                && bits & (1 << (bin as i64 as usize & (N - 1))) == 0
        })
    }
}

impl Packet {
    pub(super) fn start_beam(&mut self, g: &Grid, footprint: &Footprint) {
        self.lanes.clear();
        self.active[..self.h].fill(0);
        for sample in 0..self.w * self.h {
            let xy = [
                self.origin[0] + (sample % self.w) as f64,
                self.origin[1] + (sample / self.w) as f64,
            ];
            let origin: Point = std::array::from_fn(|j| g.camera.ray_origin_component(j, xy));
            if !footprint.clear(g, origin, self.span) {
                self.active[sample / self.w] |= 1 << (sample % self.w);
                self.lanes.push(Lane {
                    origin,
                    sample,
                    next: i64::MIN,
                });
            }
        }
    }

    // Combine all samples' requests before looking up any cell. The ordinary
    // packet rectangle bounds both the set of owners and the amount of work.
    pub(super) fn candidates(
        &mut self,
        g: &Grid,
        footprint: &Footprint,
        z: i64,
        layer: i64,
        nearest: f64,
        rect: [i64; 4],
    ) -> (u64, [u64; 64], i64) {
        let [x0, x1, y0, y1] = rect;
        let a = g.axis;
        let mut cells = 0u64;
        let mut masks = [0u64; 64];
        let mut next = i64::MAX;
        self.lanes.retain_mut(|lane| {
            if self.hits[lane.sample].depth + 0.00001 < nearest {
                self.active[lane.sample / self.w] &= !(1 << (lane.sample % self.w));
                return false;
            }
            if lane.next <= layer {
                let o = lane.origin;
                let dz = z as f64 + 0.5 - o[a];
                let [x, y] = [1, 2].map(|i| {
                    let j = (a + i) % 3;
                    ((o[j] + dz * g.slope[j]) * N as f64).floor() as i64
                });
                let phase = (x as usize & (N - 1)) + N * (y as usize & (N - 1));
                let bin = g.bins.index(phase);
                let mut slots = footprint
                    .offsets
                    .get(bin)
                    .copied()
                    .unwrap_or(footprint.union);
                if (slots as i64) < 0 {
                    lane.next = layer - (slots as i64);
                } else {
                    lane.next = layer + 1;
                    while slots != 0 {
                        let slot = slots.trailing_zeros() as usize;
                        slots &= slots - 1;
                        let u = x.div_euclid(N as i64) + (slot % 7) as i64 - 3;
                        let v = y.div_euclid(N as i64) + (slot / 7) as i64 - 3;
                        if u < x0 || u > x1 || v < y0 || v > y1 {
                            continue;
                        }
                        let i = ((v - y0) * 8 + u - x0) as usize;
                        cells |= 1 << i;
                        masks[i] |= g.bins.faces(footprint.key, slot, bin);
                    }
                }
            }
            next = next.min(lane.next);
            true
        });
        (cells, masks, next)
    }
}
