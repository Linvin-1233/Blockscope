mod store;
use super::*;
use crate::band::BandLayout;
use crate::band::{RowSink, Rows};
use crate::rasterizer::project::QuadPoint;
use std::ops::Range;
use std::time::Instant;
use store::Store;

pub struct BandResult {
    pub statistics: RenderStatistics,
    pub peak_pixel_bytes: usize,
    pub translucent_spilled: bool,
    pub spool_bytes: u64,
    pub opaque_capacity: usize,
    pub translucent_written: u64,
    pub translucent_read: u64,
    pub replayed_quads: u64,
    pub replay_time: Duration,
    pub encode_time: Duration,
}

pub struct BandRenderer<'a> {
    options: &'a RenderOptions,
    textures: Option<&'a TextureSet>,
    layout: BandLayout,
    camera: Camera,
    geometry: Store,
    translucent: TranslucentStore,
    stats: RenderStatistics,
    failure: Option<RenderError>,
    size: u32,
}

impl<'a> BandRenderer<'a> {
    pub fn new(
        scene: &Scene,
        options: &'a RenderOptions,
        textures: Option<&'a TextureSet>,
        rows: u32,
    ) -> Result<Self, RenderError> {
        let budget = std::env::var("BLOCKSCOPE_TRANSLUCENT_BUDGET")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_TRANSLUCENT_BUDGET);
        Self::with_budgets(
            scene,
            options,
            textures,
            rows,
            DEFAULT_TRANSLUCENT_BUDGET * Triangle::RECORD_BYTES,
            budget,
        )
    }
    pub fn with_budgets(
        scene: &Scene,
        options: &'a RenderOptions,
        textures: Option<&'a TextureSet>,
        rows: u32,
        spool_bytes: usize,
        translucent_budget: usize,
    ) -> Result<Self, RenderError> {
        let layout = BandLayout::new(options, rows)?;
        if options.backend != crate::RenderBackend::Cpu {
            return Err(RenderError::invalid("band-rows requires --backend cpu"));
        }
        let camera = Camera::new(&scene.bounds, options)?;
        let (w, h) = (options.internal_width(), options.internal_height());
        let size = effective_tile_size(w, h, options.tile_size);
        let (cols, lines) = (w.div_ceil(size), h.div_ceil(size));
        Ok(Self {
            options,
            textures,
            layout,
            size,
            geometry: Store::new(
                options.height.div_ceil(rows) as usize,
                options.precision,
                spool_bytes,
            ),
            translucent: TranslucentStore::new(translucent_budget, cols, lines, size, &camera),
            camera,
            failure: None,
            stats: RenderStatistics {
                width: options.width,
                height: options.height,
                supersample: options.supersample,
                internal_width: w,
                internal_height: h,
                tiles: u64::from(cols) * u64::from(lines),
                ..Default::default()
            },
        })
    }

    pub fn render_pages(&mut self, pages: &[MeshPage]) -> Result<(), RenderError> {
        if let Some(err) = &self.failure {
            return Err(err.clone());
        }
        let result = match self.options.precision {
            RenderPrecision::Exact => self.project::<[f64; 3]>(pages),
            RenderPrecision::Fast => self.project::<[f32; 3]>(pages),
        };
        self.failure = result.as_ref().err().cloned();
        result
    }

    fn project<P: QuadPoint>(&mut self, pages: &[MeshPage]) -> Result<(), RenderError> {
        let mut opaque = Vec::new();
        let mut trans = Vec::new();
        let rows = self.layout.rows * self.layout.factor;
        for page in pages {
            push_page_quads::<P>(
                page,
                &page.quads,
                &super::Projection {
                    camera: &self.camera,
                    options: self.options,
                    textures: self.textures,
                },
                &mut self.stats,
                &mut opaque,
                &mut trans,
                None,
            );
            for q in opaque.drain(..) {
                let bounds = crate::rasterizer::geometry::quad_bounds(&q.points.map(P::to_f64));
                if bounds[0] >= self.stats.internal_width as f64
                    || bounds[2] < 0.
                    || bounds[3] < 0.
                    || bounds[1] >= self.stats.internal_height as f64
                {
                    continue;
                }
                let first = bounds[1].floor() as u32 / rows;
                let last = (bounds[3].ceil() as u32).min(self.stats.internal_height - 1) / rows;
                self.geometry
                    .push(first as usize..last as usize + 1, &q)
                    .map_err(|e| RenderError::temp_storage(e.to_string()))?;
            }
            if !trans.is_empty() {
                self.translucent
                    .push_many(std::mem::take(&mut trans))
                    .map_err(storage_error)?;
            }
        }
        Ok(())
    }

    pub fn finish<S: RowSink>(mut self, mut sink: Rows<S>) -> Result<BandResult, RenderError> {
        if let Some(err) = self.failure {
            return Err(err);
        }
        if sink.layout() != self.layout {
            return Err(RenderError::invalid("band output layout mismatch"));
        }
        let o = self.options;
        let mipmaps = crate::rasterizer::MipmapCheck::new(self.textures);
        let (w, h) = (o.internal_width(), o.internal_height());
        let cols = w.div_ceil(self.size);
        let max_tiles = self
            .layout
            .bands()
            .map(|band| {
                let win = self.layout.samples(band);
                let rows = win.end.div_ceil(self.size) - win.start / self.size;
                (u64::from(cols) * u64::from(rows)) as usize
            })
            .max()
            .unwrap_or(0);
        let workers = Workers::new(worker_count(o.threads, max_tiles));
        let parts = self.translucent.finish().map_err(storage_error)?;
        let mut translucent_read = 0u64;
        let mut translucent_written = 0u64;
        let mut last_bucket = None;
        let opaque_capacity = self.geometry.capacity();
        let mut peak = 0;
        let mut pixel_counters = PixelCounters::default();
        let mut replay_time = Duration::ZERO;
        let mut encode_time = Duration::ZERO;
        for (i, band) in self.layout.bands().enumerate() {
            let start = Instant::now();
            let win = self.layout.samples(band.clone());
            let first = (win.start / self.size * cols) as usize;
            let tile_rows = win.start / self.size..win.end.div_ceil(self.size);
            let make_bins = || BinSet::window(w, h, self.size, tile_rows.clone());
            let tiles = active_tiles(o, self.size, win.clone());
            self.geometry
                .replay(i, |quads| {
                    let mut bins = make_bins();
                    match &quads {
                        QuadTable::Planar(_) => unreachable!("not a band storage format"),
                        QuadTable::Exact(q) => bins.push_quads(q, 0),
                        QuadTable::Fast(q) => bins.push_quads(q, 0),
                    }
                    let touched: Vec<_> = (0..tiles.len())
                        .filter(|j| !bins.is_empty(first + j))
                        .collect();
                    let parts = [ChunkPart {
                        bins,
                        quads,
                        translucent: vec![],
                        hidden_glass: 0,
                        rejected: Default::default(),
                        statistics: Default::default(),
                    }];
                    workers.for_each(&touched, |&idx| {
                        render_parts_tile(&tiles, &parts, idx, o, self.textures, &self.camera, None)
                    });
                })
                .map_err(|e| RenderError::temp_storage(e.to_string()))?;
            match &parts {
                TranslucentParts::Rows(_) => unreachable!("band storage uses tile buckets"),
                TranslucentParts::Memory(t) => {
                    if !t.is_empty() {
                        let mut window = make_bins();
                        window.push_triangles(t, &self.camera);
                        let bins = &window;
                        let touched: Vec<_> = (0..tiles.len())
                            .filter(|j| !bins.is_empty(first + j))
                            .collect();
                        render_stream_translucent(
                            &tiles,
                            t,
                            bins,
                            &touched,
                            o,
                            &workers,
                            self.textures,
                            &self.camera,
                        );
                    }
                }
                TranslucentParts::Spilled(reader) => {
                    for bucket in
                        reader.buckets_for_rows(win.start / self.size..win.end.div_ceil(self.size))
                    {
                        let records = reader.read_bucket(bucket).map_err(storage_error)?;
                        let bytes = records.bytes;
                        translucent_read += bytes;
                        if last_bucket.is_none_or(|b| bucket > b) {
                            translucent_written += bytes;
                            last_bucket = Some(bucket);
                        }
                        render_translucent_bucket(
                            &tiles,
                            first,
                            &records,
                            o,
                            &workers,
                            self.textures,
                            &self.camera,
                        );
                    }
                }
            }
            let (pixels, bytes) =
                resolve_tiles(tiles, o, win, &mut self.stats, &mut pixel_counters);
            peak = peak.max(bytes);
            replay_time += start.elapsed();
            let start = Instant::now();
            mipmaps.check()?;
            sink.push(band.start, band.end - band.start, &pixels)?;
            encode_time += start.elapsed();
        }
        let start = Instant::now();
        sink.finish()?;
        encode_time += start.elapsed();
        pixel_counters.print();
        Ok(BandResult {
            statistics: self.stats,
            peak_pixel_bytes: peak,
            translucent_spilled: matches!(parts, TranslucentParts::Spilled(_)),
            spool_bytes: self.geometry.disk_bytes,
            opaque_capacity,
            translucent_read,
            translucent_written,
            replayed_quads: self.geometry.records,
            replay_time,
            encode_time,
        })
    }
}

fn active_tiles(options: &RenderOptions, size: u32, window: Range<u32>) -> Vec<Mutex<StreamTile>> {
    let width = options.internal_width();
    let cols = width.div_ceil(size);
    let mut tiles = Vec::new();
    for ty in window.start / size..window.end.div_ceil(size) {
        let y0 = window.start.max(ty * size);
        let height = window.end.min((ty + 1) * size) - y0;
        for tx in 0..cols {
            let x0 = tx * size;
            let job = TileJob {
                index: (ty * cols + tx) as usize,
                x0,
                y0,
                width: (width - x0).min(size),
                height,
            };
            let mut tile = StreamTile::new(job, options.background);
            tile.allocate();
            tiles.push(Mutex::new(tile));
        }
    }
    tiles
}

fn resolve_tiles(
    tiles: Vec<Mutex<StreamTile>>,
    options: &RenderOptions,
    win: Range<u32>,
    stats: &mut RenderStatistics,
    pixel_counters: &mut PixelCounters,
) -> (Vec<u8>, usize) {
    let width = options.internal_width();
    let height = win.end - win.start;
    let mut pixels = vec![0; width as usize * height as usize * 4];
    let mut peak = pixels.capacity();
    for tile in tiles {
        let mut tile = tile.into_inner().expect("stream tile mutex poisoned");
        pixel_counters.add(&tile.counters.samples);
        peak += tile.colors.capacity() * size_of::<[f32; 4]>()
            + tile.depths.capacity() * size_of::<f64>();
        stats.pixels_tested += tile.counters.pixels_tested;
        stats.pixels_written += tile.counters.pixels_written;
        tile.job.y0 -= win.start;
        assembly::copy_tile(&tile.job, &tile.colors, &mut pixels, width);
    }
    if options.supersample == 1 {
        return (pixels, peak);
    }
    let out = downsample(
        &pixels,
        width,
        height,
        options.width,
        height / options.supersample,
        options.supersample,
        worker_count(options.threads, height as usize),
    );
    let peak = peak.max(pixels.capacity() + out.capacity());
    (out, peak)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clips_tiles_and_quantizes_without_seams() {
        let opts = RenderOptions {
            width: 37,
            height: 41,
            supersample: 2,
            ..Default::default()
        };
        let layout = BandLayout::new(&opts, 7).unwrap();
        let mut stats = RenderStatistics::default();
        for band in layout.bands() {
            let win = layout.samples(band.clone());
            let mut tiles = active_tiles(&opts, 8, win.clone());
            let mut count = 0;
            for tile in &mut tiles {
                let tile = tile.get_mut().unwrap();
                count += tile.colors.len();
                assert!(tile.job.y0 >= win.start && tile.job.y0 + tile.job.height <= win.end);
                tile.colors[0] = [1.0, 0., 0., 1. / 255.];
            }
            assert_eq!(count, 74 * win.len());
            let (bytes, peak) =
                resolve_tiles(tiles, &opts, win, &mut stats, &mut PixelCounters::default());
            assert_eq!(&bytes[..4], &[255, 0, 0, 0]);
            assert_eq!(bytes.len(), band.len() * 37 * 4);
            assert!(peak <= count * 28 + bytes.len());
        }
    }
}
