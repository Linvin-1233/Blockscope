use super::{
    DdaError, DdaRenderer, DdaStats,
    budget::{Budget, limit},
    hit::{Hit, Sample, resolve},
    index::{Pos, page},
    walk::Ray,
};
use crate::{
    Background, RenderError,
    band::{BandLayout, RowSink, Rows},
};
use blockscope_mesh::{MeshError, SurfaceScratch};
use std::sync::Mutex;

pub(super) struct Worker {
    scratch: SurfaceScratch,
    owners: Vec<Pos>,
    pub hits: Vec<Hit>,
    counts: DdaStats,
}

fn push<T>(v: &mut Vec<T>, value: T, budget: &Mutex<Budget>) -> Result<(), MeshError> {
    if v.len() == v.capacity() {
        budget.lock().map_err(|_| limit())?.push(v, value)
    } else {
        v.push(value);
        Ok(())
    }
}

impl Worker {
    pub fn new(r: &DdaRenderer<'_>, budget: &Mutex<Budget>) -> Result<Self, MeshError> {
        budget
            .lock()
            .map_err(|_| limit())?
            .charge(r.models.scratch_bytes())?;
        Ok(Self {
            scratch: r.models.scratch()?,
            owners: vec![],
            hits: vec![],
            counts: Default::default(),
        })
    }
    pub fn sample(
        &mut self,
        r: &DdaRenderer<'_>,
        x: u32,
        y: u32,
        budget: &Mutex<Budget>,
    ) -> Result<[u8; 4], MeshError> {
        let grid = &r.grid;
        self.owners.clear();
        self.hits.clear();
        let ray = Ray::pixel(&r.camera, &r.options, x, y);
        let counts = ray.walk(grid, r.skip, |p| {
            if grid.cell(p).is_some() {
                push(&mut self.owners, p, budget)?;
            }
            for owner in grid.extra(p) {
                push(&mut self.owners, owner, budget)?;
            }
            Ok(())
        })?;
        self.counts.rays += 1;
        self.counts.cells_visited += counts.cells;
        self.counts.sections_skipped += counts.sections;
        self.counts.subcells_skipped += counts.subcells;
        self.owners.sort_unstable();
        self.owners.dedup();
        let sample = Sample {
            camera: &r.camera,
            options: &r.options,
            textures: r.textures,
            xy: [x as f64 + 0.5, y as f64 + 0.5],
        };
        for &p in &self.owners {
            let [region, _] = grid.cell(p).expect("registered surface owner");
            let [x, y, z] = p.map(|v| v.rem_euclid(16) as u16);
            let slot = x + 16 * (z + 16 * y);
            for (i, (q, pos, n)) in self
                .scratch
                .faces(&r.models, p, |v| grid.cell(v))
                .enumerate()
            {
                for hit in sample
                    .hit((page(p), region, slot, i, 0), q, pos, n)
                    .into_iter()
                    .flatten()
                {
                    push(&mut self.hits, hit, budget)?;
                }
            }
        }
        r.supplement
            .hits(&sample, x, y, |hit| push(&mut self.hits, hit, budget))?;
        let background = match r.options.background {
            Background::Transparent => [0.; 4],
            Background::Solid(color) => color.to_array().map(|b| b as f32 / 255.),
        };
        Ok(resolve(&mut self.hits, background))
    }
    fn rows(
        &mut self,
        r: &DdaRenderer<'_>,
        first: u32,
        bytes: &mut [u8],
        budget: &Mutex<Budget>,
    ) -> Result<(), MeshError> {
        let width = r.options.internal_width() as usize;
        for (row, data) in bytes.chunks_exact_mut(4 * width).enumerate() {
            for (x, pixel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *pixel = self.sample(r, x as u32, first + row as u32, budget)?;
            }
        }
        Ok(())
    }
}

impl DdaRenderer<'_> {
    pub fn render<S: RowSink>(self, mut sink: Rows<S>) -> Result<DdaStats, DdaError> {
        let layout = sink.layout();
        let o = &self.options;
        if layout != BandLayout::new(o, layout.rows())? {
            return Err(RenderError::invalid("DDA band layout mismatch").into());
        }
        let threads =
            blockscope_scene::worker_count(o.threads, (layout.rows() * o.supersample) as usize);
        let mut stats = DdaStats {
            index_bytes: self.budget.peak(),
            ..Default::default()
        };
        let mut memory = self.budget.clone();
        let mut workers = Vec::new();
        memory.reserve(&mut workers, threads)?;
        let budget = Mutex::new(memory);
        for _ in 0..threads {
            workers.push(Worker::new(&self, &budget)?);
        }
        for range in layout.bands() {
            let win = layout.samples(range.clone());
            let width = o.internal_width();
            let len = width as usize * 4 * win.len();
            let mut pixels = Vec::new();
            pixels.try_reserve_exact(len).map_err(|_| limit())?;
            pixels.resize(len, 0);
            let lines = win.len().div_ceil(threads);
            if threads == 1 {
                workers[0].rows(&self, win.start, &mut pixels, &budget)?;
            } else {
                std::thread::scope(|scope| -> Result<(), MeshError> {
                    let mut handles = Vec::with_capacity(threads);
                    for (i, (worker, piece)) in workers
                        .iter_mut()
                        .zip(pixels.chunks_mut(lines * 4 * width as usize))
                        .enumerate()
                    {
                        let first = win.start + (i * lines) as u32;
                        let renderer = &self;
                        let shared = &budget;
                        handles.push(
                            std::thread::Builder::new()
                                .spawn_scoped(scope, move || {
                                    worker.rows(renderer, first, piece, shared)
                                })
                                .map_err(|_| limit())?,
                        );
                    }
                    for h in handles {
                        h.join()
                            .map_err(|_| MeshError::limit("DDA worker failed"))??;
                    }
                    Ok(())
                })?;
            }
            let n = range.end - range.start;
            let mut peak = pixels.capacity();
            let output = if o.supersample == 1 {
                pixels
            } else {
                let data = crate::rasterizer::downsample(
                    &pixels,
                    width,
                    win.len() as u32,
                    o.width,
                    n,
                    o.supersample,
                    threads,
                );
                peak += data.capacity();
                data
            };
            stats.peak_pixel_bytes = stats.peak_pixel_bytes.max(peak);
            let encode = std::time::Instant::now();
            sink.push(range.start, n, &output)?;
            stats.encode_time += encode.elapsed();
        }
        for worker in workers {
            stats.rays += worker.counts.rays;
            stats.cells_visited += worker.counts.cells_visited;
            stats.sections_skipped += worker.counts.sections_skipped;
            stats.subcells_skipped += worker.counts.subcells_skipped;
        }
        stats.peak_bytes = budget.into_inner().map_err(|_| limit())?.peak();
        let encode = std::time::Instant::now();
        sink.finish()?;
        stats.encode_time += encode.elapsed();
        Ok(stats)
    }
}
