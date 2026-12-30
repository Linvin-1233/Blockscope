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
use std::ops::{ControlFlow, Deref};

/// The material models and texture passes determine how many faces a record emits.
/// Keep them readable through the stream without allowing either table to be replaced.
pub struct SceneStreamAssets {
    pub snapshot: MaterialSnapshot,
    pub textures: TextureSet,
}

/// Source indices refer exclusively to the borrowed scene for every camera view.
pub struct PreparedSceneStream<'a> {
    scene: &'a Scene,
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
    entities: PageIndex<Record>,
    templates: Templates,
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
    mut phase: impl FnMut(&'static str),
) -> Result<PreparedSceneStream<'a>, ScenePreparationError> {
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
            let extra_limits = entity_limits(limits);
            let (resources, signs) = prepare_resources(
                scene,
                source,
                Some(&snapshot),
                &extra_limits,
                content,
                limit,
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
                let templates = if content.include_entities {
                    Templates::build(scene, &inputs, offsets)
                } else {
                    Templates::default()
                };
                let mut summary = visit_records::<true, _>(
                    scene,
                    &inputs,
                    &sources.textures,
                    offsets,
                    &signs,
                    &templates,
                    records(scene, content),
                    |record, origin, quad, _| {
                        requires_cpu |=
                            sources.textures.entity_texture_pass(quad.texture).is_some();
                        uses_supplemental_portal |=
                            sources.textures.portal_inputs(quad.texture).is_some();
                        entities.push(&extra_limits, origin, record)
                    },
                )?;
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
                scene,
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
    /// Page-ordered placements when the entire supplement consists of
    /// translated display templates. Otherwise use the normal page stream.
    pub fn display_instances(&self) -> Option<impl Iterator<Item = ([f64; 3], &[EntityQuad])>> {
        let extra = self.supplement.as_ref()?;
        if extra.details.is_some() || self.scene.entity_instances.is_empty() {
            return None;
        }
        let placement = |record: &Record| {
            let Record::Entity(r, i) = *record else {
                return None;
            };
            let item = self.scene.entity_instances.get(r)?.get(i)?;
            let template = extra.templates.get(r, item.template() as usize)?;
            if item.scale().is_some() && item.scale() != template.scale {
                return None;
            }
            let origin = self.scene.regions[r].origin;
            let pos =
                std::array::from_fn(|a| template.offset[a] + (origin[a] as f64 + item.position[a]));
            Some((pos, template.quads.as_slice()))
        };
        let records = extra
            .entities
            .pages
            .values()
            .flat_map(|(_, records)| records);
        records.clone().try_for_each(|r| placement(r).map(|_| ()))?;
        Some(records.filter_map(placement))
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
            scene: self.scene,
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
                self.scene,
                &self.snapshot,
                &self.textures,
                self.options.threads,
                sink,
            ) {
                Ok(()) => (),
                Err(ReplayError::Sink(error)) => return Ok(ControlFlow::Break(error)),
                Err(ReplayError::Geometry(error)) => return Err(error.into()),
            }
            let entities = &extra.statistics;
            stats.pages += entities.pages;
            stats.quads += entities.quads;
            stats.vertices += entities.vertices;
            stats.opaque_quads += entities.opaque_quads;
            stats.cutout_quads += entities.cutout_quads;
            stats.translucent_quads += entities.translucent_quads;
        }
        Ok(ControlFlow::Continue(stats))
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
                self.scene,
                &self.snapshot,
                &self.textures,
                self.options.threads,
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
        sink: &mut impl MeshBatchSink<E>,
    ) -> Result<(), ReplayError<E>> {
        let inputs = self.resources.inputs(Some(snapshot), &self.limits);
        let mut batch = Batch {
            builder: PageBuilder::new(self.limits.clone()),
            limits: &self.limits,
            sink,
        };
        let pages = &self.entities.pages;
        let parallel = !cfg!(target_arch = "wasm32")
            && threads != 1
            && pages.len() >= 16
            && self.statistics.quads >= 65536
            && pages.values().all(|(count, _)| *count <= 8192)
            && batch.sink.parallel_entity_filter().is_some();
        if parallel {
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
                while let Some((count, records)) = remaining.next_if(|(n, _)| quads + n <= 65536) {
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
                            records.iter().copied(),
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
                    records.iter().copied(),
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

fn keep_face(quad: &EntityQuad, mode: FaceMode, keep: impl FnOnce([f32; 3], u16) -> bool) -> bool {
    matches!(mode, FaceMode::Model(_))
        || quad.billboard != blockscope_mesh::BillboardMode::None
        || keep(quad.normal.map(|v| v as f32), quad.texture)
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
        const BATCH_QUADS: usize = 4096;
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
