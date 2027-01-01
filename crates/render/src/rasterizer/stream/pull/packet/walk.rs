use super::*;
impl Packet {
    pub(super) fn blocks<'a>(
        &mut self,
        g: &Grid<'a>,
        s: &mut Stats,
        surfaces: &mut surfaces::Cache<'a>,
    ) {
        let (w, h, xy) = (self.w, self.h, self.origin);
        let d = g.camera.forward();
        let a = g.axis;
        let u = (a + 1) % 3;
        let v = (a + 2) % 3;
        let step = d[a].signum() as i64;
        let center = [xy[0] + (w - 1) as f64 * 0.5, xy[1] + (h - 1) as f64 * 0.5];
        let o: Point = std::array::from_fn(|j| g.camera.ray_origin_component(j, center));
        let right = g.camera.right();
        let up = g.camera.up();
        let span = |x: f64, y: f64| {
            (x.abs() * (w - 1) as f64 + y.abs() * (h - 1) as f64) * 0.5 / g.camera.scale()
        };
        let radius = self.radius;
        let footprint = self
            .shape
            .checked_sub(1)
            .and_then(|i| g.footprints.get(i as usize));
        let offsets: &[u64] = if let Some(table) = footprint {
            &table.offsets
        } else if radius == [0.50001; 3] {
            &g.offsets
        } else {
            g.extended.as_deref().unwrap_or(&g.offsets)
        };
        let masked = w == 1
            && h == 1
            && (self.shape != 0 || g.single_fraction > 0.)
            && g.margin < 0.01
            && !self.reverse;
        let r: Point = std::array::from_fn(|j| span(right[j], up[j]) + radius[j] - 0.5 + g.margin);
        let mut min = g.scene.bounds.min;
        let mut end = g.scene.bounds.max_exclusive;
        end[1] -= i64::from(self.sky);
        min[a] = self.span[0];
        end[a] = self.span[1];
        if let Some(table) = footprint.filter(|_| masked) {
            // Whole-cell translation preserves phase. Bound the drift from
            // the nearest integer slope across every slice, including roundoff
            // in the original multiply and add. An empty stripe rules out
            // all owners regardless of the other transverse coordinate.
            for (j, bits) in [u, v].into_iter().zip(table.stripes) {
                if bits == u32::MAX {
                    continue;
                }
                let slope = g.slope[j];
                let t = min[a].unsigned_abs().max(end[a].unsigned_abs()) as f64;
                let drift = t * (slope - slope.round()).abs()
                    + 32. * f64::EPSILON * (1. + t + o[j].abs() + o[a].abs());
                let x = o[j] + (0.5 - o[a]) * slope;
                let bin = (x * N as f64).floor();
                let stripe = bin as i64 as usize & (N - 1);
                if (x - (bin + 0.5) / N as f64).abs() + drift < 0.5 / N as f64
                    && stripe < table.offsets.len()
                    && bits & (1 << stripe) == 0
                {
                    return;
                }
            }
        }
        let mut near = f64::NEG_INFINITY;
        let mut far = f64::INFINITY;
        for j in 0..3 {
            let lo = min[j] as f64 - o[j] - r[j];
            let hi = end[j] as f64 - o[j] + r[j];
            if d[j] == 0. {
                if lo > 0. || hi < 0. {
                    return;
                }
                continue;
            }
            let (b, c) = (lo / d[j], hi / d[j]);
            near = near.max(b.min(c));
            far = far.min(b.max(c));
        }
        if near > far {
            return;
        }
        let start = if self.reverse { far } else { near };
        let step = if self.reverse { -step } else { step };
        let mut z =
            ((o[a] + start * d[a] - step as f64 * r[a]).floor() as i64).clamp(min[a], end[a] - 1);
        let width = |j: usize| {
            span(right[j] - g.slope[j] * right[a], up[j] - g.slope[j] * up[a])
                + radius[j]
                + g.slope[j].abs() * radius[a]
                + 3. * g.margin
        };
        let (rx, ry) = (width(u), width(v));
        let beam = footprint.filter(|_| !masked && !self.reverse && rx < 4. && ry < 4.);
        if let Some(table) = beam {
            self.start_beam(g, table);
            if self.lanes.is_empty() {
                return;
            }
        }
        if self.reverse {
            self.active[..h].fill(0);
            for &k in &self.overflow {
                self.active[k / w] |= 1 << (k % w);
            }
        } else if beam.is_none() {
            self.active[..h].fill(u32::MAX);
        }
        let columns = g.columns.as_ref().filter(|_| !self.reverse);
        let direction = step >> 1;
        let occupied = if step > 0 {
            self.occupied
        } else {
            self.occupied.reverse_bits()
        };
        let mut gap = if columns.is_some() || occupied == u32::MAX {
            i64::MAX
        } else {
            i64::MIN
        };
        let b = 2usize.wrapping_sub(a);
        let range = |j: usize| {
            let r = if j == u { rx } else { ry };
            ((o[j] - r + 0.5).floor() as i64).max(min[j])
                ..=((o[j] + r - 0.5).floor() as i64).min(end[j] - 1)
        };
        if columns.is_some() {
            self.coverage.reset(g, range(b), range(1));
        }
        {
            while z >= min[a] && z < end[a] {
                // In travel order both directions advance towards larger
                // layer numbers. Seek once per occupied run, including
                // when scene clipping starts the ray in the middle of air.
                let layer = z ^ direction;
                if layer >= gap {
                    let word = occupied.rotate_right((layer >> 2) as u32);
                    let empty = word.trailing_zeros();
                    let start = (layer & !3) + i64::from(empty) * 4;
                    gap = start + i64::from(word.rotate_right(empty).trailing_ones()) * 4;
                    if empty != 0 {
                        z = start ^ direction;
                        continue;
                    }
                }
                let dz = z as f64 + 0.5 - o[a];
                let nearest = (dz * step as f64 - r[a] - 0.5) / d[a].abs() - g.depth_pad;
                if self.reverse {
                    if -nearest < near {
                        break;
                    }
                    if d[a].abs() == 1. && radius[a] <= 0.50001 {
                        self.flush(g, -nearest + g.margin + 0.00001);
                    } else if z & 3 == 0 {
                        self.flush(g, -nearest + 3. * radius.iter().sum::<f64>());
                    }
                } else if nearest > far || (self.remaining == 0 && nearest > self.limit + 0.00001) {
                    break;
                }
                s.layers += 1;
                let x = o[u] + dz * g.slope[u];
                let y = o[v] + dz * g.slope[v];
                let mut p = [0; 3];
                p[a] = z;
                let mut skip = 1;
                if let Some(cols) = columns {
                    skip = self.slab(g, cols, range(b), range(1), z, step, nearest, s, surfaces);
                } else if masked {
                    let ix = (x * N as f64).floor() as i64;
                    let iy = (y * N as f64).floor() as i64;
                    let phase = (ix as usize & (N - 1)) + N * (iy as usize & (N - 1));
                    let bin = g.bins.index(phase);
                    let mut slots = if let Some(table) = footprint {
                        offsets.get(bin).copied().unwrap_or(table.union)
                    } else {
                        offsets[phase]
                    };
                    if (slots as i64) < 0 {
                        skip = -(slots as i64);
                        slots = 0;
                    }
                    while slots != 0 {
                        let slot = slots.trailing_zeros() as usize;
                        slots &= slots - 1;
                        let c = ix.div_euclid(N as i64) + (slot % 7) as i64 - 3;
                        let b = iy.div_euclid(N as i64) + (slot / 7) as i64 - 3;
                        let p = match a {
                            0 => [z, c, b],
                            1 => [b, z, c],
                            _ => [c, b, z],
                        };
                        s.cells += 1;
                        let Some(id) = g.lookup(p) else { continue };
                        let m = &g.models[id];
                        if !m.in_grid {
                            continue;
                        }
                        let mask = if m.masked {
                            g.bins.faces(m.masks, slot, bin)
                        } else {
                            u64::MAX
                        };
                        if mask != 0 {
                            self.cell::<true>(g, p, id, mask, s, surfaces);
                        }
                    }
                } else {
                    // Once a hit is in front of the entire slice, later
                    // triangles cannot win this sample, even on a tie.
                    if beam.is_none() && !self.reverse && w > 1 && self.remaining < w * h {
                        self.retire(nearest);
                    }
                    let x0 = ((x - rx + 0.5).floor() as i64).max(min[u]);
                    let x1 = ((x + rx - 0.5).floor() as i64).min(end[u] - 1);
                    let y0 = ((y - ry + 0.5).floor() as i64).max(min[v]);
                    let y1 = ((y + ry - 0.5).floor() as i64).min(end[v] - 1);
                    if let Some(table) = beam {
                        let (mut cells, masks, next) =
                            self.candidates(g, table, z, layer, nearest, [x0, x1, y0, y1]);
                        if next == i64::MAX {
                            break;
                        }
                        skip = next - layer;
                        while cells != 0 {
                            let i = cells.trailing_zeros() as usize;
                            cells &= cells - 1;
                            p[u] = x0 + (i % 8) as i64;
                            p[v] = y0 + (i / 8) as i64;
                            s.cells += 1;
                            if let Some(id) = g.lookup(p)
                                && g.models[id].in_grid
                            {
                                let mask = if g.models[id].shape == self.shape {
                                    masks[i]
                                } else {
                                    u64::MAX
                                };
                                self.cell::<false>(g, p, id, mask, s, surfaces);
                            }
                        }
                    } else {
                        for b in y0..=y1 {
                            p[v] = b;
                            for c in x0..=x1 {
                                p[u] = c;
                                s.cells += 1;
                                if let Some(id) = g.lookup(p)
                                    && g.models[id].in_grid
                                {
                                    self.cell::<false>(g, p, id, u64::MAX, s, surfaces);
                                }
                            }
                        }
                    }
                }
                if self.next == 0 {
                    self.certify(g, nearest, s);
                }
                z += step * skip;
                if columns.is_none() {
                    z = g.space.next(z, step);
                }
            }
        }
    }
}
