use super::geometry::{bounds, quad_bounds};
use super::project::{QuadPoint, QuadRender, QuadTable, Triangle};
pub(super) use blockscope_scene::worker_count;

#[derive(Clone, Copy, Debug)]
pub(super) struct TileJob {
    pub(super) index: usize,
    pub(super) x0: u32,
    pub(super) y0: u32,
    pub(super) width: u32,
    pub(super) height: u32,
}

pub(super) fn tile_jobs(width: u32, height: u32, tile_size: u32) -> Vec<TileJob> {
    let tiles_x = width.div_ceil(tile_size);
    let tiles_y = height.div_ceil(tile_size);
    let mut jobs = Vec::with_capacity((tiles_x * tiles_y) as usize);

    for tile_y in 0..tiles_y {
        for tile_x in 0..tiles_x {
            let x0 = tile_x * tile_size;
            let y0 = tile_y * tile_size;
            jobs.push(TileJob {
                index: jobs.len(),
                x0,
                y0,
                width: tile_size.min(width - x0),
                height: tile_size.min(height - y0),
            });
        }
    }

    jobs
}

/// Per-tile candidate lists.
///
/// The lists are reused across streamed chunks: clearing a list keeps its
/// allocation, so a streamed render does not allocate a thousand small vectors
/// for every mesh chunk.
pub(super) struct BinSet {
    // Slot zero stays empty. Reuse lists by order of first touch, so a
    // worker moving across the image only retains one batch of tile lists.
    slots: Vec<u32>,
    used: usize,
    bins: Vec<Vec<u32>>,
    rows: std::ops::Range<u32>,
    tiles_x: u32,
    tile_size: u32,
    width: f64,
    height: f64,
}

impl BinSet {
    pub(super) fn new(width: u32, height: u32, tile_size: u32) -> Self {
        Self::window(width, height, tile_size, 0..height.div_ceil(tile_size))
    }
    pub(super) fn window(
        width: u32,
        height: u32,
        tile_size: u32,
        rows: std::ops::Range<u32>,
    ) -> Self {
        let tiles_x = width.div_ceil(tile_size);
        let count = tiles_x as usize * rows.len();
        let sparse = u32::try_from(count).is_ok();
        Self {
            slots: vec![0; if sparse { count } else { 0 }],
            bins: vec![Vec::new(); if sparse { 1 } else { count }],
            used: 0,
            rows,
            tiles_x,
            tile_size,
            width: f64::from(width),
            height: f64::from(height),
        }
    }

    pub(super) fn clear(&mut self) {
        let active = if self.slots.is_empty() {
            &mut self.bins[..]
        } else {
            self.slots.fill(0);
            &mut self.bins[1..=self.used]
        };
        for bin in active {
            bin.clear();
            // A few tiles can accumulate very large candidate lists. Keep a
            // bounded amount of capacity so the reused pool does not pin the
            // peak of an earlier chunk for the rest of the render.
            if bin.capacity() > 4096 {
                bin.shrink_to(128);
            }
        }
        self.used = 0;
    }

    pub(super) fn len(&self) -> usize {
        self.tiles_x as usize * self.rows.len()
    }

    pub(super) fn is_empty(&self, index: usize) -> bool {
        let i = index - (self.rows.start * self.tiles_x) as usize;
        // A sparse slot is assigned only when the first index is appended.
        match self.slots.get(i) {
            Some(&slot) => slot == 0,
            None => self.bins[i].is_empty(),
        }
    }

    pub(super) fn get(&self, index: usize) -> &[u32] {
        let i = index - (self.rows.start * self.tiles_x) as usize;
        &self.bins[self.slots.get(i).map_or(i, |&slot| slot as usize)]
    }

    /// Append the quads in `quads` to their tile bins. `start` is the index of
    /// the first quad in the full projected table.
    pub(super) fn push_quads<P: QuadPoint>(&mut self, quads: &[QuadRender<P>], start: usize) {
        for (offset, quad) in quads.iter().enumerate() {
            let bbox = quad_bounds(&quad.points.map(QuadPoint::to_f64));
            self.push_bounds(bbox, (start + offset) as u32);
        }
    }

    pub(super) fn push_triangles(&mut self, triangles: &[Triangle], camera: &crate::Camera) {
        for (index, triangle) in triangles.iter().enumerate() {
            let (points, _) = triangle.cpu_geometry(camera);
            self.push_bounds(bounds(&points), index as u32);
        }
    }

    #[inline]
    pub(super) fn push_bounds(&mut self, bbox: [f64; 4], index: u32) -> usize {
        let Some(rect) = Self::tile_rect(bbox, self.width, self.height, self.tile_size) else {
            return 0;
        };
        self.push_rect(rect, index)
    }

    #[inline]
    pub(super) fn tile_rect(
        bbox: [f64; 4],
        width: f64,
        height: f64,
        tile_size: u32,
    ) -> Option<[u32; 4]> {
        if bbox[2] < 0.0 || bbox[0] >= width || bbox[3] < 0.0 || bbox[1] >= height {
            return None;
        }

        // A saturating cast floors nonnegative screen coordinates and clips
        // negatives to zero. A power-of-two grid needs only the high bits;
        // even u32::MAX is at least as far out as the last pixel of the image.
        Some(if tile_size.is_power_of_two() {
            let shift = tile_size.trailing_zeros();
            bbox.map(|v| (v as u32) >> shift)
        } else {
            bbox.map(|v| (v / f64::from(tile_size)) as u32)
        })
    }

    #[inline]
    pub(super) fn push_rect(
        &mut self,
        [min_x, min_y, max_x, max_y]: [u32; 4],
        index: u32,
    ) -> usize {
        let end_x = max_x.saturating_add(1).min(self.tiles_x);
        let end_y = max_y.saturating_add(1).min(self.rows.end);
        for tile_y in min_y.max(self.rows.start)..end_y {
            let row = ((tile_y - self.rows.start) * self.tiles_x) as usize;
            let range = row + min_x as usize..row + end_x as usize;
            if self.slots.is_empty() {
                for bin in &mut self.bins[range] {
                    bin.push(index);
                }
                continue;
            }
            for slot in &mut self.slots[range] {
                if *slot == 0 {
                    self.used += 1;
                    if self.used == self.bins.len() {
                        self.bins.push(Vec::new());
                    }
                    *slot = self.used as u32;
                }
                self.bins[*slot as usize].push(index);
            }
        }
        // Convert before half occupancy: the old and new headers briefly coexist.
        if self.used > self.slots.len() / 4 {
            self.make_dense();
        }
        (end_x - min_x) as usize * end_y.saturating_sub(min_y.max(self.rows.start)) as usize
    }

    #[cold]
    fn make_dense(&mut self) {
        // A growing sparse table can now reserve more headers than a direct
        // table. Move each list once; untouched tiles all take the empty slot.
        self.bins = std::mem::take(&mut self.slots)
            .into_iter()
            .map(|slot| std::mem::take(&mut self.bins[slot as usize]))
            .collect();
        self.used = 0;
    }
}

/// Group quads by the tiles their screen bounds cover, so each tile only visits
/// candidates that can actually write a fragment.
pub(super) fn bin_quads(table: &QuadTable, width: u32, height: u32, tile_size: u32) -> BinSet {
    let mut bins = BinSet::new(width, height, tile_size);
    match table {
        QuadTable::Planar(_) => unreachable!("streaming bins are built during projection"),
        QuadTable::Exact(quads) => bins.push_quads(quads, 0),
        QuadTable::Fast(quads) => bins.push_quads(quads, 0),
    }
    bins
}

/// Group translucent triangles by tile; only these need per-tile sorting.
pub(super) fn bin_triangles(
    triangles: &[Triangle],
    width: u32,
    height: u32,
    tile_size: u32,
    camera: &crate::Camera,
) -> BinSet {
    let mut bins = BinSet::new(width, height, tile_size);
    bins.push_triangles(triangles, camera);
    bins
}

/// Pick a tile size that leaves enough independent tiles to balance workers.
///
/// Tiling does not change the output: every pixel sees the same candidate
/// quads in the same order. But the configured 64px tile leaves only 16 tiles
/// at 256x256, so with 12 workers the slowest runs two tiles while the rest
/// idle. Target a fixed 1024 tiles so statistics stay independent of the
/// thread count, and never exceed the configured size. At a 1024x1024 internal
/// image this yields 32px tiles, which measured faster than 64px; at
/// 2048x2048 it keeps 64px tiles, which measured faster than 32px.
pub(super) fn effective_tile_size(width: u32, height: u32, requested: u32) -> u32 {
    let requested = requested.max(1);
    let pixels = f64::from(width) * f64::from(height);
    let side = (pixels / 1024.0).sqrt().ceil() as u32;
    let floor = requested.min(8);

    side.clamp(floor, requested)
}

#[cfg(test)]
mod band_tests {
    use super::*;
    use blockscope_mesh::RenderLayer;

    #[test]
    fn dense_bins_need_only_one_header_per_tile() {
        for size in [4, 8, 64] {
            let mut bins = BinSet::window(13 * size, 9 * size, size, 2..9);
            let count = bins.len();
            for i in (0..count).rev() {
                let x = ((i % 13) as u32 * size) as f64;
                let y = ((i / 13 + 2) as u32 * size) as f64;
                bins.push_bounds([x, y, x, y], i as u32);
            }
            bins.push_bounds([0., 0., 4096., 4096.], 999);
            for i in 0..count {
                assert_eq!(bins.get(26 + i), &[i as u32, 999]);
            }
            let headers = bins.bins.capacity() * size_of::<Vec<u32>>()
                + bins.slots.capacity() * size_of::<u32>();
            assert!(
                headers <= count * size_of::<Vec<u32>>(),
                "{headers} bytes for {count} tiles"
            );
            bins.clear();
            assert!((26..26 + count).all(|i| bins.is_empty(i)));
        }
    }

    #[test]
    fn closed_edges_and_clipped_records_keep_order_in_partial_tiles() {
        for size in [7, 64] {
            let width = 2 * size + 1;
            let edge = f64::from(size);
            let below = edge.next_down();
            let mut bins = BinSet::window(width, width, size, 1..3);
            bins.push_bounds([-1.0, below, below, edge], 7);
            bins.push_bounds([edge, edge, 2.0 * edge, 2.0 * edge], 8);
            bins.push_bounds([-1.0, edge, f64::MAX, f64::MAX], 9);
            bins.push_bounds([f64::from(width), edge, f64::MAX, f64::MAX], 10);
            assert_eq!(bins.get(3), &[7, 9]);
            assert_eq!(bins.get(6), &[9]);
            for tile in [4, 5, 7, 8] {
                assert_eq!(bins.get(tile), &[8, 9]);
            }
        }
    }

    #[test]
    fn band_bins_keep_only_active_tile_rows() {
        let quad = QuadRender {
            plane: 0,
            points: [
                [0., 0., 0.],
                [8192., 0., 0.],
                [8192., 4096., 0.],
                [0., 4096., 0.],
            ],
            color: [255; 4],
            shade: 1.,
            ao: [3; 4],
            uvs: [[0; 2]; 4],
            texture: 0,
            layer: RenderLayer::Opaque,
        };
        let mut bins = BinSet::window(8192, 4096, 64, 19..20);
        bins.push_quads(&vec![quad; 4096], 0);
        assert_eq!(bins.len(), 128);
        assert_eq!(bins.get(19 * 128 + 76), &(0..4096).collect::<Vec<_>>());
    }
}
