use super::*;

impl Grid<'_> {
    pub(super) fn slice(&self, p: Pos) -> i64 {
        p[self.axis] * self.camera.forward()[self.axis].signum() as i64
    }
}

// A plane normal to the viewing axis has one depth and sort key across
// the packet. Keep its coverage once, even when many slices reuse it.
pub(super) struct Sheet {
    pub(super) slot: usize,
    pub(super) depth: f64,
    pub(super) key: f64,
    pub(super) p: Pos,
    pub(super) face: usize,
}
impl Packet {
    // Up to the first missing slice all terrain samples are already
    // present. Keep that prefix and replay only the unfinished suffix.
    // Extras and entity passes have no slice position in the terrain walk.
    pub(super) fn prepare_replay(&mut self, g: &Grid) {
        self.prefix_limit = f64::NEG_INFINITY;
        if g.overhangs
            .as_ref()
            .is_some_and(|extra| extra.at(self.origin, self.w, self.h).next().is_some())
            || !self.scratch.pending.is_empty()
            || !self.scratch.roots.is_empty()
            || self.first_missing == i64::MAX
        {
            self.first_missing = i64::MIN;
            for &k in &self.overflow {
                self.glass[k].clear();
            }
            return;
        }
        if g.camera.forward()[g.axis] > 0. {
            self.span[0] = self.span[0].max(self.first_missing);
        } else {
            self.span[1] = self.span[1].min(1 - self.first_missing);
        }
        for &k in &self.overflow {
            let large = self.tail[k].large < self.hits[k].depth;
            self.glass[k].retain_mut(|l| {
                if g.slice(self.owners[l.owner].0) >= self.first_missing {
                    return false;
                }
                l.large = large;
                self.prefix_limit = self.prefix_limit.max(if large { l.depth } else { l.key });
                true
            });
        }
        for s in &self.sheets {
            if g.slice(s.p) < self.first_missing {
                self.prefix_limit = self.prefix_limit.max(s.key);
            }
        }
    }

    pub(super) fn blend_sheets(&mut self, g: &Grid) {
        for list in &mut self.glass[..self.hits.len()] {
            if !list.is_empty() {
                Self::sort(g, list, &self.owners, false);
            }
        }
        self.sheets.sort_unstable_by(|a, b| {
            b.key
                .total_cmp(&a.key)
                .then_with(|| g.order(a.p, a.face).cmp(&g.order(b.p, b.face)))
        });
        for sheet in self.sheets.drain(..) {
            let replayed = g.slice(sheet.p) >= self.first_missing;
            for &(k, color) in &self.projected[sheet.slot].samples {
                if (replayed && self.tail[k].active) || sheet.depth >= self.hits[k].depth {
                    continue;
                }
                let list = &mut self.glass[k];
                while let Some(l) = list.last() {
                    let (p, f) = self.owners[l.owner];
                    if l.key
                        .total_cmp(&sheet.key)
                        .then_with(|| g.order(sheet.p, sheet.face).cmp(&g.order(p, f)))
                        .is_lt()
                    {
                        break;
                    }
                    let l = list.pop().unwrap();
                    composite(&mut self.hits[k].color, l.color, l.additive);
                }
                blend(&mut self.hits[k].color, color);
            }
        }
    }

    pub(super) fn expand_sheets(&mut self, g: &Grid) {
        for sheet in self.sheets.drain(..) {
            let owner = self.owners.len();
            self.owners.push((sheet.p, sheet.face));
            for &(k, color) in &self.projected[sheet.slot].samples {
                if sheet.depth >= self.hits[k].depth {
                    continue;
                }
                let list = &mut self.glass[k];
                if list.len() == PREFIX {
                    self.first_missing = self.first_missing.min(g.slice(sheet.p));
                    self.tail[k].enqueue(&mut self.overflow, k);
                } else {
                    list.push(Layer {
                        depth: sheet.depth,
                        key: sheet.key,
                        color,
                        owner,
                        large: false,
                        additive: false,
                    });
                }
            }
        }
    }
}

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
    pub(super) fn flush(&mut self, g: &Grid, limit: f64, _stats: &mut Stats) {
        let prepared = self.scratch.prepare(g, self.upper);
        #[cfg(test)]
        {
            _stats.projections += prepared.len() as u64;
        }
        let last = limit == f64::NEG_INFINITY;
        let limit = if last {
            limit
        } else {
            limit.max(self.prefix_limit)
        };
        for &k in &self.overflow {
            let large = self.tail[k].large < self.hits[k].depth;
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
                self.scratch.merge(
                    g,
                    xy,
                    &mut self.hits[k],
                    &self.tail[k].pending[..n],
                    [limit, self.upper],
                    large,
                    &prepared,
                );
                self.tail[k].pending.drain(..n);
            } else {
                for (key, h) in list.drain(..n) {
                    if last && key <= self.prefix_limit {
                        let owner = self.owners.len();
                        self.owners.push((h.p, h.face));
                        self.glass[k].push(Layer {
                            depth: h.depth,
                            color: h.color,
                            owner,
                            key,
                            large,
                            additive: h.additive,
                        });
                    } else {
                        composite(&mut self.hits[k].color, h.color, h.additive);
                    }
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
