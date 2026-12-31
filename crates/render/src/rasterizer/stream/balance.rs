use super::{
    ChunkPart, PixelCounters, QuadPoint, QuadRender, QuadTable, TileBuffer, TileCounters, Workers,
};
use std::sync::atomic::{AtomicUsize, Ordering};

impl super::StreamingRenderer<'_> {
    pub(super) fn render_tiles(&self, parts: &[ChunkPart], touched: &[usize]) {
        let load = |i| parts.iter().map(|p| p.bins.get(i).len()).sum::<usize>();
        let total = touched.iter().copied().map(load).sum::<usize>();
        // Split only when a single bin has several workers' worth of work.
        // Small bins cost less to render than to scan on multiple workers.
        let share = total.div_ceil(self.threads).max(2048);
        // Adjacent tiles can all be expensive. Claim one at a time so a
        // slower worker cannot end up holding a long run at the barrier.
        let cursor = AtomicUsize::new(0);
        let lanes = vec![(); self.threads.min(touched.len())];
        self.workers.for_each(&lanes, |_| {
            while let Some(&i) = touched.get(cursor.fetch_add(1, Ordering::Relaxed)) {
                let count = (load(i) / share).min(4);
                super::render_parts_tile(
                    &self.tiles,
                    parts,
                    i,
                    self.options,
                    self.textures,
                    &self.camera,
                    (count > 1).then_some((&self.workers, count)),
                );
            }
        });
    }
}

// Workers own disjoint pixel rows and visit each row's faces in submission order.
pub(super) fn split_tile(
    tile: TileBuffer<'_>,
    parts: &[ChunkPart],
    index: usize,
    workers: &Workers,
    count: usize,
) {
    split_rows(tile, workers, count, |strip| {
        for part in parts {
            let bin = part.bins.get(index);
            match &part.quads {
                QuadTable::Planar(quads) => {
                    for &index in bin {
                        strip.rasterize_quad(&quads.get(index));
                    }
                }
                QuadTable::Exact(quads) => draw(strip, bin, quads),
                QuadTable::Fast(quads) => draw(strip, bin, quads),
            }
        }
    });
}

pub(super) fn split_rows(
    tile: TileBuffer<'_>,
    workers: &Workers,
    count: usize,
    draw: impl Fn(&mut TileBuffer<'_>) + Sync,
) {
    let width = tile.width as usize;
    let rows = (tile.height as usize).div_ceil(count);
    let mut jobs: Vec<_> = tile
        .colors
        .chunks_mut(rows * width)
        .zip(tile.depths.chunks_mut(rows * width))
        .enumerate()
        .map(|(i, (colors, depths))| {
            let counters = TileCounters {
                samples_enabled: tile.counters.samples_enabled,
                ..Default::default()
            };
            (tile.y0 + (i * rows) as u32, colors, depths, counters)
        })
        .collect();
    workers.for_each_mut(&mut jobs, |(y0, colors, depths, counters)| {
        let mut strip = TileBuffer {
            y0: *y0,
            height: (colors.len() / width) as u32,
            colors,
            depths,
            counters,
            ..tile
        };
        draw(&mut strip);
    });
    #[cfg(test)]
    {
        tile.counters.split_rows_jobs += jobs.len();
    }
    let mut samples = PixelCounters {
        samples: tile.counters.samples,
    };
    for (_, _, _, counters) in jobs {
        tile.counters.pixels_tested += counters.pixels_tested;
        tile.counters.pixels_written += counters.pixels_written;
        samples.add(&counters.samples);
    }
    tile.counters.samples = samples.samples;
}

fn draw<P: QuadPoint>(strip: &mut TileBuffer<'_>, bin: &[u32], quads: &[QuadRender<P>]) {
    // Even the conservative fallback only scans floor(min_y)..=ceil(max_y).
    let above = f64::from(strip.y0) - 1.;
    let below = f64::from(strip.y0 + strip.height);
    for &i in bin {
        let quad = &quads[i as usize];
        if quad.points.iter().all(|p| p.to_f64()[1] <= above)
            || quad.points.iter().all(|p| p.to_f64()[1] >= below)
        {
            continue;
        }
        strip.rasterize_quad(quad);
    }
}
