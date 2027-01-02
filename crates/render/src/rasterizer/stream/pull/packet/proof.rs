use super::*;

impl Packet {
    pub(super) fn certify(&mut self, g: &Grid, near: f64, s: &mut Stats) {
        if !self.sheets.is_empty() {
            self.expand_sheets(g);
        }
        let mut bound = near - 3.;
        for &(z, _, _) in &self.scratch.pending {
            bound = bound.min(z);
        }
        if !self.scratch.roots.is_empty() {
            let min = self.origin.map(|v| v as i32);
            let max = [min[0] + self.w as i32 - 1, min[1] + self.h as i32 - 1];
            bound = bound.min(g.entities.as_ref().unwrap().planes.nearest(
                &self.scratch.roots,
                &g.camera,
                min,
                max,
            ));
        }
        self.prove(g, bound, usize::MAX, s, None);
    }
    pub(super) fn prove(
        &mut self,
        g: &Grid,
        near: f64,
        seq: usize,
        s: &mut Stats,
        roots: Option<&[u32]>,
    ) {
        let entities = roots.is_some();
        self.next = 0;
        let range = self.sample..self.sample + self.w * self.h;
        for (k, ((list, hit), tail)) in self.glass[range.clone()]
            .iter_mut()
            .zip(&mut self.hits[range.clone()])
            .zip(&self.tail[range])
            .enumerate()
        {
            self.next = self.next.max(list.len());
            if list.len() < 20 || tail.active || (!entities && hit.depth != f64::INFINITY) {
                continue;
            }
            // Merge actual plane hits for this proof only. Any omitted
            // plane bounds the prefix, including all ties at its depth.
            let saved = self.owners.len();
            let mut near = near;
            let mut seq = seq;
            if let Some(roots) = roots.filter(|r| !r.is_empty()) {
                let xy = [
                    self.origin[0] + (k % self.w) as f64,
                    self.origin[1] + (k / self.w) as f64,
                    0.,
                ];
                let index = g.entities.as_ref().unwrap();
                let limit = near.next_up().min(hit.depth);
                index
                    .planes
                    .visit(roots, &g.camera, xy, limit, |id, d, color| {
                        s.tests += 1;
                        s.hits += 1;
                        if self.owners.len() - saved == PREFIX {
                            near = near.min(d);
                            seq = usize::MAX;
                            return near;
                        }
                        list.push(Layer {
                            depth: d,
                            color,
                            key: d,
                            owner: self.owners.len(),
                            large: true,
                            additive: false,
                        });
                        self.owners.push(([i64::MAX; 3], index.glass_order[id]));
                        limit
                    });
            }
            let mut proof = |list: &mut [Layer], depth: bool| {
                Self::sort(g, list, &self.owners, depth);
                let ray = depth || list.iter().any(|q| q.large);
                self.front.clear();
                for l in list.iter() {
                    // Nearest sampling multiplies two normalized bytes.
                    // Even the smallest nonzero alpha (1/255²) pushes the
                    // exact RGB upper bound below 2 by >= 0.99/255², more
                    // than the f32 blend error. Alpha one resets both bounds.
                    let key = if ray { l.depth } else { l.key };
                    let owner = self.owners[l.owner];
                    if key > near
                        || (key == near && (owner.0[0] != i64::MAX || owner.1 <= seq))
                        || l.additive
                        || !(0.000015..=1.).contains(&l.color[3])
                        || l.color.iter().any(|&c| !(0.0..=1.01).contains(&c))
                    {
                        break;
                    }
                    self.front.push(l.color);
                    if l.color[3] == 1. {
                        break;
                    }
                }
                deep::certified(&self.front)
            };
            // A later oversized face can change the sort rule. Prove the
            // same bytes in both orders before discarding that suffix.
            if let Some(color) = proof(list, false)
                && ((!g.large_glass
                    && !entities
                    && self.scratch.pending.is_empty()
                    && self.scratch.roots.is_empty())
                    || proof(list, true).map(|c| c.map(to_u8)) == Some(color.map(to_u8)))
            {
                hit.color = color;
                hit.depth = f64::NEG_INFINITY;
                if !entities {
                    self.remaining -= 1;
                }
                s.cert += 1;
                list.clear();
            }
            if self.owners.len() != saved {
                self.owners.truncate(saved);
                list.retain(|l| l.owner < saved);
            }
        }
        self.next += 12;
    }
}
