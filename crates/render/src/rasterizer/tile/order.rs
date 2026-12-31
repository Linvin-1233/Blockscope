use super::*;

const MAX_FRAGMENTS: usize = 65536;

struct Fragment {
    depth: f64,
    color: [f32; 4],
    additive: bool,
    triangle: usize,
}

#[derive(Default)]
pub(in crate::rasterizer) struct Samples {
    lists: Vec<Vec<Fragment>>,
    triangle: usize,
    collected: Vec<(usize, Fragment)>,
    collecting: bool,
}

impl Samples {
    // Stream one triangle at a time when even one tile row exceeds the
    // geometry budget. Each touched sample has at most one new fragment.
    pub(in crate::rasterizer) fn collect(
        &mut self,
        tile: &mut TileBuffer<'_>,
        t: &Triangle,
        mut emit: impl FnMut(usize, f64, [f32; 4]),
    ) {
        self.collect_pass(tile, t, |i, d, c, additive| {
            debug_assert!(!additive);
            emit(i, d, c);
        });
    }

    pub(in crate::rasterizer) fn collect_pass(
        &mut self,
        tile: &mut TileBuffer<'_>,
        t: &Triangle,
        mut emit: impl FnMut(usize, f64, [f32; 4], bool),
    ) {
        self.collecting = true;
        let (points, plane) = t.cpu_geometry(tile.camera);
        tile.rasterize_triangle_impl::<true, true, false>(
            &points,
            &t.colors(),
            &t.uvs(),
            t.texture,
            RenderLayer::Translucent,
            plane,
            t.sampling,
            Some(self),
        );
        self.collecting = false;
        for (i, hit) in self.collected.drain(..) {
            emit(i, hit.depth, hit.color, hit.additive);
        }
    }

    pub(super) fn push(&mut self, index: usize, depth: f64, color: [f32; 4], additive: bool) {
        // Both tile sorting and row replay must ignore invisible coverage.
        // Additive passes use RGB even when their source alpha is zero.
        if !contributes(color[3], additive) {
            return;
        }
        let fragment = Fragment {
            depth,
            color,
            additive,
            triangle: self.triangle,
        };
        if self.collecting {
            self.collected.push((index, fragment));
        } else {
            self.lists[index].push(fragment);
        }
    }
}

impl TileBuffer<'_> {
    pub(in crate::rasterizer) fn draw_glass(&mut self, visible: &mut [(usize, &Triangle)]) {
        if visible.len() < 2
            || !visible.iter().any(|(_, t)| t.large)
            || visible.iter().all(|(_, t)| {
                // Front-facing display strips can span many blocks but
                // have the same sorting key on every ray.
                t.sampling.filtered()
                    && t.cpu_geometry(self.camera).1.is_some_and(|p| {
                        self.camera.right()[p.axis()] == 0.
                            && self.camera.up()[p.axis()] == 0.
                            && p.depth(self.camera, [0., 0.]).to_bits() == t.depth_key.to_bits()
                    })
            })
        {
            Self::sort_glass(visible);
            self.draw_sorted_glass(visible);
            return;
        }
        // Limit scratch space even when the spill reader returns a deep tile.
        // Each triangle contributes at most one fragment per sample.
        let width = self.width as usize;
        let limit = (MAX_FRAGMENTS / visible.len()).max(1);
        let mut samples = Samples::default();
        // Small triangles rarely cover a whole tile. Bound the fragment
        // count by their clipped scan rectangles before replaying strips.
        if limit >= self.colors.len() || self.fits_tile(visible) {
            return self.draw_samples(visible, &mut samples);
        }
        let mut start = 0;
        while start < self.colors.len() {
            let x = start % width;
            let size = if limit < width {
                limit.min(width - x)
            } else {
                limit / width * width
            };
            let end = (start + size).min(self.colors.len());
            let mut tile = TileBuffer {
                x0: self.x0 + x as u32,
                y0: self.y0 + (start / width) as u32,
                width: width.min(size) as u32,
                height: (end - start).div_ceil(width) as u32,
                colors: &mut self.colors[start..end],
                depths: &mut self.depths[start..end],
                counters: self.counters,
                ..*self
            };
            tile.draw_samples(visible, &mut samples);
            start = end;
        }
    }

    pub(in crate::rasterizer) fn sort_glass(visible: &mut [(usize, &Triangle)]) {
        visible.sort_unstable_by(|(i, a), (j, b)| {
            b.depth_key.total_cmp(&a.depth_key).then_with(|| i.cmp(j))
        });
    }

    pub(in crate::rasterizer) fn draw_sorted_glass(&mut self, visible: &[(usize, &Triangle)]) {
        for (_, t) in visible {
            let (points, plane) = t.cpu_geometry(self.camera);
            self.rasterize_triangle::<true>(
                &points,
                &t.colors(),
                &t.uvs(),
                t.texture,
                RenderLayer::Translucent,
                plane,
                t.sampling,
            );
        }
    }

    fn fits_tile(&self, visible: &[(usize, &Triangle)]) -> bool {
        let mut total = 0_u64;
        for &(_, t) in visible {
            let points @ [a, b, c] = t.cpu_geometry(self.camera).0;
            let [x0, y0, x1, y1] = sample_bounds(&points, edge(a, b, c));
            let span = |lo: i32, hi: i32, start: u32, size: u32| {
                let lo = lo.max(start as i32);
                let hi = hi.min((start + size - 1) as i32);
                (i64::from(hi) + 1 - i64::from(lo)).max(0) as u64
            };
            total += span(x0, x1, self.x0, self.width) * span(y0, y1, self.y0, self.height);
            if total > MAX_FRAGMENTS as u64 {
                return false;
            }
        }
        true
    }

    fn draw_samples(&mut self, visible: &[(usize, &Triangle)], samples: &mut Samples) {
        samples.lists.resize_with(self.colors.len(), Vec::new);
        for (i, &(_, t)) in visible.iter().enumerate() {
            samples.triangle = i;
            let (points, plane) = t.cpu_geometry(self.camera);
            if self.counters.samples_enabled {
                self.rasterize_triangle_impl::<true, true, false>(
                    &points,
                    &t.colors(),
                    &t.uvs(),
                    t.texture,
                    RenderLayer::Translucent,
                    plane,
                    t.sampling,
                    Some(samples),
                );
            } else {
                self.rasterize_triangle_impl::<true, false, false>(
                    &points,
                    &t.colors(),
                    &t.uvs(),
                    t.texture,
                    RenderLayer::Translucent,
                    plane,
                    t.sampling,
                    Some(samples),
                );
            }
        }
        for (dst, list) in self.colors.iter_mut().zip(&mut samples.lists) {
            // A large face elsewhere in the tile must not reorder ordinary
            // glass. Both stable sorts start in submission order.
            if list.iter().any(|f| visible[f.triangle].1.large) {
                list.sort_by(|a, b| b.depth.total_cmp(&a.depth));
            } else {
                let key = |f: &Fragment| visible[f.triangle].1.depth_key;
                list.sort_by(|a, b| key(b).total_cmp(&key(a)));
            }
            for f in list.drain(..) {
                if f.additive {
                    blend_additive(dst, f.color);
                } else {
                    blend(dst, f.color);
                }
            }
        }
    }
}
