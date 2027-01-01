use super::*;

impl Packet {
    // Heights change vertices but leave the six axis normals fixed.
    pub(super) fn covered(&self, g: &Grid, p: Pos, m: &Model) -> bool {
        if m.waterlogged && self.shape != 0 && self.shape == m.shape {
            return true;
        }
        let Some(water) = m.pure_water.or(m.waterlogged.then_some(true)) else {
            return false;
        };
        g.camera.forward().into_iter().enumerate().all(|(axis, d)| {
            if d == 0. {
                return true;
            }
            let mut q = p;
            q[axis] -= d.signum() as i64;
            g.lookup(q).is_some_and(|other| {
                let neighbor = &g.models[other];
                neighbor.pure_water == Some(water) || water && neighbor.waterlogged
            })
        })
    }

    // A common wet footprint certifies that every intersected owner and
    // its neighbors inside the region are sources. Only the entry walls
    // can contribute water. Submit those before retiring rays in model gaps.
    pub(super) fn water<'a>(
        &mut self,
        g: &Grid<'a>,
        s: &mut Stats,
        surfaces: &mut surfaces::Cache<'a>,
    ) {
        self.active.fill(u32::MAX);
        let region = &g.scene.regions[0];
        let lo = region.origin;
        let hi = region.max_exclusive().unwrap().map(|v| v - 1);
        let d = g.camera.forward();
        let center = [
            self.origin[0] + (self.w - 1) as f64 * 0.5,
            self.origin[1] + (self.h - 1) as f64 * 0.5,
        ];
        let o: Point = std::array::from_fn(|j| g.camera.ray_origin_component(j, center) - 0.5);
        let r: Point = std::array::from_fn(|j| {
            0.5 + 3. * g.margin
                + (g.camera.right()[j].abs() * (self.w - 1) as f64
                    + g.camera.up()[j].abs() * (self.h - 1) as f64)
                    * 0.5
                    / g.camera.scale()
        });
        let wall: Pos = std::array::from_fn(|j| if d[j] > 0. { lo[j] } else { hi[j] });
        let interval = |j: usize, c: i64| {
            let t = c as f64 - o[j];
            let a = (t - r[j]) / d[j];
            let b = (t + r[j]) / d[j];
            [a.min(b), a.max(b)]
        };
        let range = |j: usize, [t, u]: [f64; 2]| {
            let a = o[j] + d[j] * t;
            let b = o[j] + d[j] * u;
            lo[j].max((a.min(b) - r[j]).ceil() as i64)..=hi[j].min((a.max(b) + r[j]).floor() as i64)
        };
        for j in 0..3 {
            if d[j] == 0. {
                continue;
            }
            let mut a = (j + 1) % 3;
            let mut b = (j + 2) % 3;
            if d[a].abs() < d[b].abs() {
                std::mem::swap(&mut a, &mut b);
            }
            let mut p = wall;
            let span = interval(j, wall[j]);
            for row in range(a, span) {
                p[a] = row;
                let clipped = if d[a] == 0. {
                    span
                } else {
                    let t = interval(a, row);
                    [span[0].max(t[0]), span[1].min(t[1])]
                };
                for col in range(b, clipped) {
                    p[b] = col;
                    if (0..j).any(|k| d[k] != 0. && p[k] == wall[k]) {
                        continue;
                    }
                    let Some(id) = g.lookup(p) else { continue };
                    if g.models[id].shape != self.shape {
                        continue;
                    }
                    let edges = (0..3).fold(0, |mask, k| {
                        mask * 4 + usize::from(p[k] == lo[k]) + 2 * usize::from(p[k] == hi[k])
                    });
                    s.cells += 1;
                    let (faces, rejected) = surfaces.faces(g, p, Some(edges));
                    if self.reverse {
                        self.draw_faces::<false, true>(
                            g,
                            p,
                            id,
                            u64::MAX,
                            s,
                            faces,
                            rejected,
                            true,
                        );
                    } else {
                        self.draw_faces::<false, false>(
                            g,
                            p,
                            id,
                            u64::MAX,
                            s,
                            faces,
                            rejected,
                            true,
                        );
                    }
                }
            }
        }
    }
}
