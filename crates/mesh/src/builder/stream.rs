use super::{
    PageBuild, PageCapacityHint, PageInput, PageMode, PageProgress, accumulate_statistics,
    build_page_from_grid, page_origin_of, worker_count,
};
use crate::catalog::BlockCatalog;
use crate::page::PaletteTables;
use crate::view::SceneBlockView;
use crate::{MeshBuildOptions, MeshError, MeshLimits, MeshPage, MeshStatistics};
use blockscope_parallel::Workers;
use blockscope_scene::Scene;
use std::ops::ControlFlow;

const STREAM_PAGES_PER_CHUNK: usize = 32;
/// Multi-page work budget, including pending greedy faces. A larger page
/// runs alone under the remaining mesh limits.
pub(super) const STREAM_WORK_QUADS: usize =
    if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
        32_768
    } else {
        150_000
    };

/// Build a mesh in bounded page chunks and hand each chunk to `sink`.
///
/// Pages are emitted in the same origin order as [`super::build_mesh`]. The sink may
/// render or serialize the pages and must not retain the slice after returning;
/// the builder drops the chunk before constructing the next one.
pub fn build_mesh_streaming<C, F>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    threads: u32,
    sink: F,
) -> Result<MeshStatistics, MeshError>
where
    C: BlockCatalog + Sync,
    F: FnMut(&[MeshPage]),
{
    build_mesh_streaming_with_options(
        scene,
        catalog,
        limits,
        threads,
        MeshBuildOptions::default(),
        sink,
    )
}

/// Build a streaming mesh with explicit construction options.
pub fn build_mesh_streaming_with_options<C, F>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
    sink: F,
) -> Result<MeshStatistics, MeshError>
where
    C: BlockCatalog + Sync,
    F: FnMut(&[MeshPage]),
{
    build_mesh_streaming_with_options_and_progress(
        scene, catalog, limits, threads, options, None, sink,
    )
}

/// Build a streaming mesh and report page completion after each chunk.
pub fn build_mesh_streaming_with_options_and_progress<C, F>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
    progress: Option<PageProgress<'_>>,
    mut sink: F,
) -> Result<MeshStatistics, MeshError>
where
    C: BlockCatalog + Sync,
    F: FnMut(&[MeshPage]),
{
    build_mesh_streaming_impl(
        scene,
        catalog,
        limits,
        threads,
        options,
        progress,
        |pages| sink(&pages),
    )
}

/// Build a streaming mesh and hand each chunk to `sink` by value.
///
/// Unlike the borrowed variants this lets the caller retain or batch pages
/// without cloning them.
pub fn build_mesh_streaming_owned<C, F>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    threads: u32,
    sink: F,
) -> Result<MeshStatistics, MeshError>
where
    C: BlockCatalog + Sync,
    F: FnMut(Vec<MeshPage>),
{
    build_mesh_streaming_owned_with_options(
        scene,
        catalog,
        limits,
        threads,
        MeshBuildOptions::default(),
        sink,
    )
}

/// Build an owned streaming mesh with explicit construction options.
pub fn build_mesh_streaming_owned_with_options<C, F>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
    sink: F,
) -> Result<MeshStatistics, MeshError>
where
    C: BlockCatalog + Sync,
    F: FnMut(Vec<MeshPage>),
{
    build_mesh_streaming_owned_with_options_and_progress(
        scene, catalog, limits, threads, options, None, sink,
    )
}

/// Build an owned streaming mesh and report page completion after each chunk.
pub fn build_mesh_streaming_owned_with_options_and_progress<C, F>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
    progress: Option<PageProgress<'_>>,
    sink: F,
) -> Result<MeshStatistics, MeshError>
where
    C: BlockCatalog + Sync,
    F: FnMut(Vec<MeshPage>),
{
    build_mesh_streaming_impl(scene, catalog, limits, threads, options, progress, sink)
}

fn build_mesh_streaming_impl<C, F>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
    progress: Option<PageProgress<'_>>,
    mut sink: F,
) -> Result<MeshStatistics, MeshError>
where
    C: BlockCatalog + Sync,
    F: FnMut(Vec<MeshPage>),
{
    match try_stream_mesh(
        scene,
        catalog,
        limits,
        threads,
        options,
        progress,
        |pages| {
            sink(pages);
            ControlFlow::<std::convert::Infallible>::Continue(())
        },
    )? {
        ControlFlow::Continue(stats) => Ok(stats),
        ControlFlow::Break(never) => match never {},
    }
}

/// Inputs shared by mesh streams, including one-view consumers that can
/// discard model faces before allocating vertex data.
pub struct MeshStream<'a> {
    pub scene: &'a Scene,
    pub limits: &'a MeshLimits,
    pub threads: u32,
    pub options: MeshBuildOptions,
    pub progress: Option<PageProgress<'a>>,
}

/// An ordered sink that can work on its previous batch during the next build.
pub trait MeshBatchSink<E> {
    /// Opt in to ordered page builds with a shared, view-specific face filter.
    fn parallel_entity_filter(&self) -> Option<impl Fn([f32; 3], u16) -> bool + Sync + '_> {
        None::<fn([f32; 3], u16) -> bool>
    }

    /// A single-view sink can reject fixed entity faces before vertex packing.
    fn keep_entity_face(&self, _normal: [f32; 3], _texture: u16) -> bool {
        true
    }

    /// Optional work on the builder's pool. The estimate is only an upper bound:
    /// the build may produce fewer faces, no pages, or an error.
    fn prepare(&mut self, _workers: usize, _quads: usize) -> Option<impl FnOnce() + Send + '_> {
        None::<fn()>
    }

    fn push(&mut self, pages: Vec<MeshPage>) -> ControlFlow<E>;
}

impl<E, F: FnMut(Vec<MeshPage>) -> ControlFlow<E>> MeshBatchSink<E> for F {
    fn push(&mut self, pages: Vec<MeshPage>) -> ControlFlow<E> {
        self(pages)
    }
}

/// Deliver ordered batches and stop before starting the next batch if the sink fails.
pub fn try_stream_mesh<C, F, E>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
    progress: Option<PageProgress<'_>>,
    sink: F,
) -> Result<ControlFlow<E, MeshStatistics>, MeshError>
where
    C: BlockCatalog + Sync,
    F: FnMut(Vec<MeshPage>) -> ControlFlow<E>,
{
    MeshStream {
        scene,
        limits,
        threads,
        options,
        progress,
    }
    .try_for_each(catalog, None, sink)
}

impl MeshStream<'_> {
    /// Stream in page order. `keep` is a conservative hint evaluated once per
    /// model face, not per block. Generated fluid, greedy and structured
    /// geometry is always submitted. Limits and statistics cover the full
    /// mesh even if every face of a page is discarded.
    pub fn try_for_each<C, F, E>(
        self,
        catalog: &C,
        keep: Option<&dyn Fn(&crate::ModelQuad) -> bool>,
        mut sink: F,
    ) -> Result<ControlFlow<E, MeshStatistics>, MeshError>
    where
        C: BlockCatalog + Sync,
        F: FnMut(Vec<MeshPage>) -> ControlFlow<E>,
    {
        self.stream(catalog, keep, false, None, &mut sink)
    }

    /// Like `try_for_each`, for renderers that can consume consecutive
    /// fragments of one page in the same batch. Progress and limits count
    /// whole pages, including geometry omitted by `keep`.
    pub fn try_for_each_fragment<C, F, E>(
        self,
        catalog: &C,
        keep: &dyn Fn(&crate::ModelQuad) -> bool,
        mut sink: F,
    ) -> Result<ControlFlow<E, MeshStatistics>, MeshError>
    where
        C: BlockCatalog + Sync,
        F: FnMut(Vec<MeshPage>) -> ControlFlow<E>,
    {
        self.stream(catalog, Some(keep), true, None, &mut sink)
    }

    /// Like `try_for_each_fragment` when filtered, otherwise deliver whole pages.
    pub fn try_stream_to<C: BlockCatalog + Sync, E>(
        self,
        catalog: &C,
        keep: Option<&dyn Fn(&crate::ModelQuad) -> bool>,
        sink: &mut impl MeshBatchSink<E>,
    ) -> Result<ControlFlow<E, MeshStatistics>, MeshError> {
        self.stream(catalog, keep, keep.is_some(), None, sink)
    }

    /// For a single view, omit owners proven hidden while retaining all
    /// neighbours for culling, AO and fluids. Counts cover retained owners.
    pub fn try_stream_visible_to<C: BlockCatalog + Sync, E>(
        self,
        catalog: &C,
        keep: Option<&dyn Fn(&crate::ModelQuad) -> bool>,
        visible: &dyn crate::OwnerFilter,
        sink: &mut impl MeshBatchSink<E>,
    ) -> Result<ControlFlow<E, MeshStatistics>, MeshError> {
        self.stream(catalog, keep, keep.is_some(), Some(visible), sink)
    }

    fn stream<C, E>(
        self,
        catalog: &C,
        keep: Option<&dyn Fn(&crate::ModelQuad) -> bool>,
        fragments: bool,
        visible: Option<&dyn crate::OwnerFilter>,
        sink: &mut impl MeshBatchSink<E>,
    ) -> Result<ControlFlow<E, MeshStatistics>, MeshError>
    where
        C: BlockCatalog + Sync,
    {
        let Self {
            scene,
            limits,
            threads,
            options,
            progress,
        } = self;
        options.validate()?;
        let view = SceneBlockView::new(scene, limits)?;
        let mut keys = view.page_keys().collect::<Vec<_>>();
        let total_pages = keys.len() as u64;
        let slots = keys.len().min(STREAM_PAGES_PER_CHUNK);
        let worker_count = if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
            1
        } else {
            worker_count(threads, slots)
        };
        let workers = Workers::new(worker_count);
        if let Some(filter) = visible {
            // Keep a bounded window of visibility decisions. Compact in
            // source order before choosing any mesh or draw boundaries.
            const WINDOW: usize = 8192;
            let mut retain = vec![false; keys.len().min(WINDOW)];
            let mut dst = 0;
            for start in (0..keys.len()).step_by(WINDOW) {
                let len = (keys.len() - start).min(WINDOW);
                let mut runs: Vec<_> = retain[..len].chunks_mut(64).enumerate().collect();
                workers.for_each_mut(&mut runs, |(part, mask)| {
                    for (j, active) in mask.iter_mut().enumerate() {
                        let key = keys[start + *part * 64 + j];
                        *active = page_origin_of(key)
                            .map_or(true, |p| filter.page_visible(p, view.regions_for_page(key)));
                    }
                });
                for (j, &keep) in retain[..len].iter().enumerate() {
                    if keep {
                        keys[dst] = keys[start + j];
                        dst += 1;
                    }
                }
            }
            keys.truncate(dst);
        }
        // Page rejection completes work too. Keep the same denominator
        // when replaying a previously unfiltered stream.
        let mut completed_pages = total_pages - keys.len() as u64;
        if let Some(progress) = progress {
            progress(0, total_pages);
            if completed_pages != 0 {
                progress(completed_pages, total_pages);
            }
        }
        let mut tables = if options.structured {
            PaletteTables::new_structured(scene, catalog)
        } else {
            PaletteTables::new(scene, catalog)
        };
        let keep = keep.filter(|_| !options.structured && !options.greedy);
        if let Some(keep) = keep {
            tables.filter_faces(keep);
        }
        // Leave several jobs per worker so an expensive page does not hold
        // up a batch. Each split costs at least one full share of the budget.
        let jobs_per_batch = 3 * worker_count;
        let work_per_job = STREAM_WORK_QUADS.div_ceil(jobs_per_batch);
        let mut hints = vec![PageCapacityHint::default(); slots + jobs_per_batch];
        let mut statistics = MeshStatistics::default();

        for chunk in keys.chunks(STREAM_PAGES_PER_CHUNK) {
            // Only fixed-size cell grids may run ahead. Resolve each once,
            // then admit geometry in origin order before allocating any faces.
            let inputs = workers.map(chunk.to_vec(), |_, coord| {
                page_origin_of(coord)
                    .map(|origin| PageInput::for_view(scene, &view, &tables, origin, visible))
            });
            let mut inputs = inputs.into_iter().peekable();
            while let Some(first) = inputs.next() {
                let first = first?;
                let mut work = first.stream_quads();
                let mut batch = vec![first];
                while let Some(Ok(next)) = inputs.peek()
                    && work.saturating_add(next.stream_quads()) <= STREAM_WORK_QUADS
                {
                    work += next.stream_quads();
                    batch.push(inputs.next().unwrap()?);
                }

                let remaining = (limits.max_quads - statistics.quads as usize)
                    .min((limits.max_vertices - statistics.vertices as usize) / 4);
                // Admission remains by whole page. Split only admitted work.
                let parallel = fragments
                    && keep.is_some()
                    && worker_count > 1
                    && work <= remaining.min(STREAM_WORK_QUADS);
                let jobs = batch
                    .iter()
                    .flat_map(|input| {
                        let parts = if parallel {
                            input.stream_quads().div_ceil(work_per_job)
                        } else {
                            1
                        };
                        input.parts(parts, work_per_job)
                    })
                    .zip(&mut hints)
                    .collect();
                let mode = PageMode::Stream(remaining);
                let build = || {
                    workers.map(jobs, |_, (input, hint)| {
                        build_page_from_grid(scene, &view, &tables, input, options, hint, mode)
                    })
                };
                let pages = if parallel
                    && !cfg!(target_arch = "wasm32")
                    && let Some(prepare) = sink.prepare(worker_count, work)
                {
                    workers.join(build, prepare).0
                } else {
                    build()
                };
                completed_pages += batch.len() as u64;
                drop(batch);
                let pages = collect_pages(pages, &mut statistics, limits)?;
                if !pages.is_empty()
                    && let ControlFlow::Break(err) = sink.push(pages)
                {
                    return Ok(ControlFlow::Break(err));
                }
                if let Some(progress) = progress {
                    progress(completed_pages, total_pages);
                }
            }
        }

        Ok(ControlFlow::Continue(statistics))
    }
}

fn collect_pages(
    pages: Vec<Result<PageBuild, MeshError>>,
    statistics: &mut MeshStatistics,
    limits: &MeshLimits,
) -> Result<Vec<MeshPage>, MeshError> {
    let mut mesh_pages = Vec::with_capacity(pages.len());
    let mut last_origin = None;
    for page in pages {
        let page = page?;
        accumulate_statistics(statistics, &page.statistics);
        if page.statistics.quads == 0 {
            continue;
        }
        if last_origin != Some(page.origin) {
            statistics.pages += 1;
            last_origin = Some(page.origin);
        }
        if statistics.quads > limits.max_quads as u64
            || statistics.vertices > limits.max_vertices as u64
            || statistics.pages > limits.max_pages as u64
        {
            return Err(super::limit_error(
                statistics.quads,
                statistics.vertices,
                statistics.pages,
                limits,
            ));
        }
        if !page.quads.is_empty() {
            mesh_pages.push(MeshPage {
                origin: page.origin,
                quads: page.quads,
                float_positions: page.float_positions,
                float_normals: page.float_normals,
                instances: page.instances,
            });
        }
    }
    Ok(mesh_pages)
}
