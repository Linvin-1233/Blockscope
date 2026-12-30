use super::*;

struct Fragment {
    depth: f64,
    color: [f32; 4],
    additive: bool,
    triangle: usize,
}

pub(super) struct Samples {
    lists: Vec<Vec<Fragment>>,
    triangle: usize,
}

impl Samples {
    pub(super) fn push(&mut self, index: usize, depth: f64, color: [f32; 4], additive: bool) {
        self.lists[index].push(Fragment {
            depth,
            color,
            additive,
            triangle: self.triangle,
        });
    }
}

impl TileBuffer<'_> {
    pub(in crate::rasterizer) fn draw_glass(&mut self, visible: &mut [(usize, &Triangle)]) {
        if visible.len() < 2 || !visible.iter().any(|(_, t)| t.large) {
            visible.sort_unstable_by(|(i, a), (j, b)| {
                b.depth_key.total_cmp(&a.depth_key).then_with(|| i.cmp(j))
            });
            for (_, t) in visible {
                let (points, plane) = t.cpu_geometry(self.camera);
                self.rasterize_triangle::<true>(
                    &points,
                    &t.colors(),
                    &t.uvs(),
                    t.texture,
                    RenderLayer::Translucent,
                    plane,
                );
            }
            return;
        }
        // Limit scratch space even when the spill reader returns a deep tile.
        // Each triangle contributes at most one fragment per sample.
        let width = self.width as usize;
        let limit = (65536 / visible.len()).max(1);
        let mut samples = Samples {
            lists: Vec::new(),
            triangle: 0,
        };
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

    fn draw_samples(&mut self, visible: &[(usize, &Triangle)], samples: &mut Samples) {
        samples.lists.resize_with(self.colors.len(), Vec::new);
        for (i, &(_, t)) in visible.iter().enumerate() {
            samples.triangle = i;
            let (points, plane) = t.cpu_geometry(self.camera);
            if self.counters.samples_enabled {
                self.rasterize_triangle_impl::<true, true>(
                    &points,
                    &t.colors(),
                    &t.uvs(),
                    t.texture,
                    RenderLayer::Translucent,
                    plane,
                    Some(samples),
                );
            } else {
                self.rasterize_triangle_impl::<true, false>(
                    &points,
                    &t.colors(),
                    &t.uvs(),
                    t.texture,
                    RenderLayer::Translucent,
                    plane,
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
