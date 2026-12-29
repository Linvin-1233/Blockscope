use super::{
    PageBuild, PageCapacityHint, PageMode, PageProgress, accumulate_statistics, build_page,
    page_origin_of, worker_count,
};
use crate::catalog::BlockCatalog;
use crate::page::PaletteTables;
use crate::view::SceneBlockView;
use crate::{MeshBuildOptions, MeshError, MeshLimits, MeshPage, MeshStatistics};
use blockscope_parallel::Workers;
use blockscope_scene::Scene;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

const STREAM_PAGES_PER_CHUNK: usize = 32;
/// Bound the work buffer as well as the page count. Pending greedy faces,
/// packed faces and their float side tables all scale with this cardinality.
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
        let Self {
            scene,
            limits,
            threads,
            options,
            progress,
        } = self;
        options.validate()?;
        let view = SceneBlockView::new(scene, limits)?;
        let keys = view.page_keys().collect::<Vec<_>>();
        let total_pages = keys.len() as u64;
        if let Some(progress) = progress {
            progress(0, total_pages);
        }
        let mut tables = if options.structured {
            PaletteTables::new_structured(scene, catalog)
        } else {
            PaletteTables::new(scene, catalog)
        };
        if let Some(keep) = keep
            && !options.structured
            && !options.greedy
        {
            tables.filter_faces(keep);
        }
        let cells_per_page = scene
            .bounds
            .size()
            .map(|axis| axis.min(16) as usize)
            .into_iter()
            .product::<usize>();
        let page_work = tables.max_stream_faces().saturating_mul(cells_per_page);
        let chunk_size = STREAM_WORK_QUADS
            .checked_div(page_work)
            .unwrap_or(STREAM_PAGES_PER_CHUNK)
            .clamp(1, STREAM_PAGES_PER_CHUNK);
        let mode = PageMode::Stream(page_work.min(STREAM_WORK_QUADS));
        let worker_count = worker_count(threads, keys.len().min(chunk_size));
        let workers = Workers::new(worker_count);
        let mut hints = (0..worker_count)
            .map(|_| PageCapacityHint::default())
            .collect::<Vec<_>>();
        let mut statistics = MeshStatistics::default();
        let mut completed_pages = 0u64;

        for chunk in keys.chunks(chunk_size) {
            let pages = build_page_chunk(
                scene, &view, &tables, chunk, &workers, options, mode, &mut hints,
            )?;
            let mut mesh_pages = Vec::new();
            for page in pages {
                accumulate_statistics(&mut statistics, &page.statistics);
                if statistics.quads > limits.max_quads as u64 {
                    return Err(MeshError::limit(format!(
                        "mesh exceeds {} quads",
                        limits.max_quads
                    )));
                }
                if statistics.vertices > limits.max_vertices as u64 {
                    return Err(MeshError::limit(format!(
                        "mesh exceeds {} vertices",
                        limits.max_vertices
                    )));
                }
                if page.statistics.quads == 0 {
                    continue;
                }
                if statistics.pages + 1 > limits.max_pages as u64 {
                    return Err(MeshError::page_limit(format!(
                        "mesh exceeds {} pages",
                        limits.max_pages
                    )));
                }

                statistics.pages += 1;
                if page.quads.is_empty() {
                    continue;
                }
                mesh_pages.push(MeshPage {
                    origin: page.origin,
                    quads: page.quads,
                    float_positions: page.float_positions,
                    float_normals: page.float_normals,
                    // The streaming path builds pages without a structured mode.
                    instances: page.instances,
                });
            }

            completed_pages += chunk.len() as u64;

            if !mesh_pages.is_empty()
                && let ControlFlow::Break(err) = sink(mesh_pages)
            {
                return Ok(ControlFlow::Break(err));
            }

            if let Some(progress) = progress {
                progress(completed_pages.min(total_pages), total_pages);
            }
        }

        Ok(ControlFlow::Continue(statistics))
    }
}

#[allow(clippy::too_many_arguments)]
fn build_page_chunk(
    scene: &Scene,
    view: &SceneBlockView<'_>,
    tables: &PaletteTables,
    keys: &[[i32; 3]],
    workers: &Workers,
    options: MeshBuildOptions,
    mode: PageMode,
    hints: &mut [PageCapacityHint],
) -> Result<Vec<PageBuild>, MeshError> {
    let origins = keys
        .iter()
        .map(|&coord| page_origin_of(coord))
        .collect::<Result<Vec<_>, _>>()?;
    let active_workers = hints.len().min(origins.len());
    let slots: Vec<OnceLock<PageBuild>> = (0..origins.len()).map(|_| OnceLock::new()).collect();
    let cursor = AtomicUsize::new(0);
    let error = Mutex::new(None);

    if active_workers <= 1 {
        let hint = &mut hints[0];
        for (index, &origin) in origins.iter().enumerate() {
            let page = build_page(scene, view, tables, origin, options, hint, mode)?;
            slots[index]
                .set(page)
                .map_err(|_| MeshError::limit("duplicate mesh page slot"))?;
        }
    } else {
        workers.for_each_mut(&mut hints[..active_workers], |hint| {
            loop {
                let index = cursor.fetch_add(1, Ordering::Relaxed);
                let Some(&origin) = origins.get(index) else {
                    break;
                };
                match build_page(scene, view, tables, origin, options, hint, mode) {
                    Ok(page) => {
                        assert!(slots[index].set(page).is_ok(), "mesh page slot set twice");
                    }
                    Err(page_error) => {
                        let mut guard = error.lock().expect("mesh error mutex poisoned");
                        if guard.is_none() {
                            *guard = Some(page_error);
                        }
                        break;
                    }
                }
            }
        });
    }

    let error = error.into_inner().expect("mesh error mutex poisoned");
    if let Some(error) = error {
        return Err(error);
    }

    let mut pages = Vec::with_capacity(origins.len());
    for slot in slots {
        if let Some(page) = slot.into_inner() {
            pages.push(page);
        }
    }
    Ok(pages)
}
