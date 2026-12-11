use crate::catalog::BlockCatalog;
use crate::greedy::{PendingQuad, merge_page_quads};
use crate::model::{ModelQuad, NO_TEXTURE};
use crate::page::{PageGrid, PaletteBlock, PaletteTables};
use crate::view::SceneBlockView;
use crate::{
    BlockInstance, Mesh, MeshBuildOptions, MeshError, MeshLimits, MeshPage, MeshStatistics,
    PositionPacking, Quad, Vertex,
};
use blockscope_scene::{Scene, worker_count};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::thread;

mod count;
mod fluid;
mod stream;

pub use count::{count_mesh_quads, estimate_mesh_quads};
pub use stream::{
    build_mesh_streaming, build_mesh_streaming_owned, build_mesh_streaming_owned_with_options,
    build_mesh_streaming_owned_with_options_and_progress, build_mesh_streaming_with_options,
    build_mesh_streaming_with_options_and_progress, try_stream_mesh,
};

/// Whether a page build emits geometry or only counts what it would emit.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PageMode {
    Build,
    Count,
}

/// Reports `(completed_pages, total_pages)` during mesh construction.
///
/// Callbacks may run on worker threads, so the closure must be `Sync`.
pub type PageProgress<'a> = &'a (dyn Fn(u64, u64) + Sync);

/// Per-worker capacity estimate for the next page.
///
/// Page quad counts swing with both block density and occlusion, so an absolute
/// previous-page count reserves far too much after a dense-to-sparse step.
/// Tracking quads per non-air block and taking the median of the last few pages
/// keeps the estimate local without following a single outlier. The small
/// margin and the growth policy in [`push_quad`] avoid Vec's doubling.
#[derive(Clone)]
struct PageCapacityHint {
    recent: [f32; 8],
    len: u8,
    next: u8,
}

impl Default for PageCapacityHint {
    fn default() -> Self {
        Self {
            recent: [0.0; 8],
            len: 0,
            next: 0,
        }
    }
}

impl PageCapacityHint {
    fn capacity(&self, non_air: u32) -> usize {
        if non_air == 0 {
            return 0;
        }
        if self.len == 0 {
            return 1024;
        }

        let mut values = self.recent;
        let len = usize::from(self.len);
        values[..len].sort_unstable_by(f32::total_cmp);
        let median = values[len / 2];
        let estimate = f64::from(median) * f64::from(non_air) * 1.15 + 16.0;
        (estimate as usize).min(4_000_000)
    }

    fn observe(&mut self, quads: usize, non_air: u32) {
        if non_air == 0 {
            return;
        }

        let observed = (quads as f32 / non_air as f32).clamp(0.0, 64.0);
        self.recent[usize::from(self.next)] = observed;
        self.next = (self.next + 1) % self.recent.len() as u8;
        self.len = self.len.saturating_add(1).min(self.recent.len() as u8);
    }
}

/// Push a quad without letting Vec double the page capacity.
///
/// The capacity hint has a small margin, so a page only reaches this path when
/// the estimate was low. Growing by a quarter keeps the resident mesh close to
/// the actual quad count instead of reserving up to twice as much.
fn push_quad(quads: &mut Vec<Quad>, quad: Quad) {
    if quads.len() == quads.capacity() {
        quads.reserve_exact((quads.capacity() / 4).max(64));
    }
    quads.push(quad);
}

/// Build a page-local mesh from a scene using the supplied catalog.
pub fn build_mesh(
    scene: &Scene,
    catalog: &dyn BlockCatalog,
    limits: &MeshLimits,
) -> Result<Mesh, MeshError> {
    build_mesh_with_options(scene, catalog, limits, MeshBuildOptions::default())
}

/// Build a page-local mesh with explicit construction options.
pub fn build_mesh_with_options(
    scene: &Scene,
    catalog: &dyn BlockCatalog,
    limits: &MeshLimits,
    options: MeshBuildOptions,
) -> Result<Mesh, MeshError> {
    let view = SceneBlockView::new(scene, limits)?;
    let keys = view.page_keys().collect::<Vec<_>>();
    build_mesh_with_view(scene, &view, catalog, &keys, limits, options, None)
}

fn build_mesh_with_view<C: BlockCatalog + ?Sized>(
    scene: &Scene,
    view: &SceneBlockView<'_>,
    catalog: &C,
    keys: &[[i32; 3]],
    limits: &MeshLimits,
    options: MeshBuildOptions,
    progress: Option<PageProgress<'_>>,
) -> Result<Mesh, MeshError> {
    options.validate()?;
    let tables = if options.structured {
        PaletteTables::new_structured(scene, catalog)
    } else {
        PaletteTables::new(scene, catalog)
    };
    let mut pages: BTreeMap<[i32; 3], PageQuads> = BTreeMap::new();
    let mut statistics = MeshStatistics::default();
    let mut hint = PageCapacityHint::default();
    let total = keys.len() as u64;
    if let Some(progress) = progress {
        progress(0, total);
    }

    for (index, &coord) in keys.iter().enumerate() {
        let origin = page_origin_of(coord)?;
        let page = build_page(
            scene,
            view,
            &tables,
            origin,
            options,
            &mut hint,
            PageMode::Build,
        )?;
        add_page(&mut pages, &mut statistics, page, limits)?;
        if let Some(progress) = progress {
            progress(index as u64 + 1, total);
        }
    }

    Ok(finish(pages, statistics, Some(&tables)))
}

/// Build the same mesh as [`build_mesh`] with pages spread across threads.
///
/// Pages are merged in origin order, so the result is identical to the serial
/// builder. The effective worker count is capped at 256. The catalog must be
/// `Sync`; use `MaterialSnapshot` or `ColorSnapshot` rather than the mutable
/// catalogs.
pub fn build_mesh_parallel<C>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    threads: u32,
) -> Result<Mesh, MeshError>
where
    C: BlockCatalog + Sync,
{
    build_mesh_parallel_with_options(scene, catalog, limits, threads, MeshBuildOptions::default())
}

/// Build a mesh in parallel with explicit construction options.
pub fn build_mesh_parallel_with_options<C>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
) -> Result<Mesh, MeshError>
where
    C: BlockCatalog + Sync,
{
    build_mesh_parallel_with_options_and_progress(scene, catalog, limits, threads, options, None)
}

/// Build a mesh in parallel and report page completion.
pub fn build_mesh_parallel_with_options_and_progress<C>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
    progress: Option<PageProgress<'_>>,
) -> Result<Mesh, MeshError>
where
    C: BlockCatalog + Sync,
{
    // Avoid building the page index twice when the request is effectively serial.
    if worker_count(threads, usize::MAX) <= 1 {
        let view = SceneBlockView::new(scene, limits)?;
        let keys = view.page_keys().collect::<Vec<_>>();
        return build_mesh_with_view(scene, &view, catalog, &keys, limits, options, progress);
    }

    let view = SceneBlockView::new(scene, limits)?;
    let keys = view.page_keys().collect::<Vec<_>>();
    let workers = worker_count(threads, keys.len());
    if workers <= 1 {
        return build_mesh_with_view(scene, &view, catalog, &keys, limits, options, progress);
    }
    options.validate()?;

    let total_pages = keys.len() as u64;
    let completed_pages = AtomicU64::new(0);
    if let Some(progress) = progress {
        progress(0, total_pages);
    }

    let tables = if options.structured {
        PaletteTables::new_structured(scene, catalog)
    } else {
        PaletteTables::new(scene, catalog)
    };
    let cursor = AtomicUsize::new(0);
    let abort = AtomicBool::new(false);
    let quads = AtomicU64::new(0);
    let vertices = AtomicU64::new(0);
    let page_count = AtomicU64::new(0);

    let results: Result<Vec<WorkerBuild>, MeshError> = thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| -> Result<WorkerBuild, MeshError> {
                    let mut local_pages = Vec::new();
                    let mut local_stats = MeshStatistics::default();
                    let mut hint = PageCapacityHint::default();
                    loop {
                        if abort.load(Ordering::Relaxed) {
                            break;
                        }
                        let index = cursor.fetch_add(1, Ordering::Relaxed);
                        let Some(&coord) = keys.get(index) else {
                            break;
                        };

                        let origin = match page_origin_of(coord) {
                            Ok(origin) => origin,
                            Err(error) => {
                                abort.store(true, Ordering::Relaxed);
                                return Err(error);
                            }
                        };
                        let page = match build_page(
                            scene,
                            &view,
                            &tables,
                            origin,
                            options,
                            &mut hint,
                            PageMode::Build,
                        ) {
                            Ok(page) => page,
                            Err(error) => {
                                abort.store(true, Ordering::Relaxed);
                                return Err(error);
                            }
                        };

                        if let Some(progress) = progress {
                            let done = completed_pages.fetch_add(1, Ordering::Relaxed) + 1;
                            progress(done, total_pages);
                        }

                        accumulate_statistics(&mut local_stats, &page.statistics);

                        if !page.quads.is_empty() {
                            let count = page.quads.len() as u64;
                            let total_quads = quads.fetch_add(count, Ordering::Relaxed) + count;
                            let total_vertices =
                                vertices.fetch_add(count * 4, Ordering::Relaxed) + count * 4;
                            let total_pages = page_count.fetch_add(1, Ordering::Relaxed) + 1;
                            if total_quads > limits.max_quads as u64
                                || total_vertices > limits.max_vertices as u64
                                || total_pages > limits.max_pages as u64
                            {
                                abort.store(true, Ordering::Relaxed);
                            }
                            local_pages.push((
                                page.origin,
                                PageQuads {
                                    quads: page.quads,
                                    float_positions: page.float_positions,
                                    float_normals: page.float_normals,
                                    instances: page.instances,
                                },
                            ));
                        }
                    }
                    Ok(WorkerBuild {
                        pages: local_pages,
                        statistics: local_stats,
                    })
                })
            })
            .collect();

        let mut all = Vec::new();
        for handle in handles {
            all.push(handle.join().expect("mesh worker panicked")?);
        }
        Ok(all)
    });

    let worker_results = results?;
    if abort.load(Ordering::Relaxed) {
        return Err(limit_error(
            quads.load(Ordering::Relaxed),
            vertices.load(Ordering::Relaxed),
            page_count.load(Ordering::Relaxed),
            limits,
        ));
    }

    let mut pages = BTreeMap::new();
    let mut statistics = MeshStatistics::default();
    for worker_build in worker_results {
        for (origin, page_quads) in worker_build.pages {
            pages.insert(origin, page_quads);
        }
        accumulate_statistics(&mut statistics, &worker_build.statistics);
    }

    Ok(finish(pages, statistics, Some(&tables)))
}

/// Builds individual 16x16x16 pages on demand. The residency manager uses this
/// so it can construct only the pages it needs instead of retaining a full
/// scene mesh.
/// Clones share immutable scene indices and palette tables, with independent
/// per-worker capacity hints for background preparation.
#[derive(Clone)]
pub struct PageMesher<'a> {
    scene: &'a Scene,
    view: Arc<SceneBlockView<'a>>,
    tables: Arc<PaletteTables>,
    options: MeshBuildOptions,
    hint: PageCapacityHint,
}

impl<'a> PageMesher<'a> {
    pub fn new<C: BlockCatalog>(
        scene: &'a Scene,
        catalog: &C,
        limits: &MeshLimits,
        options: MeshBuildOptions,
    ) -> Result<Self, MeshError> {
        // The full builders validate before they build anything; a page mesher
        // that skipped it would emit instances whose quad_range is empty when
        // greedy merging keeps every quad in the pending list.
        options.validate()?;
        let view = SceneBlockView::new(scene, limits)?;
        let tables = PaletteTables::new(scene, catalog);
        Ok(Self {
            scene,
            view: Arc::new(view),
            tables: Arc::new(tables),
            options,
            hint: PageCapacityHint::default(),
        })
    }

    /// Every non-air page origin in deterministic order.
    pub fn page_origins(&self) -> impl Iterator<Item = [i32; 3]> + '_ {
        self.view
            .page_keys()
            .filter_map(|coord| page_origin_of(coord).ok())
    }

    /// Build one page. `origin` must be aligned to the 16-block page grid.
    pub fn build_page(&mut self, origin: [i32; 3]) -> Result<MeshPage, MeshError> {
        if origin.iter().any(|value| value.rem_euclid(16) != 0) {
            return Err(MeshError::coordinate(
                "page origin must be aligned to the 16-block grid",
            ));
        }
        let page = build_page(
            self.scene,
            &self.view,
            &self.tables,
            origin,
            self.options,
            &mut self.hint,
            PageMode::Build,
        )?;
        Ok(MeshPage {
            origin: page.origin,
            quads: page.quads,
            float_positions: page.float_positions,
            float_normals: page.float_normals,
            instances: page.instances,
        })
    }
}

struct WorkerBuild {
    pages: Vec<([i32; 3], PageQuads)>,
    statistics: MeshStatistics,
}

struct PageBuild {
    origin: [i32; 3],
    quads: Vec<Quad>,
    float_positions: Vec<[[f32; 3]; 4]>,
    float_normals: Vec<[f32; 3]>,
    position_packing: PositionPacking,
    statistics: MeshStatistics,
    instances: Vec<BlockInstance>,
}

struct PageQuads {
    quads: Vec<Quad>,
    float_positions: Vec<[[f32; 3]; 4]>,
    float_normals: Vec<[f32; 3]>,
    instances: Vec<BlockInstance>,
}

fn build_page(
    scene: &Scene,
    view: &SceneBlockView<'_>,
    tables: &PaletteTables,
    origin: [i32; 3],
    options: MeshBuildOptions,
    hint: &mut PageCapacityHint,
    mode: PageMode,
) -> Result<PageBuild, MeshError> {
    let base = [
        i64::from(origin[0]),
        i64::from(origin[1]),
        i64::from(origin[2]),
    ];
    let end = [base[0] + 16, base[1] + 16, base[2] + 16];
    let grid = PageGrid::fill(scene, view, tables, origin);
    let non_air = grid.inner_non_air();
    let capacity = if mode == PageMode::Build {
        hint.capacity(non_air)
    } else {
        0
    };
    let page_key = [
        origin[0].div_euclid(16),
        origin[1].div_euclid(16),
        origin[2].div_euclid(16),
    ];
    let position_packing = if options.quantize_positions {
        PositionPacking::Quantize
    } else {
        PositionPacking::Exact
    };
    let mut page = PageBuild {
        origin,
        quads: Vec::with_capacity(capacity),
        float_positions: Vec::new(),
        float_normals: Vec::new(),
        position_packing,
        statistics: MeshStatistics::default(),
        instances: Vec::new(),
    };
    let mut pending: Option<Vec<PendingQuad>> = options.greedy.then(Vec::new);

    for &region_index in view.regions_for_page(page_key) {
        let region = &scene.regions[region_index];
        let region_end = [
            region.origin[0] + i64::from(region.size[0]),
            region.origin[1] + i64::from(region.size[1]),
            region.origin[2] + i64::from(region.size[2]),
        ];
        let start = [
            base[0].max(region.origin[0]),
            base[1].max(region.origin[1]),
            base[2].max(region.origin[2]),
        ];
        let stop = [
            end[0].min(region_end[0]),
            end[1].min(region_end[1]),
            end[2].min(region_end[2]),
        ];
        if (0..3).any(|axis| start[axis] >= stop[axis]) {
            continue;
        }

        for y in start[1]..stop[1] {
            for z in start[2]..stop[2] {
                for x in start[0]..stop[0] {
                    let local = [
                        usize::try_from(x - base[0] + 1).expect("page-local x"),
                        usize::try_from(y - base[1] + 1).expect("page-local y"),
                        usize::try_from(z - base[2] + 1).expect("page-local z"),
                    ];
                    let cell = grid.get(local);
                    if cell.is_empty() || cell.region as usize != region_index {
                        continue;
                    }
                    let Some(palette_block) = tables.block(cell) else {
                        continue;
                    };
                    let local_index = PageGrid::local_index(local);

                    page.statistics.blocks_visited += 1;
                    if palette_block.is_air {
                        continue;
                    }

                    page.statistics.blocks_rendered += 1;
                    if !palette_block.block.known {
                        page.statistics.unknown_blocks += 1;
                    }

                    if palette_block.occludes
                        && palette_block.all_quads_cullable
                        && grid.all_neighbors_occlude(local_index)
                    {
                        continue;
                    }

                    let local_position = [
                        (x - base[0]) as f32,
                        (y - base[1]) as f32,
                        (z - base[2]) as f32,
                    ];

                    if let Some(fluid) = palette_block.fluid {
                        let style = if palette_block.waterlogged {
                            tables
                                .water_style()
                                .expect("waterlogged blocks require a water style")
                        } else {
                            &palette_block.block
                        };
                        fluid::emit_fluid_block(
                            &mut page,
                            &grid,
                            tables,
                            local_index,
                            local_position,
                            style,
                            fluid,
                            mode,
                        );
                        if !palette_block.waterlogged {
                            continue;
                        }
                    }

                    // Structured builds collect the per-instance view of this
                    // block alongside the quads: which model quads survived
                    // face culling and the AO each one received. Fluid blocks
                    // never reach here because their geometry is synthesised
                    // from the neighbourhood rather than the shared model.
                    let mut visible_quads: Vec<u8> = Vec::new();
                    let mut instance_ao: Vec<[u8; 4]> = Vec::new();
                    let collecting = options.structured && mode == PageMode::Build;
                    let quad_start = page.quads.len() as u32;

                    for (quad_index, (model_quad, cached)) in palette_block
                        .block
                        .model
                        .quads
                        .iter()
                        .zip(&palette_block.quad_cache)
                        .enumerate()
                    {
                        if should_cull(&grid, tables, local_index, palette_block, model_quad) {
                            continue;
                        }

                        let layer = model_quad.layer.unwrap_or(palette_block.block.layer);
                        page.statistics.add_quad(layer);
                        if mode == PageMode::Count {
                            continue;
                        }

                        let color = if model_quad.texture == NO_TEXTURE {
                            palette_block.block.color
                        } else {
                            model_quad.tint
                        };
                        let ao = if palette_block.block.model.ambient_occlusion {
                            std::array::from_fn(|index| {
                                let corner = model_quad.vertices[index];
                                vertex_ao(&grid, local_index, model_quad, corner)
                            })
                        } else {
                            [3, 3, 3, 3]
                        };
                        if collecting {
                            visible_quads.push(quad_index as u8);
                            instance_ao.push(ao);
                        }
                        let vertices = std::array::from_fn(|index| {
                            let corner = model_quad.vertices[index];
                            Vertex {
                                position: [
                                    local_position[0] + corner[0] / 16.0,
                                    local_position[1] + corner[1] / 16.0,
                                    local_position[2] + corner[2] / 16.0,
                                ],
                                uv: cached.uvs[index],
                            }
                        });

                        if let Some(pending) = &mut pending {
                            pending.push(PendingQuad {
                                vertices,
                                normal: model_quad.normal,
                                color: color.to_array(),
                                ao,
                                texture: model_quad.texture,
                                layer,
                                shade: model_quad.shade,
                            });
                        } else {
                            push_quad(
                                &mut page.quads,
                                Quad::new_with_packing(
                                    vertices,
                                    model_quad.normal,
                                    color.to_array(),
                                    ao,
                                    model_quad.texture,
                                    layer,
                                    model_quad.shade,
                                    &mut page.float_positions,
                                    &mut page.float_normals,
                                    position_packing,
                                ),
                            );
                        }
                    }

                    if collecting && !visible_quads.is_empty() {
                        let quad_end = page.quads.len() as u32;
                        debug_assert_eq!(
                            (quad_end - quad_start) as usize,
                            visible_quads.len(),
                            "one page quad per visible model quad in structured mode"
                        );
                        page.instances.push(BlockInstance {
                            position: [
                                i32::try_from(x - base[0]).expect("page-local x fits i32"),
                                i32::try_from(y - base[1]).expect("page-local y fits i32"),
                                i32::try_from(z - base[2]).expect("page-local z fits i32"),
                            ],
                            state_id: palette_block.state_id,
                            visible_quads,
                            ao: instance_ao,
                            quad_range: (quad_start, quad_end),
                        });
                    }
                }
            }
        }
    }

    if mode == PageMode::Build {
        if let Some(mut pending) = pending {
            merge_page_quads(&mut pending, &mut page.statistics);
            page.quads.reserve(pending.len());
            for quad in pending {
                page.quads.push(Quad::new_with_packing(
                    quad.vertices,
                    quad.normal,
                    quad.color,
                    quad.ao,
                    quad.texture,
                    quad.layer,
                    quad.shade,
                    &mut page.float_positions,
                    &mut page.float_normals,
                    position_packing,
                ));
            }
        }
        hint.observe(page.quads.len(), non_air);
        // A page far below the estimate would hold its reserved slots for the
        // life of the mesh. Shrinking such outliers is one copy of a small
        // page; ordinary pages keep the hint's margin.
        if page.quads.capacity() > page.quads.len().saturating_mul(2).saturating_add(128) {
            page.quads.shrink_to_fit();
        }
    }

    Ok(page)
}

fn add_page(
    pages: &mut BTreeMap<[i32; 3], PageQuads>,
    statistics: &mut MeshStatistics,
    page: PageBuild,
    limits: &MeshLimits,
) -> Result<(), MeshError> {
    if page.quads.is_empty() {
        merge_page(pages, statistics, page);
        return Ok(());
    }

    let quads = page.quads.len() as u64;
    if statistics.quads + quads > limits.max_quads as u64 {
        return Err(MeshError::limit(format!(
            "mesh exceeds {} quads",
            limits.max_quads
        )));
    }
    if statistics.vertices + quads * 4 > limits.max_vertices as u64 {
        return Err(MeshError::limit(format!(
            "mesh exceeds {} vertices",
            limits.max_vertices
        )));
    }
    if !pages.contains_key(&page.origin) && pages.len() >= limits.max_pages {
        return Err(MeshError::page_limit(format!(
            "mesh exceeds {} pages",
            limits.max_pages
        )));
    }

    merge_page(pages, statistics, page);
    Ok(())
}

fn merge_page(
    pages: &mut BTreeMap<[i32; 3], PageQuads>,
    statistics: &mut MeshStatistics,
    page: PageBuild,
) {
    accumulate_statistics(statistics, &page.statistics);
    if !page.quads.is_empty() {
        pages.insert(
            page.origin,
            PageQuads {
                quads: page.quads,
                float_positions: page.float_positions,
                float_normals: page.float_normals,
                instances: page.instances,
            },
        );
    }
}

fn finish(
    pages: BTreeMap<[i32; 3], PageQuads>,
    mut statistics: MeshStatistics,
    tables: Option<&PaletteTables>,
) -> Mesh {
    statistics.pages = pages.len() as u64;
    let pages = pages
        .into_iter()
        .map(|(origin, page)| MeshPage {
            origin,
            quads: page.quads,
            float_positions: page.float_positions,
            float_normals: page.float_normals,
            instances: page.instances,
        })
        .collect();
    let states: Vec<crate::mesh::StateGeometry> = tables
        .and_then(PaletteTables::state_models)
        .map(|models| {
            models
                .iter()
                .map(|state| crate::mesh::StateGeometry {
                    name: state.name.clone(),
                    model: std::sync::Arc::clone(&state.model),
                    color: state.color,
                })
                .collect()
        })
        .unwrap_or_default();
    let state_names: Vec<String> = states.iter().map(|state| state.name.clone()).collect();
    Mesh {
        pages,
        statistics,
        states,
        state_names,
    }
}
fn accumulate_statistics(target: &mut MeshStatistics, source: &MeshStatistics) {
    target.blocks_visited += source.blocks_visited;
    target.blocks_rendered += source.blocks_rendered;
    target.unknown_blocks += source.unknown_blocks;
    target.quads += source.quads;
    target.vertices += source.vertices;
    target.opaque_quads += source.opaque_quads;
    target.cutout_quads += source.cutout_quads;
    target.translucent_quads += source.translucent_quads;
}

fn limit_error(quads: u64, vertices: u64, pages: u64, limits: &MeshLimits) -> MeshError {
    if quads > limits.max_quads as u64 {
        MeshError::limit(format!("mesh exceeds {} quads", limits.max_quads))
    } else if vertices > limits.max_vertices as u64 {
        MeshError::limit(format!("mesh exceeds {} vertices", limits.max_vertices))
    } else {
        debug_assert!(pages > limits.max_pages as u64);
        MeshError::page_limit(format!("mesh exceeds {} pages", limits.max_pages))
    }
}

fn page_origin_of(coord: [i32; 3]) -> Result<[i32; 3], MeshError> {
    let mut origin = [0i32; 3];
    for (axis, value) in origin.iter_mut().enumerate() {
        let page = i64::from(coord[axis]) * 16;
        *value = i32::try_from(page).map_err(|_| {
            MeshError::coordinate(format!("page origin {page} does not fit in i32"))
        })?;
    }
    Ok(origin)
}

fn should_cull(
    grid: &PageGrid,
    tables: &PaletteTables,
    local_index: usize,
    block: &PaletteBlock,
    quad: &ModelQuad,
) -> bool {
    let Some(cullface) = quad.cullface else {
        return false;
    };

    let index = local_index.wrapping_add_signed(PageGrid::face_delta(cullface));
    if grid.occludes_index(index) {
        return true;
    }
    let Some(neighbor) = tables.block(grid.cell_at_index(index)) else {
        return false;
    };
    if neighbor.is_air {
        return false;
    }

    neighbor.state_id == block.state_id
}

fn vertex_ao(grid: &PageGrid, local_index: usize, quad: &ModelQuad, corner: [f32; 3]) -> u8 {
    let Some(face) = quad.cullface else {
        return 3;
    };

    let (u_axis, v_axis) = face.tangents();
    let u = corner[u_axis];
    let v = corner[v_axis];
    if !(u == 0.0 || u == 16.0) || !(v == 0.0 || v == 16.0) {
        return 3;
    }

    let du = if u == 16.0 { 1 } else { -1 };
    let dv = if v == 16.0 { 1 } else { -1 };
    let normal = face.offset();
    let side1 = shifted(normal, u_axis, du);
    let side2 = shifted(normal, v_axis, dv);
    let corner_pos = {
        let mut offset = shifted(normal, u_axis, du);
        offset[v_axis] += dv as i32;
        offset
    };

    let s1 = occludes_offset(grid, local_index, side1);
    let s2 = occludes_offset(grid, local_index, side2);
    let c = occludes_offset(grid, local_index, corner_pos);
    if s1 && s2 {
        return 0;
    }

    match u8::from(s1) + u8::from(s2) + u8::from(c) {
        0 => 3,
        1 => 2,
        2 => 1,
        _ => 0,
    }
}

fn occludes_offset(grid: &PageGrid, local_index: usize, offset: [i32; 3]) -> bool {
    grid.occludes_index(local_index.wrapping_add_signed(PageGrid::offset_delta(offset)))
}

fn shifted(base: [i64; 3], axis: usize, delta: i64) -> [i32; 3] {
    let mut position = [base[0] as i32, base[1] as i32, base[2] as i32];
    position[axis] += delta as i32;
    position
}
