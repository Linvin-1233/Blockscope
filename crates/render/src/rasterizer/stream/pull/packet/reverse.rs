use super::*;

// The front pass identifies the nearest contributing large face before
// committing any blends. Opaque depth can still hide it later in that pass.
#[derive(Default)]
pub(super) struct Tail {
    pub(super) active: bool,
    pub(super) large: f64,
    pending: Vec<(f64, Hit)>,
}
impl Tail {
    // Opaque passes can shorten the prefix after it filled. Membership
    // lasts until replay, independently of the remaining prefix length.
    pub(super) fn enqueue(&mut self, samples: &mut Vec<usize>, k: usize) {
        if !self.active {
            self.active = true;
            samples.push(k);
        }
    }

    #[inline]
    pub(super) fn push(&mut self, h: Hit, key: f64, opaque: f64) {
        if self.active {
            self.pending
                .push((if self.large < opaque { h.depth } else { key }, h));
        }
    }
}
impl Packet {
    pub(super) fn flush(&mut self, g: &Grid, limit: f64) {
        for &k in &self.overflow {
            let list = &mut self.tail[k].pending;
            if list.is_empty() && self.scratch.pending.is_empty() && self.scratch.roots.is_empty() {
                continue;
            }
            list.sort_unstable_by(|(a, x), (b, y)| {
                b.total_cmp(a)
                    .then_with(|| g.order(x.p, x.face).cmp(&g.order(y.p, y.face)))
            });
            let n = list.partition_point(|&(key, _)| key > limit);
            if !self.scratch.pending.is_empty() || !self.scratch.roots.is_empty() {
                let xy = [
                    self.origin[0] + (k % self.w) as f64,
                    self.origin[1] + (k / self.w) as f64,
                ];
                let large = self.tail[k].large < self.hits[k].depth;
                self.scratch.merge(
                    g,
                    xy,
                    &mut self.hits[k],
                    &self.tail[k].pending[..n],
                    [limit, self.upper],
                    large,
                );
                self.tail[k].pending.drain(..n);
            } else {
                for (_, h) in list.drain(..n) {
                    composite(&mut self.hits[k].color, h.color, h.additive);
                }
            }
        }
        self.upper = limit;
    }
}

#[derive(Default)]
pub(super) struct Projection {
    pub(super) valid: bool,
    pub(super) tag: (usize, usize),
    pub(super) xy: [[f64; 2]; 3],
    pub(super) tint: [Color; 4],
    pub(super) samples: Vec<(usize, Color)>,
}
