mod assembly;
mod balance;
mod band;
mod batch;
mod early_depth;
#[cfg(test)]
mod occlusion_tests;
#[cfg(all(feature = "diagnostics", not(target_arch = "wasm32")))]
mod oracle;
pub(super) mod owners;
mod ray_direct;
mod timing;
pub use band::{BandRenderer, BandResult};
pub use batch::BatchedRenderer;
use timing::{BARE_WASM, ResolveTiming, timer};

use super::RenderStatistics;
use super::bin::{BinSet, TileJob, bin_triangles, effective_tile_size, tile_jobs, worker_count};
use super::downsample::downsample;
use super::geometry::to_u8;
use super::pixel_counters::PixelCounters;
use super::project::occlusion::{CompletedDepth, DepthBounds, RejectedCoverage};
use super::project::{
    Projection, QuadPoint, QuadRender, QuadTable, Triangle, merge_page_statistics, push_page_quads,
    push_page_quads_with_depth,
};
use super::spill::{
    DEFAULT_TRANSLUCENT_BUDGET, SpillBucket, TranslucentParts, TranslucentStore, TranslucentWriter,
};
use super::tile::{DepthTile, TileBuffer, TileCounters};
use crate::{Background, Camera, RenderError, RenderOptions, RenderOutput, RenderPrecision};
use blockscope_material::TextureSet;
use blockscope_mesh::{MeshPage, RenderLayer};
use blockscope_parallel::Workers;
use blockscope_scene::Scene;
use std::sync::Mutex;
use std::time::Duration;

/// Chunk pages by projected geometry size rather than page count: page sizes
/// vary by two orders of magnitude between meshes, and a byte-sized budget
/// keeps the transient quad table bounded.
const STREAM_QUADS_PER_CHUNK: usize = 600_000;

/// Incremental rasterizer for meshes that are built and rendered page by page.
///
/// The renderer owns the tile buffers for the whole image but only the pages
/// passed to [`StreamingRenderer::render_pages`]. Callers must pass pages in
/// mesh order and split only at page boundaries, which preserves the draw order
/// and output of the non-streaming renderer.
pub struct StreamingRenderer<'a> {
    camera: Camera,
    options: &'a RenderOptions,
    textures: Option<&'a TextureSet>,
    tiles: Vec<Mutex<StreamTile>>,
    completed_depth: DepthBounds,
    pending_depth_tiles: Vec<usize>,
    translucent: TranslucentWriter,
    hidden_glass: u64,
    hidden_samples: [u64; 4],
    parts: Vec<ChunkPart>,
    statistics: RenderStatistics,
    threads: usize,
    workers: Workers,
    width: u32,
    height: u32,
    tile_size: u32,
    timing: bool,
    project_time: Duration,
    spill_time: Duration,
    tile_time: Duration,
}

impl<'a> StreamingRenderer<'a> {
    /// Create a renderer for `scene` and its precomputed camera.
    pub fn new(
        scene: &Scene,
        options: &'a RenderOptions,
        textures: Option<&'a TextureSet>,
    ) -> Result<Self, RenderError> {
        options.validate()?;
        let camera = Camera::new(&scene.bounds, options)?;
        Ok(Self::with_camera(camera, options, textures))
    }

    pub(crate) fn with_camera(
        camera: Camera,
        options: &'a RenderOptions,
        textures: Option<&'a TextureSet>,
    ) -> Self {
        // Diagnostic override for comparing the in-memory and spilled paths.
        let budget = std::env::var("BLOCKSCOPE_TRANSLUCENT_BUDGET")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(DEFAULT_TRANSLUCENT_BUDGET);
        Self::with_camera_and_budget(camera, options, textures, budget)
    }

    fn with_camera_and_budget(
        camera: Camera,
        options: &'a RenderOptions,
        textures: Option<&'a TextureSet>,
        budget: usize,
    ) -> Self {
        let width = options.internal_width();
        let height = options.internal_height();
        let tile_size = effective_tile_size(width, height, options.tile_size);
        let tiles: Vec<Mutex<StreamTile>> = tile_jobs(width, height, tile_size)
            .into_iter()
            .map(|job| Mutex::new(StreamTile::new(job, options.background)))
            .collect();
        let tiles_x = width.div_ceil(tile_size);
        let tiles_y = height.div_ceil(tile_size);
        let threads = if BARE_WASM {
            1
        } else {
            worker_count(options.threads, tiles.len())
        };
        let statistics = RenderStatistics {
            width: options.width,
            height: options.height,
            supersample: options.supersample,
            internal_width: width,
            internal_height: height,
            tiles: tiles.len() as u64,
            ..Default::default()
        };

        Self {
            options,
            textures,
            tiles,
            completed_depth: DepthBounds::new(width, height, tile_size),
            pending_depth_tiles: Vec::new(),
            translucent: TranslucentWriter::new(
                TranslucentStore::new(budget, tiles_x, tiles_y, tile_size, &camera),
                threads,
            ),
            camera,
            hidden_glass: 0,
            hidden_samples: [0; 4],
            parts: Vec::new(),
            statistics,
            threads,
            workers: Workers::new(threads),
            width,
            height,
            tile_size,
            // Set BLOCKSCOPE_STREAM_TIMING to print stage timings at finish.
            timing: !BARE_WASM && std::env::var_os("BLOCKSCOPE_STREAM_TIMING").is_some(),
            project_time: Duration::ZERO,
            spill_time: Duration::ZERO,
            tile_time: Duration::ZERO,
        }
    }

    /// Create a streamed renderer with an explicit in-memory triangle budget.
    ///
    /// Below the budget, translucent triangles stay in memory. Above it, they
    /// spill to temporary bucket files so peak memory stays bounded.
    pub fn with_translucent_budget(
        scene: &Scene,
        options: &'a RenderOptions,
        textures: Option<&'a TextureSet>,
        budget: usize,
    ) -> Result<Self, RenderError> {
        options.validate()?;
        let camera = Camera::new(&scene.bounds, options)?;
        Ok(Self::with_camera_and_budget(
            camera, options, textures, budget,
        ))
    }

    /// A one-view palette predicate for `MeshStream::try_for_each`. Use the
    /// same camera and material exceptions as per-quad projection. The caller
    /// counts omitted faces as culled backfaces in the final statistics.
    pub fn model_face_filter(&self) -> impl Fn(&blockscope_mesh::ModelQuad) -> bool + use<'a> {
        let camera = self.camera.clone();
        let textures = self.textures;
        move |face| {
            super::project::visible_normal(&camera, face.normal, textures, face.texture).is_some()
        }
    }

    fn project_pages(&mut self, pages: &[MeshPage]) {
        // The last batch needs no summary unless another projection follows.
        // Refresh only its touched tiles, with all raster workers already joined.
        let depth_started = timer();
        for index in self.pending_depth_tiles.drain(..) {
            let tile = self.tiles[index]
                .get_mut()
                .expect("stream tile mutex poisoned");
            self.completed_depth.update(tile.job, &tile.depths);
        }
        self.tile_time += ResolveTiming::elapsed(depth_started);

        // Each worker projects a contiguous run of faces, so merging the parts
        // in worker order keeps the draw order identical to the serial path.
        // Projection joins before the tile pass, including when a worker panics.
        let slices = projection_slices(pages, self.threads);
        let project_started = timer();
        self.parts.resize_with(slices.len(), || ChunkPart {
            bins: BinSet::new(self.width, self.height, self.tile_size),
            quads: match self.options.precision {
                RenderPrecision::Exact => QuadTable::Planar(Default::default()),
                RenderPrecision::Fast => QuadTable::Fast(Vec::new()),
            },
            translucent: Vec::new(),
            hidden_glass: 0,
            rejected: RejectedCoverage::default(),
            statistics: RenderStatistics::default(),
        });
        let completed_depth = self.completed_depth.ready().then(|| {
            if self.completed_depth.skip_hidden_counts {
                return CompletedDepth::new(&self.completed_depth, Vec::new(), self.tile_size);
            }
            let tiles = self
                .tiles
                .iter_mut()
                .map(|tile| {
                    let tile = tile.get_mut().expect("stream tile mutex poisoned");
                    DepthTile {
                        camera: &self.camera,
                        depths: &tile.depths,
                        x0: tile.job.x0,
                        y0: tile.job.y0,
                        width: tile.job.width,
                        height: tile.job.height,
                    }
                })
                .collect();
            CompletedDepth::new(&self.completed_depth, tiles, self.tile_size)
        });
        let parts = std::mem::take(&mut self.parts);
        self.parts = self.workers.map(parts, |index, mut part| {
            part.project(
                slices[index],
                &self.camera,
                self.options,
                self.textures,
                completed_depth.as_ref(),
            );
            part
        });
        drop(completed_depth);
        self.project_time += ResolveTiming::elapsed(project_started);
    }

    fn draw_projected(&mut self) -> Result<(), RenderError> {
        let mut parts = std::mem::take(&mut self.parts);
        for part in &parts {
            merge_page_statistics(&mut self.statistics, &part.statistics);
            for (total, count) in self.hidden_samples.iter_mut().zip(part.rejected.samples) {
                *total += count;
            }
        }

        let tile_started = timer();
        let touched: Vec<usize> = (0..self.tiles.len())
            .filter(|&index| parts.iter().any(|part| !part.bins.is_empty(index)))
            .collect();
        self.render_tiles(&parts, &touched);
        self.tile_time += ResolveTiming::elapsed(tile_started);

        // Subsequent opaque draws can only bring the nearest depth closer.
        // Discard fully hidden glass before it consumes a spill record, keeping
        // each worker's remaining triangles in their original submission order.
        let spill_started = timer();
        // Rejected opaque quads would still have populated the old bins. Keep
        // this batch's original filter activation even if every bin vanished,
        // so glass storage selection remains identical at budget boundaries.
        let had_opaque = !touched.is_empty() || parts.iter().any(|part| part.rejected.quads != 0);
        if !cfg!(target_arch = "wasm32") && had_opaque {
            self.hidden_glass += self.filter_glass(&mut parts);
        }
        for part in &mut parts {
            self.translucent
                .push_many(std::mem::take(&mut part.translucent))
                .map_err(storage_error)?;
            // A single oversized page must not become a permanent high-water
            // allocation on every worker. Retain at most two chunks of scratch.
            let cap = (2 * STREAM_QUADS_PER_CHUNK).div_ceil(self.threads);
            match &mut part.quads {
                QuadTable::Planar(v) if v.capacity() > cap => *v = Default::default(),
                QuadTable::Exact(v) if v.capacity() > cap => *v = Vec::new(),
                QuadTable::Fast(v) if v.capacity() > cap => *v = Vec::new(),
                _ => {}
            }
        }
        self.parts = parts;
        self.pending_depth_tiles = touched;
        self.spill_time += ResolveTiming::elapsed(spill_started);

        Ok(())
    }

    /// Resolve translucent geometry, assemble tiles, and downsample.
    pub fn finish(self) -> Result<RenderOutput, RenderError> {
        let Self {
            options,
            textures,
            mut tiles,
            completed_depth,
            pending_depth_tiles,
            translucent,
            hidden_glass,
            hidden_samples,
            parts,
            mut statistics,
            threads,
            workers,
            width,
            height,
            tile_size,
            timing,
            project_time,
            spill_time,
            tile_time,
            camera,
        } = self;
        drop(parts);
        drop(completed_depth);
        drop(pending_depth_tiles);

        let resolve_started = timer();
        let mut resolve_timing = ResolveTiming::new(timing);
        let translucent_parts = {
            let (parts, writer) = translucent.finish().map_err(storage_error)?;
            let total = writer.total;
            resolve_timing.writer_join = writer.join;
            resolve_timing.writer_flush = writer.flush;
            (parts, total)
        };
        let (translucent_parts, writer_wait) = translucent_parts;
        let mut bucket_read_time = Duration::ZERO;
        let mut bucket_render_time = Duration::ZERO;
        match translucent_parts {
            TranslucentParts::Memory(translucent) => {
                if !translucent.is_empty() {
                    let triangle_bins =
                        bin_triangles(&translucent, width, height, tile_size, &camera);
                    let touched: Vec<usize> = (0..triangle_bins.len())
                        .filter(|&index| !triangle_bins.is_empty(index))
                        .collect();
                    render_stream_translucent(
                        &tiles,
                        &translucent,
                        &triangle_bins,
                        &touched,
                        options,
                        &workers,
                        textures,
                        &camera,
                    );
                }
            }
            TranslucentParts::Spilled(reader) => {
                let bucket_count = reader.bucket_count();
                let scope_timer = resolve_timing.timer();
                if bucket_count > 0 {
                    let reader = &reader;
                    std::thread::scope(|scope| -> Result<(), RenderError> {
                        let mut next =
                            (threads > 1).then(|| scope.spawn(move || reader.read_bucket(0)));
                        for bucket_index in 0..bucket_count {
                            let read_started = resolve_timing.timer();
                            let bucket = match next.take() {
                                Some(handle) => join_bucket(handle)?,
                                None => reader.read_bucket(bucket_index).map_err(storage_error)?,
                            };
                            let bucket_read = ResolveTiming::elapsed(read_started);
                            bucket_read_time += bucket_read;
                            next = (threads > 1 && bucket_index + 1 < bucket_count)
                                .then(|| scope.spawn(move || reader.read_bucket(bucket_index + 1)));
                            let render_started = resolve_timing.timer();
                            render_translucent_bucket(
                                &tiles, 0, &bucket, options, &workers, textures, &camera,
                            );
                            let bucket_render = ResolveTiming::elapsed(render_started);
                            bucket_render_time += bucket_render;
                            let bytes = bucket.bytes;
                            let drop_started = resolve_timing.timer();
                            drop(bucket);
                            let bucket_drop = ResolveTiming::elapsed(drop_started);
                            resolve_timing.bucket_drop += bucket_drop;
                            resolve_timing.bucket(
                                bucket_index,
                                bytes,
                                bucket_read,
                                bucket_render,
                                bucket_drop,
                            );
                        }
                        Ok(())
                    })?;
                }
                resolve_timing.scope_exit = ResolveTiming::elapsed(scope_timer);
                let cleanup_started = resolve_timing.timer();
                drop(reader);
                resolve_timing.tempdir_cleanup = ResolveTiming::elapsed(cleanup_started);
            }
        }
        let resolve_time = ResolveTiming::elapsed(resolve_started);
        #[cfg(all(feature = "diagnostics", not(target_arch = "wasm32")))]
        oracle::compare(&mut tiles);
        resolve_timing.print(resolve_time);

        let assembly_started = timer();
        let factor = options.supersample;
        // Only aligned tiles own complete supersample groups, including at the image edges.
        let local = tile_size.is_multiple_of(factor);
        let output = assembly::assemble(
            &mut tiles,
            width,
            height,
            tile_size,
            if local { factor } else { 1 },
            &workers,
        );
        let mut pixel_counters = PixelCounters::default();
        for (samples, count) in pixel_counters.samples.iter_mut().zip(hidden_samples) {
            samples.tested = count;
            samples.depth_rejected = count;
            statistics.pixels_tested += count;
        }
        let glass = &mut pixel_counters.samples[RenderLayer::Translucent.index()];
        glass.tested = hidden_glass;
        glass.depth_rejected = hidden_glass;
        statistics.pixels_tested += hidden_glass;
        for tile in tiles {
            let tile = tile.into_inner().expect("stream tile mutex poisoned");
            pixel_counters.add(&tile.counters.samples);
            statistics.pixels_tested += tile.counters.pixels_tested;
            statistics.pixels_written += tile.counters.pixels_written;
        }
        pixel_counters.print();

        let assembly_time = ResolveTiming::elapsed(assembly_started);
        let downsample_started = timer();
        let rgba = if !local {
            downsample(
                &output,
                width,
                height,
                options.width,
                options.height,
                options.supersample,
                threads,
            )
        } else {
            output
        };
        let downsample_time = ResolveTiming::elapsed(downsample_started);

        if timing {
            eprintln!(
                "stream timing: project {:.2} s, spill {:.2} s, tile {:.2} s, resolve {:.2} s (writer wait {:.2} s, bucket read {:.2} s, bucket render {:.2} s), assembly {:.2} s, downsample {:.2} s",
                project_time.as_secs_f64(),
                spill_time.as_secs_f64(),
                tile_time.as_secs_f64(),
                resolve_time.as_secs_f64(),
                writer_wait.as_secs_f64(),
                bucket_read_time.as_secs_f64(),
                bucket_render_time.as_secs_f64(),
                assembly_time.as_secs_f64(),
                downsample_time.as_secs_f64()
            );
        }

        Ok(RenderOutput {
            width: options.width,
            height: options.height,
            rgba,
            statistics,
        })
    }
}

/// A contiguous run of faces starting at `pages[0].quads[skip]`.
#[derive(Clone, Copy)]
struct ProjectionSlice<'a> {
    pages: &'a [MeshPage],
    skip: usize,
    count: usize,
}

// One dense page can outweigh the rest of the batch. Split the face stream,
// not the pages, while keeping each face's original page-local lookup tables.
fn projection_slices(pages: &[MeshPage], threads: usize) -> Vec<ProjectionSlice<'_>> {
    let total: usize = pages.iter().map(|page| page.quads.len()).sum();
    let target = total.div_ceil(threads).max(1);
    let mut slices = Vec::with_capacity(threads);
    let mut skip = 0;
    let mut pages = pages;
    for start in (0..total).step_by(target) {
        while skip >= pages[0].quads.len() {
            skip -= pages[0].quads.len();
            pages = &pages[1..];
        }
        let count = target.min(total - start);
        slices.push(ProjectionSlice { pages, skip, count });
        skip += count;
    }
    slices
}

pub(super) fn chunk_ranges(pages: &[MeshPage]) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    let mut quads = 0;

    for (index, page) in pages.iter().enumerate() {
        quads += page.quads.len();
        if quads >= STREAM_QUADS_PER_CHUNK {
            ranges.push(start..index + 1);
            start = index + 1;
            quads = 0;
        }
    }

    if start < pages.len() {
        ranges.push(start..pages.len());
    }

    ranges
}

struct StreamTile {
    job: TileJob,
    colors: Vec<[f32; 4]>,
    depths: Vec<f64>,
    counters: TileCounters,
}

impl StreamTile {
    fn new(job: TileJob, background: Background) -> Self {
        let mut tile = Self {
            job,
            colors: Vec::new(),
            depths: Vec::new(),
            counters: TileCounters::new(),
        };
        // Untouched transparent tiles already match the zeroed output.
        if let Background::Solid(color) = background {
            tile.allocate();
            let fill = [
                f32::from(color.r) / 255.0,
                f32::from(color.g) / 255.0,
                f32::from(color.b) / 255.0,
                f32::from(color.a) / 255.0,
            ];
            tile.colors.fill(fill);
        }
        tile
    }

    fn allocate(&mut self) {
        if self.colors.is_empty() {
            let count = self.job.width as usize * self.job.height as usize;
            self.colors = vec![[0.0; 4]; count];
            self.depths = vec![f64::INFINITY; count];
        }
    }
}

/// Projected geometry for one worker's slice of a streamed page chunk.
struct ChunkPart {
    quads: QuadTable,
    bins: BinSet,
    translucent: Vec<Triangle>,
    hidden_glass: u64,
    rejected: RejectedCoverage,
    statistics: RenderStatistics,
}

impl ChunkPart {
    fn project(
        &mut self,
        slice: ProjectionSlice<'_>,
        camera: &Camera,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
        completed_depth: Option<&CompletedDepth<'_>>,
    ) {
        self.statistics = RenderStatistics::default();
        self.hidden_glass = 0;
        self.rejected = RejectedCoverage::default();
        self.bins.clear();
        // A projection that fit into a larger draw never reached the writer.
        self.translucent.clear();
        let projection = Projection {
            camera,
            options,
            textures,
        };
        let bin = &mut self.bins;
        let stats = &mut self.statistics;
        let trans = &mut self.translucent;
        let rejected = &mut self.rejected;
        let depth = completed_depth;
        match &mut self.quads {
            QuadTable::Planar(q) => {
                project_slice(slice, &projection, q, trans, stats, bin, depth, rejected)
            }
            QuadTable::Exact(q) => {
                project_slice(slice, &projection, q, trans, stats, bin, depth, rejected)
            }
            QuadTable::Fast(q) => {
                project_slice(slice, &projection, q, trans, stats, bin, depth, rejected)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn project_slice<P: QuadPoint>(
    slice: ProjectionSlice<'_>,
    projection: &Projection<'_>,
    quads: &mut impl super::project::planar::Store<P>,
    translucent: &mut Vec<Triangle>,
    statistics: &mut RenderStatistics,
    bins: &mut BinSet,
    completed_depth: Option<&CompletedDepth<'_>>,
    rejected: &mut RejectedCoverage,
) {
    let mut skip = slice.skip;
    let mut remaining = slice.count;
    // Back faces and glass do not occupy entries in the opaque table.
    quads.reset(remaining.div_ceil(2));
    for page in slice.pages {
        let count = remaining.min(page.quads.len() - skip);
        let faces = &page.quads[skip..skip + count];
        push_page_quads_with_depth(
            page,
            faces,
            projection,
            statistics,
            quads,
            translucent,
            Some(bins),
            completed_depth.map(|depth| (depth, &mut *rejected)),
        );
        remaining -= count;
        if remaining == 0 {
            break;
        }
        skip = 0;
    }
}

fn render_parts_tile(
    tiles: &[Mutex<StreamTile>],
    parts: &[ChunkPart],
    tile_index: usize,
    options: &RenderOptions,
    textures: Option<&TextureSet>,
    camera: &Camera,
    split: Option<(&Workers, usize)>,
) {
    let mut guard = tiles[tile_index]
        .lock()
        .expect("stream tile mutex poisoned");
    guard.allocate();
    let StreamTile {
        job,
        colors,
        depths,
        counters,
    } = &mut *guard;
    let job = *job;
    let mut buffer = TileBuffer {
        camera,
        x0: job.x0,
        y0: job.y0,
        width: job.width,
        height: job.height,
        colors,
        depths,
        counters,
        textures,
        filter: options.texture_filter,
    };

    if let Some((workers, count)) = split {
        return balance::split_tile(buffer, parts, job.index, workers, count);
    }
    for part in parts {
        for &index in part.bins.get(job.index) {
            buffer.rasterize_table_quad(&part.quads, index);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_stream_translucent(
    tiles: &[Mutex<StreamTile>],
    triangles: &[Triangle],
    bins: &BinSet,
    touched: &[usize],
    options: &RenderOptions,
    workers: &Workers,
    textures: Option<&TextureSet>,
    camera: &Camera,
) {
    workers.for_each(touched, |&tile_index| {
        let mut tile = tiles[tile_index]
            .lock()
            .expect("stream tile mutex poisoned");
        let indices = bins.get(tile.job.index).iter().map(|&index| index as usize);
        render_translucent_tile(&mut tile, triangles, indices, options, textures, camera);
    });
}

fn render_translucent_bucket(
    tiles: &[Mutex<StreamTile>],
    first_tile: usize,
    bucket: &SpillBucket,
    options: &RenderOptions,
    workers: &Workers,
    textures: Option<&TextureSet>,
    camera: &Camera,
) {
    workers.for_each(&bucket.tiles, |(index, triangles)| {
        if !(first_tile..first_tile + tiles.len()).contains(index) {
            return;
        }
        let mut tile = tiles[*index - first_tile]
            .lock()
            .expect("stream tile mutex poisoned");
        render_translucent_tile(
            &mut tile,
            triangles,
            0..triangles.len(),
            options,
            textures,
            camera,
        );
    });
}

fn render_translucent_tile(
    tile: &mut StreamTile,
    triangles: &[Triangle],
    indices: impl ExactSizeIterator<Item = usize>,
    options: &RenderOptions,
    textures: Option<&TextureSet>,
    camera: &Camera,
) {
    tile.allocate();
    let has_depth = tile.counters.pixels_written != 0;
    let mut buffer = TileBuffer {
        camera,
        x0: tile.job.x0,
        y0: tile.job.y0,
        width: tile.job.width,
        height: tile.job.height,
        colors: &mut tile.colors,
        depths: &mut tile.depths,
        counters: &mut tile.counters,
        textures,
        filter: options.texture_filter,
    };

    // Both the in-memory bins and the spill lists are in submission order.
    // Test in that contiguous order and only sort potentially visible records.
    let mut visible = Vec::with_capacity(indices.len());
    for index in indices {
        let triangle = &triangles[index];
        if !has_depth || !buffer.reject_translucent(triangle) {
            visible.push((index, triangle));
        }
    }
    visible.sort_unstable_by(|(i, a), (j, b)| {
        b.depth_key.total_cmp(&a.depth_key).then_with(|| i.cmp(j))
    });
    for (_, triangle) in visible {
        buffer.rasterize_translucent(triangle);
    }
}

fn storage_error(error: std::io::Error) -> RenderError {
    let message = format!("translucent spill: {error}");
    if error.kind() == std::io::ErrorKind::Unsupported {
        RenderError::translucent_budget(message)
    } else {
        RenderError::temp_storage(message)
    }
}

fn join_bucket(
    handle: std::thread::ScopedJoinHandle<'_, std::io::Result<SpillBucket>>,
) -> Result<SpillBucket, RenderError> {
    match handle.join() {
        Ok(Ok(bucket)) => Ok(bucket),
        Ok(Err(error)) => Err(storage_error(error)),
        Err(_) => Err(RenderError::temp_storage(
            "translucent bucket reader panicked",
        )),
    }
}
