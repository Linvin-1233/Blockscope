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
    bins: Vec<Vec<u32>>,
    rows: std::ops::Range<u32>,
    tiles_x: u32,
    tile_size: f64,
    width: f64,
    height: f64,
    max_tile_x: f64,
    max_tile_y: f64,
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
        let tiles_y = height.div_ceil(tile_size);
        Self {
            rows: rows.clone(),
            bins: vec![Vec::new(); tiles_x as usize * rows.len()],
            tiles_x,
            tile_size: f64::from(tile_size),
            width: f64::from(width),
            height: f64::from(height),
            max_tile_x: f64::from(tiles_x - 1),
            max_tile_y: f64::from(tiles_y - 1),
        }
    }

    pub(super) fn clear(&mut self) {
        for bin in &mut self.bins {
            bin.clear();
            // A few tiles can accumulate very large candidate lists. Keep a
            // bounded amount of capacity so the reused pool does not pin the
            // peak of an earlier chunk for the rest of the render.
            if bin.capacity() > 256 {
                bin.shrink_to(128);
            }
        }
    }

    pub(super) fn len(&self) -> usize {
        self.bins.len()
    }

    pub(super) fn is_empty(&self, index: usize) -> bool {
        self.get(index).is_empty()
    }

    pub(super) fn get(&self, index: usize) -> &[u32] {
        &self.bins[index - (self.rows.start * self.tiles_x) as usize]
    }

    /// Append the quads in `quads` to their tile bins. `start` is the index of
    /// the first quad in the full projected table.
    pub(super) fn push_quads<P: QuadPoint>(&mut self, quads: &[QuadRender<P>], start: usize) {
        for (offset, quad) in quads.iter().enumerate() {
            let bbox = quad_bounds(&quad.points.map(QuadPoint::to_f64));
            if bbox[2] < 0.0 || bbox[0] >= self.width || bbox[3] < 0.0 || bbox[1] >= self.height {
                continue;
            }
            let min_x = (bbox[0] / self.tile_size)
                .floor()
                .clamp(0.0, self.max_tile_x) as u32;
            let max_x = (bbox[2] / self.tile_size)
                .floor()
                .clamp(0.0, self.max_tile_x) as u32;
            let min_y = (bbox[1] / self.tile_size)
                .floor()
                .clamp(0.0, self.max_tile_y) as u32;
            let max_y = (bbox[3] / self.tile_size)
                .floor()
                .clamp(0.0, self.max_tile_y) as u32;
            let index = (start + offset) as u32;

            for tile_y in min_y.max(self.rows.start)..(max_y + 1).min(self.rows.end) {
                for tile_x in min_x..=max_x {
                    self.bins[((tile_y - self.rows.start) * self.tiles_x + tile_x) as usize]
                        .push(index);
                }
            }
        }
    }

    pub(super) fn push_triangles(&mut self, triangles: &[Triangle], camera: &crate::Camera) {
        for (index, triangle) in triangles.iter().enumerate() {
            let (points, _) = triangle.cpu_geometry(camera);
            let bbox = bounds(&points);
            if bbox[2] < 0.0 || bbox[0] >= self.width || bbox[3] < 0.0 || bbox[1] >= self.height {
                continue;
            }
            let min_x = (bbox[0] / self.tile_size)
                .floor()
                .clamp(0.0, self.max_tile_x) as u32;
            let max_x = (bbox[2] / self.tile_size)
                .floor()
                .clamp(0.0, self.max_tile_x) as u32;
            let min_y = (bbox[1] / self.tile_size)
                .floor()
                .clamp(0.0, self.max_tile_y) as u32;
            let max_y = (bbox[3] / self.tile_size)
                .floor()
                .clamp(0.0, self.max_tile_y) as u32;

            for tile_y in min_y.max(self.rows.start)..(max_y + 1).min(self.rows.end) {
                for tile_x in min_x..=max_x {
                    self.bins[((tile_y - self.rows.start) * self.tiles_x + tile_x) as usize]
                        .push(index as u32);
                }
            }
        }
    }
}

/// Group quads by the tiles their screen bounds cover, so each tile only visits
/// candidates that can actually write a fragment.
pub(super) fn bin_quads(table: &QuadTable, width: u32, height: u32, tile_size: u32) -> BinSet {
    let mut bins = BinSet::new(width, height, tile_size);
    match table {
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
