mod capture;
mod fixed;
mod index;
mod navigation;
mod reuse;
use super::*;
use crate::block_entity::{DetailSnapshot, DetailTarget, prepare_details};
use crate::mesh::{FaceMode, PageIndex};
use crate::snapshot::{Record, Summary, Templates, records, visit_records};
use crate::texture::TextureOffsets;
use crate::{EntityQuad, PageBuilder, TextureSources};
use blockscope_mesh::{
    MeshBatchSink, MeshPage, MeshStatistics, MeshStream, ModelQuad, block_render_bounds,
    check_page_budget,
};
use index::IndexedRecord;
use reuse::Source;
use std::ops::{ControlFlow, Deref};
use std::sync::Arc;

const BATCH_QUADS: usize = 4096;
const PARALLEL_QUADS: usize = 65536;

/// The material models and texture passes determine how many faces a record emits.
/// Keep them readable through the stream without allowing either table to be replaced.
pub struct SceneStreamAssets {
    pub snapshot: MaterialSnapshot,
    pub textures: TextureSet,
}

/// Source indices refer exclusively to the borrowed scene for every camera view.
pub struct PreparedSceneStream<'a> {
    scene: Source<'a>,
    reuse: Option<reuse::Tables>,
    assets: SceneStreamAssets,
    pub report: SceneRenderReport,
    pub render_bounds: Bounds,
    pub requires_cpu: bool,
    pub uses_supplemental_portal: bool,
    options: ScenePreparationOptions,
    remaining: MeshLimits,
    suppressed: BTreeSet<[i64; 3]>,
    supplement: Option<Supplement>,
}

impl Deref for PreparedSceneStream<'_> {
    type Target = SceneStreamAssets;

    fn deref(&self) -> &Self::Target {
        &self.assets
    }
}

struct Supplement {
    resources: Resources,
    offsets: TextureOffsets,
    limits: EntityMeshLimits,
    entities: PageIndex<IndexedRecord>,
    templates: Templates,
    fixed: fixed::Models,
    details: Option<DetailSnapshot>,
    statistics: EntityMeshStatistics,
}

/// Resolve resources, diagnostics and camera bounds without retaining emitted faces.
/// Check the block page budget here; quad and vertex quotas that depend on
/// emitted block geometry are enforced by `try_stream_pages`.
pub fn prepare_scene_stream<'a>(
    scene: &'a Scene,
    materials: Option<&MaterialSet>,
    limits: &MeshLimits,
    options: ScenePreparationOptions,
) -> Result<PreparedSceneStream<'a>, ScenePreparationError> {
    prepare_scene_stream_with_phases(scene, materials, limits, options, |_| {})
}

/// Like [`prepare_scene_stream`], notifying the caller before each preparation
/// phase. No phase is repeated to collect diagnostics.
pub fn prepare_scene_stream_with_phases<'a>(
    scene: &'a Scene,
    materials: Option<&MaterialSet>,
    limits: &MeshLimits,
    options: ScenePreparationOptions,
    phase: impl FnMut(&'static str),
) -> Result<PreparedSceneStream<'a>, ScenePreparationError> {
    prepare(Source::Borrowed(scene), materials, limits, options, phase)
}

fn prepare<'a>(
    input: Source<'a>,
    materials: Option<&MaterialSet>,
    limits: &MeshLimits,
    options: ScenePreparationOptions,
    phase: impl FnMut(&'static str),
) -> Result<PreparedSceneStream<'a>, ScenePreparationError> {
    prepare_stream::<false, ()>(
        input,
        materials,
        limits,
        options,
        phase,
        |_, _, _| {},
        |()| {},
    )
}

fn prepare_stream<'a, const CAPTURE: bool, G: Default + Send>(
    input: Source<'a>,
    materials: Option<&MaterialSet>,
    limits: &MeshLimits,
    options: ScenePreparationOptions,
    mut phase: impl FnMut(&'static str),
    observe: impl Fn(&mut G, [i32; 3], Option<&EntityQuad>) + Sync,
    merge: impl FnMut(G),
) -> Result<PreparedSceneStream<'a>, ScenePreparationError> {
    let scene = &*input;
    let content = options.content;
    let limit = options.max_texture_bytes;
    phase("snapshot");
    with_snapshot(
        scene,
        materials,
        options.mesh.structured,
        limit,
        content.include_entities,
        |snapshot, source| {
            phase("scene_prepare");
            let extra_limits = EntityMeshLimits::from(limits);
            let mut resolutions = entities::Resolutions::default();
            let (resources, signs) = prepare_resources(
                scene,
                source,
                Some(&snapshot),
                &extra_limits,
                options,
                (CAPTURE && options.threads != 1).then_some(&mut resolutions),
            )?;
            let mut suppressed = BTreeSet::new();
            let mut requires_cpu = false;
            let mut uses_supplemental_portal = false;
            let (mut summary, mut textures, supplement) = if let Some(resources) = resources {
                let inputs = resources.inputs(Some(&snapshot), &extra_limits);
                let sources = TextureSources::merge_snapshots(
                    inputs.materials,
                    inputs.entities,
                    inputs.items,
                    inputs.text,
                )?;
                let mut entities = PageIndex::default();
                let offsets = sources.offsets();
                let mut templates = if content.include_entities {
                    Templates::build(scene, &inputs, offsets)
                } else {
                    Templates::default()
                };
                templates.resolutions = resolutions;
                let fixed = if content.include_entities {
                    fixed::Models::build(scene, &inputs, &sources.textures, offsets, &templates)
                } else {
                    fixed::Models::default()
                };
                let (mut summary, cpu, portal) = index::prepare::<CAPTURE, G>(
                    scene,
                    &inputs,
                    &sources.textures,
                    offsets,
                    &signs,
                    &templates,
                    &fixed,
                    options,
                    &mut entities,
                    observe,
                    merge,
                )?;
                // The replay index retains source records, not resolved poses.
                templates.resolutions = Default::default();
                requires_cpu = cpu;
                uses_supplemental_portal = portal;
                requires_cpu |= summary.statistics.billboards != 0;
                summary.statistics.pages = entities.pages.len() as u64;
                let mut textures = sources.textures;
                let details =
                    if content.include_block_entity_details && has_block_entity_details(scene) {
                        let mut details = DetailSnapshot::default();
                        (_, suppressed) = prepare_details(
                            scene,
                            source,
                            Some(&snapshot),
                            &resources.items,
                            resources.text.as_ref(),
                            &extra_limits,
                            &mut summary,
                            &mut textures,
                            DetailTarget::Stream(&mut details),
                        )?;
                        requires_cpu |= details.requires_cpu;
                        uses_supplemental_portal |= details.uses_portal;
                        Some(details)
                    } else {
                        None
                    };
                let supplement = Supplement {
                    resources,
                    offsets,
                    limits: extra_limits,
                    entities,
                    templates,
                    fixed,
                    details,
                    // CLI and service callers may edit the public report before replay.
                    statistics: summary.statistics.clone(),
                };
                (summary, textures, Some(supplement))
            } else {
                (
                    Summary {
                        statistics: EntityMeshStatistics::default(),
                        diagnostics: Vec::new(),
                        bounds: scene.bounds,
                    },
                    snapshot.textures().clone(),
                    None,
                )
            };
            let resources = finish_resources(
                scene,
                Some(&snapshot),
                supplement.as_ref().map(|s| &s.resources),
                &signs,
                &mut textures,
                &mut summary.diagnostics,
                limit,
            )?;
            let remaining = block_limits(limits, &summary.statistics)?;
            phase("bounds");
            options.mesh.validate()?;
            check_page_budget(scene, &remaining)?;
            let block_bounds = block_render_bounds(
                scene,
                &OwnedCatalog {
                    catalog: &snapshot,
                    suppressed: &suppressed,
                },
                &remaining,
                options.mesh,
            )?;
            let render_bounds = combined_bounds(block_bounds, summary.bounds);
            let report = SceneRenderReport {
                schema_version: 1,
                content,
                render_bounds: render_bounds.into(),
                entities: summary.statistics,
                diagnostics: summary.diagnostics,
                resources,
            };
            Ok(PreparedSceneStream {
                scene: input.clone(),
                reuse: None,
                assets: SceneStreamAssets { snapshot, textures },
                report,
                render_bounds,
                requires_cpu,
                uses_supplemental_portal,
                options,
                remaining,
                suppressed,
                supplement,
            })
        },
    )
}

impl PreparedSceneStream<'_> {
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn pull_limits(&self) -> Option<&MeshLimits> {
        let mesh = self.options.mesh;
        (!mesh.greedy && !mesh.quantize_positions && !mesh.structured).then_some(&self.remaining)
    }

    pub fn block_catalog(&self) -> impl BlockCatalog + '_ {
        OwnedCatalog {
            catalog: &self.snapshot,
            suppressed: &self.suppressed,
        }
    }

    pub fn supplement_statistics(&self) -> Option<&EntityMeshStatistics> {
        self.supplement.as_ref().map(|s| &s.statistics)
    }

    /// Emit each reusable display once, then its placements in submission order.
    /// Non-instanced records retain the page builder's rounding and billboard data.
    pub fn visit_placements(
        &self,
        keep: impl Fn([f32; 3], u16) -> bool + Sync,
        define: impl FnMut(&[EntityQuad], blockscope_mesh::DisplayScale) -> usize,
        place: impl FnMut(usize, [i32; 3], [f64; 3]),
        page: impl FnMut(MeshPage),
    ) -> Result<(), ScenePreparationError> {
        self.project_placements(keep, define, place, std::convert::identity, page, None)
    }

    /// Project independent page fragments on the replay workers, then publish
    /// them in their original order relative to translated instances. When
    /// a view supplies a sign-side filter, runs may split within a page.
    pub fn project_placements<T: Send>(
        &self,
        keep: impl Fn([f32; 3], u16) -> bool + Sync,
        mut define: impl FnMut(&[EntityQuad], blockscope_mesh::DisplayScale) -> usize,
        mut place: impl FnMut(usize, [i32; 3], [f64; 3]),
        project: impl Fn(MeshPage) -> T + Sync,
        mut page: impl FnMut(T),
        keep_side: Option<&(dyn Fn([f32; 3]) -> bool + Sync)>,
    ) -> Result<(), ScenePreparationError> {
        let Some(extra) = &self.supplement else {
            return Ok(());
        };
        let inputs = extra.resources.inputs(Some(&self.snapshot), &extra.limits);
        let mut ids = std::collections::HashMap::new();
        let shared = self.reuse.as_ref().map(|tables| {
            tables
                .templates
                .iter()
                .map(|&(r, id)| {
                    let (faces, mode) = extra.shared_faces(r, id).unwrap();
                    define(faces, mode)
                })
                .collect::<Vec<_>>()
        });
        let mut builder = PageBuilder::new(extra.limits.clone());
        let flush = |b: &mut PageBuilder| {
            std::mem::replace(b, PageBuilder::new(extra.limits.clone())).finish()
        };
        const WINDOW: usize = 262144;
        let threads = if cfg!(target_arch = "wasm32") {
            1
        } else {
            blockscope_scene::worker_count(self.options.threads, usize::MAX)
        };
        let workers = blockscope_parallel::Workers::new(threads);
        // Template placements and page fragments can alternate even within
        // a single page. Replay only the intervening record runs in parallel.
        enum Action {
            Pages,
            Place(usize, [i32; 3], [f64; 3]),
        }
        let mut pages = extra.entities.pages.iter().peekable();
        let mut actions = Vec::new();
        while pages.peek().is_some() {
            let mut n = 0;
            let mut jobs = Vec::new();
            while let Some((&origin, (count, records))) =
                pages.next_if(|(_, (count, _))| n == 0 || n + count <= WINDOW)
            {
                n += count;
                // Long runs of glowing text can fill the window with only a
                // few pages. Divide those runs without splitting any record.
                let chunk = if keep_side.is_some() {
                    records.len().div_ceil(count.div_ceil(WINDOW / threads))
                } else {
                    records.len()
                };
                let mut start = 0;
                for (j, &record) in records.iter().enumerate() {
                    if let Record::Entity(r, i) = record.source()
                        && let Some(item) =
                            self.scene.entity_instances.get(r).and_then(|v| v.get(i))
                    {
                        let region = &self.scene.regions[r];
                        let template = extra.templates.get(r, item.template() as usize);
                        let scale = item.scale();
                        let reusable =
                            scale.is_none() || template.is_some_and(|t| scale == t.scale);
                        let id = if reusable
                            && let (Some(tables), Some(shared)) = (&self.reuse, &shared)
                        {
                            tables.slots[r]
                                .get(item.template() as usize)
                                .copied()
                                .flatten()
                                .map(|slot| shared[slot.get() as usize - 1])
                        } else {
                            let key = (r, item.template(), scale.map(|v| v.map(f32::to_bits)));
                            *ids.entry(key).or_insert_with(|| {
                                let Some(t) = template else {
                                    let model = extra
                                        .fixed
                                        .get(r, item.template())
                                        .filter(|m| m.valid())?;
                                    return Some(define(
                                        &model.quads,
                                        blockscope_mesh::DisplayScale::None,
                                    ));
                                };
                                let scaled;
                                let t = if scale.is_some() && scale != t.scale {
                                    scaled = crate::snapshot::Template::build(
                                        &region.entities[item.template() as usize],
                                        crate::block_entity::version(&self.scene, region),
                                        &inputs,
                                        extra.offsets,
                                        t.quads.len(),
                                        scale,
                                    )?;
                                    &scaled
                                } else {
                                    t
                                };
                                let FaceMode::Display(mode) = t.mode else {
                                    return None;
                                };
                                Some(define(&t.quads, mode))
                            })
                        };
                        if let Some(id) = id {
                            if start < j {
                                for run in records[start..j].chunks(chunk) {
                                    jobs.push(run);
                                    actions.push(Action::Pages);
                                }
                            }
                            start = j + 1;
                            actions.push(Action::Place(
                                id,
                                origin,
                                std::array::from_fn(|a| {
                                    template.map_or(0., |t| t.offset[a])
                                        + (region.origin[a] as f64 + item.position[a])
                                }),
                            ));
                        }
                    }
                }
                for run in records[start..].chunks(chunk) {
                    jobs.push(run);
                    actions.push(Action::Pages);
                }
            }
            let mut results = workers
                .map(jobs, |_, records| {
                    let mut b = PageBuilder::new(extra.limits.clone());
                    visit_records::<false, EntityMeshError>(
                        &self.scene,
                        &inputs,
                        &self.textures,
                        extra.offsets,
                        &SignAudit {
                            keep_side,
                            ..Default::default()
                        },
                        &extra.templates,
                        records.iter().map(IndexedRecord::source),
                        |_, origin, q, m| {
                            if keep_face(q, m, &keep) {
                                b.push_face(origin, q, m)?;
                            }
                            Ok(())
                        },
                    )?;
                    Ok::<_, EntityMeshError>(
                        b.finish().into_iter().map(&project).collect::<Vec<_>>(),
                    )
                })
                .into_iter();
            for action in actions.drain(..) {
                match action {
                    Action::Place(id, origin, pos) => place(id, origin, pos),
                    Action::Pages => results.next().unwrap()?.into_iter().for_each(&mut page),
                }
            }
        }
        if let Some(details) = &extra.details {
            details.replay(
                &self.scene,
                &extra.resources.items,
                extra.resources.text.as_ref(),
                |origin, q, m| {
                    builder.push_face(origin, q, m)?;
                    if builder.quad_count() == 4096 {
                        flush(&mut builder)
                            .into_iter()
                            .map(&project)
                            .for_each(&mut page);
                    }
                    Ok::<_, EntityMeshError>(())
                },
            )?;
            builder.finish().into_iter().map(project).for_each(page);
        }
        Ok(())
    }

    /// Owner selection assumes independent models with their original
    /// coordinates and no replacement of an opaque face by another pass.
    pub fn can_filter_owners(&self) -> bool {
        let mesh = self.options.mesh;
        !mesh.greedy && !mesh.quantize_positions && !mesh.structured && self.suppressed.is_empty()
    }

    /// Blocks precede entities/signs, then block details. Each layer is ordered by
    /// origin. Fragments of a dense page count as one logical page in the result.
    pub fn try_stream_pages<E>(
        &self,
        progress: Option<PageProgress<'_>>,
        sink: impl FnMut(Vec<MeshPage>) -> ControlFlow<E>,
    ) -> Result<ControlFlow<E, MeshStatistics>, ScenePreparationError> {
        self.try_stream_pages_with_filter(progress, None, sink)
    }

    /// A renderer may discard block model faces while retaining logical counts.
    /// With a filter, consecutive fragments can share a block page origin.
    /// Supplemental geometry always reaches the renderer.
    pub fn try_stream_pages_with_filter<E>(
        &self,
        progress: Option<PageProgress<'_>>,
        keep: Option<&dyn Fn(&ModelQuad) -> bool>,
        mut sink: impl FnMut(Vec<MeshPage>) -> ControlFlow<E>,
    ) -> Result<ControlFlow<E, MeshStatistics>, ScenePreparationError> {
        self.try_stream_to(progress, keep, &mut sink)
    }

    /// Stream ordered pages, allowing the sink to prepare during block builds.
    pub fn try_stream_to<E>(
        &self,
        progress: Option<PageProgress<'_>>,
        keep: Option<&dyn Fn(&ModelQuad) -> bool>,
        sink: &mut impl MeshBatchSink<E>,
    ) -> Result<ControlFlow<E, MeshStatistics>, ScenePreparationError> {
        self.try_stream_visible_to(progress, keep, None, sink)
    }

    /// Only filter block owners. Supplemental geometry still shares the
    /// renderer's depth buffer and ordered translucent pass.
    pub fn try_stream_visible_to<E>(
        &self,
        progress: Option<PageProgress<'_>>,
        keep: Option<&dyn Fn(&ModelQuad) -> bool>,
        visible: Option<&dyn blockscope_mesh::OwnerFilter>,
        sink: &mut impl MeshBatchSink<E>,
    ) -> Result<ControlFlow<E, MeshStatistics>, ScenePreparationError> {
        let stream = MeshStream {
            scene: &self.scene,
            limits: &self.remaining,
            threads: self.options.threads,
            options: self.options.mesh,
            progress,
        };
        let catalog = OwnedCatalog {
            catalog: &self.snapshot,
            suppressed: &self.suppressed,
        };
        let blocks = if let Some(visible) = visible {
            stream.try_stream_visible_to(&catalog, keep, visible, sink)?
        } else {
            stream.try_stream_to(&catalog, keep, sink)?
        };
        let mut stats = match blocks {
            ControlFlow::Break(error) => return Ok(ControlFlow::Break(error)),
            ControlFlow::Continue(stats) => stats,
        };
        if let Some(extra) = &self.supplement {
            match extra.replay(
                &self.scene,
                &self.snapshot,
                &self.textures,
                self.options.threads,
                false,
                sink,
            ) {
                Ok(()) => (),
                Err(ReplayError::Sink(error)) => return Ok(ControlFlow::Break(error)),
                Err(ReplayError::Geometry(error)) => return Err(error.into()),
            }
        }
        self.add_supplement_statistics(&mut stats);
        Ok(ControlFlow::Continue(stats))
    }

    pub fn add_supplement_statistics(&self, stats: &mut MeshStatistics) {
        if let Some(entities) = self.supplement_statistics() {
            stats.pages += entities.pages;
            stats.quads += entities.quads;
            stats.vertices += entities.vertices;
            stats.opaque_quads += entities.opaque_quads;
            stats.cutout_quads += entities.cutout_quads;
            stats.translucent_quads += entities.translucent_quads;
        }
    }

    /// Replacement models must hide the original faces, but not water or AO.
    pub fn suppressed_blocks(&self) -> &BTreeSet<[i64; 3]> {
        &self.suppressed
    }

    /// Emit only geometry outside the block palette, using the merged texture IDs.
    pub fn try_stream_supplement<E>(
        &self,
        mut sink: impl FnMut(Vec<MeshPage>) -> ControlFlow<E>,
    ) -> Result<ControlFlow<E>, ScenePreparationError> {
        if let Some(extra) = &self.supplement {
            match extra.replay(
                &self.scene,
                &self.snapshot,
                &self.textures,
                self.options.threads,
                true,
                &mut sink,
            ) {
                Ok(()) => (),
                Err(ReplayError::Sink(error)) => return Ok(ControlFlow::Break(error)),
                Err(ReplayError::Geometry(error)) => return Err(error.into()),
            }
        }
        Ok(ControlFlow::Continue(()))
    }
}

enum ReplayError<E> {
    Sink(E),
    Geometry(EntityMeshError),
}

impl<E> From<EntityMeshError> for ReplayError<E> {
    fn from(error: EntityMeshError) -> Self {
        Self::Geometry(error)
    }
}

impl Supplement {
    fn replay<E>(
        &self,
        scene: &Scene,
        snapshot: &MaterialSnapshot,
        textures: &TextureSet,
        threads: u32,
        unfiltered: bool,
        sink: &mut impl MeshBatchSink<E>,
    ) -> Result<(), ReplayError<E>> {
        let inputs = self.resources.inputs(Some(snapshot), &self.limits);
        let mut batch = Batch {
            builder: PageBuilder::new(self.limits.clone()),
            limits: &self.limits,
            sink,
        };
        let pages = &self.entities.pages;
        let parallel = !cfg!(target_arch = "wasm32") && threads != 1;
        if parallel
            && unfiltered
            && self.statistics.quads >= (4 * BATCH_QUADS) as u64
            && pages
                .values()
                .flat_map(|(_, records)| records)
                .all(|r| r.faces() <= BATCH_QUADS)
        {
            self.replay_unfiltered(scene, &inputs, textures, threads, batch.sink)?;
        } else if parallel
            && pages.len() >= 16
            && self.statistics.quads >= PARALLEL_QUADS as u64
            && pages.values().all(|(count, _)| *count <= 8192)
            && batch.sink.parallel_entity_filter().is_some()
        {
            let workers = blockscope_parallel::Workers::new(blockscope_scene::worker_count(
                threads,
                pages.len(),
            ));
            let mut remaining = pages.values().peekable();
            while remaining.peek().is_some() {
                // Charge the full prepared count before culling. A page owns
                // its float tables and records, and results stay in page order.
                let mut jobs = Vec::new();
                let mut quads = 0;
                while let Some((count, records)) =
                    remaining.next_if(|(n, _)| quads + n <= PARALLEL_QUADS)
                {
                    quads += count;
                    jobs.push(records);
                }
                let results = {
                    let keep = batch.sink.parallel_entity_filter().unwrap();
                    workers.map(jobs, |_, records| {
                        let mut builder = PageBuilder::new(self.limits.clone());
                        visit_records::<false, EntityMeshError>(
                            scene,
                            &inputs,
                            textures,
                            self.offsets,
                            &SignAudit::default(),
                            &self.templates,
                            records.iter().map(IndexedRecord::source),
                            |_, origin, quad, mode| {
                                if keep_face(quad, mode, &keep) {
                                    builder.push_face(origin, quad, mode)?;
                                }
                                Ok(())
                            },
                        )?;
                        Ok::<_, EntityMeshError>(builder.finish())
                    })
                };
                for result in results {
                    let pages = result?;
                    if !pages.is_empty()
                        && let ControlFlow::Break(e) = batch.sink.push(pages)
                    {
                        return Err(ReplayError::Sink(e));
                    }
                }
            }
        } else {
            for (_, records) in pages.values() {
                visit_records::<false, _>(
                    scene,
                    &inputs,
                    textures,
                    self.offsets,
                    &SignAudit::default(),
                    &self.templates,
                    records.iter().map(IndexedRecord::source),
                    |_, origin, quad, mode| batch.push(origin, quad, mode),
                )?;
            }
            batch.flush()?;
        }
        if let Some(details) = &self.details {
            details.replay(
                scene,
                &self.resources.items,
                self.resources.text.as_ref(),
                |origin, quad, mode| batch.push(origin, quad, mode),
            )?;
            batch.flush()?;
        }
        Ok(())
    }
}

fn fixed_face(quad: &EntityQuad, mode: FaceMode) -> bool {
    !matches!(mode, FaceMode::Model(_)) && quad.billboard == blockscope_mesh::BillboardMode::None
}

fn keep_face(quad: &EntityQuad, mode: FaceMode, keep: impl FnOnce([f32; 3], u16) -> bool) -> bool {
    !fixed_face(quad, mode) || keep(quad.normal.map(|v| v as f32), quad.texture)
}

struct Batch<'a, F> {
    builder: PageBuilder,
    limits: &'a EntityMeshLimits,
    sink: &'a mut F,
}

impl<F> Batch<'_, F> {
    fn push<E>(
        &mut self,
        origin: [i32; 3],
        quad: &EntityQuad,
        mode: FaceMode,
    ) -> Result<(), ReplayError<E>>
    where
        F: MeshBatchSink<E>,
    {
        if !keep_face(quad, mode, |n, t| self.sink.keep_entity_face(n, t)) {
            return Ok(());
        }
        self.builder.push_face(origin, quad, mode)?;
        if self.builder.quad_count() == BATCH_QUADS {
            self.flush()?;
        }
        Ok(())
    }

    fn flush<E>(&mut self) -> Result<(), ReplayError<E>>
    where
        F: MeshBatchSink<E>,
    {
        if !self.builder.is_empty() {
            let pages = std::mem::replace(&mut self.builder, PageBuilder::new(self.limits.clone()))
                .finish();
            if let ControlFlow::Break(error) = self.sink.push(pages) {
                return Err(ReplayError::Sink(error));
            }
        }
        Ok(())
    }
}
