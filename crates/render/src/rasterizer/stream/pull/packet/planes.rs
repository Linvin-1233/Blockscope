use super::super::*;
use super::*;
impl Index<'_> {
    pub(super) fn planes(&self, g: &Grid, p: &mut Packet, s: &mut Stats, roots: &[u32]) {
        const N: usize = 48;
        let mut ranks = [(f64::INFINITY, 0usize); N];
        let mut front = [[0.; 4]; N];
        for (k, hit) in p.hits.iter_mut().enumerate() {
            let xy = [
                p.origin[0] + (k % p.w) as f64,
                p.origin[1] + (k / p.w) as f64,
                0.,
            ];
            for cap in [24, N] {
                let mut n = 0usize;
                let mut count = 0;
                self.planes
                    .visit(roots, &g.camera, xy, hit.depth, |id, d, c| {
                        count += 1;
                        let seq = self.glass_order[id];
                        let before =
                            |&(z, j): &(f64, usize)| z.total_cmp(&d).then(seq.cmp(&j)).is_lt();
                        let i = if n == 0 || before(&ranks[n - 1]) {
                            n
                        } else {
                            ranks[..n].partition_point(before)
                        };
                        if i < cap {
                            let end = n.min(cap - 1);
                            if i < end {
                                ranks.copy_within(i..end, i + 1);
                                front.copy_within(i..end, i + 1);
                            }
                            ranks[i] = (d, seq);
                            front[i] = c;
                            n = (n + 1).min(cap);
                        }
                        if n == cap {
                            ranks[cap - 1].0.next_up()
                        } else {
                            hit.depth
                        }
                    });
                if n == 0 {
                    break;
                }
                s.tests += count;
                s.hits += count;
                p.tail[k].large = p.tail[k].large.min(ranks[0].0);
                let list = &mut p.glass[k];
                if p.tail[k].active {
                    break;
                }
                if n == cap
                    && list.is_empty()
                    && let Some(c) = deep::certified(&front[..n])
                {
                    hit.color = c;
                    s.cert += 1;
                    break;
                }
                if n == cap && cap < N && !list.is_empty() && !list.iter().any(|l| l.additive) {
                    Packet::sort(g, list, &p.owners, true);
                    p.front.clear();
                    let mut j = 0;
                    for l in list.iter() {
                        let owner = p.owners[l.owner];
                        while j < n
                            && (ranks[j].0 < l.depth
                                || ranks[j].0 == l.depth
                                    && (owner.0[0] != i64::MAX || ranks[j].1 > owner.1))
                        {
                            p.front.push(front[j]);
                            j += 1;
                        }
                        if j == n {
                            break;
                        }
                        if !(0.000015..=1.).contains(&l.color[3])
                            || l.color.iter().any(|v| !(0.0..=1.01).contains(v))
                        {
                            j = n;
                            break;
                        }
                        p.front.push(l.color);
                    }
                    p.front.extend_from_slice(&front[j..n]);
                    if let Some(c) = deep::certified(&p.front) {
                        hit.color = c;
                        s.cert += 1;
                        list.clear();
                        break;
                    }
                }
                if n == cap && cap < N {
                    continue;
                }
                for (&(depth, seq), &color) in ranks[..n].iter().zip(&front) {
                    let owner = p.owners.len();
                    p.owners.push(([i64::MAX; 3], seq));
                    list.push(Layer {
                        depth,
                        color,
                        key: depth,
                        owner,
                        large: true,
                        additive: false,
                    });
                }
                if n == cap {
                    Packet::sort(g, list, &p.owners, true);
                    p.front.clear();
                    for l in list.iter().take(N) {
                        if l.additive
                            || !(0.000015..=1.).contains(&l.color[3])
                            || l.color.iter().any(|v| !(0.0..=1.01).contains(v))
                        {
                            break;
                        }
                        p.front.push(l.color);
                    }
                    if !list.iter().any(|l| l.additive)
                        && let Some(c) = deep::certified(&p.front)
                    {
                        hit.color = c;
                        list.clear();
                        s.cert += 1;
                    } else {
                        p.tail[k].enqueue(&mut p.overflow, k);
                    }
                }
                break;
            }
        }
    }
}
