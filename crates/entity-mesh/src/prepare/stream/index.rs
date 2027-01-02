use super::*;
use crate::EntityMeshInputs;
use blockscope_parallel::Workers;

// Keep the replay cut count beside the discriminant without widening Record.
// Oversized records stay on the serial, interruptible replay path.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum IndexedRecord {
    Entity(usize, usize, u16),
    Block(usize, usize, u16),
}

impl IndexedRecord {
    fn new(source: Record, faces: usize) -> Self {
        let count = faces.min(BATCH_QUADS + 1) as u16;
        match source {
            Record::Entity(r, i) => Self::Entity(r, i, count),
            Record::Block(r, i) => Self::Block(r, i, count),
        }
    }

    pub(super) fn source(&self) -> Record {
        match *self {
            Self::Entity(r, i, _) => Record::Entity(r, i),
            Self::Block(r, i, _) => Record::Block(r, i),
        }
    }

    pub(super) fn faces(&self) -> usize {
        match *self {
            Self::Entity(_, _, n) | Self::Block(_, _, n) => n.into(),
        }
    }
}

struct Pass<'a> {
    scene: &'a Scene,
    inputs: &'a EntityMeshInputs<'a>,
    textures: &'a TextureSet,
    offsets: TextureOffsets,
    signs: &'a SignAudit<'a>,
    templates: &'a Templates,
    fixed: &'a fixed::Models,
}

struct Run<'a> {
    record: Record,
    origin: [i32; 3],
    faces: usize,
    model: Option<(&'a fixed::Model, [f64; 3])>,
}

impl Pass<'_> {
    fn model(&self, record: Record) -> Option<(&fixed::Model, [f64; 3])> {
        if self.fixed.is_empty() {
            return None;
        }
        let Record::Entity(r, i) = record else {
            return None;
        };
        let item = self.scene.entity_instances.get(r)?.get(i)?;
        let model = self.fixed.get(r, item.template())?;
        let world =
            std::array::from_fn(|a| self.scene.regions[r].origin[a] as f64 + item.position[a]);
        Some((model, world))
    }

    fn visit(
        &self,
        records: impl Iterator<Item = Record>,
        mut push: impl FnMut(Record, [i32; 3], usize) -> Result<(), EntityMeshError>,
        mut observe: impl FnMut([i32; 3], Option<&EntityQuad>),
    ) -> Result<(Summary, bool, bool), EntityMeshError> {
        let mut current: Option<Run<'_>> = None;
        let mut faces = 0;
        let mut cpu = false;
        let mut portal = false;
        let mut last_texture = None;
        let check_textures =
            self.textures.has_entity_texture_passes() || self.textures.has_effects();
        let mut finish = |run: Run<'_>| {
            if let Some((model, _)) = run.model {
                model.finish(run.faces);
            }
            push(run.record, run.origin, run.faces)
        };
        let result = visit_records::<true, EntityMeshError>(
            self.scene,
            self.inputs,
            self.textures,
            self.offsets,
            self.signs,
            self.templates,
            records,
            |record, origin, quad, mode| {
                self.inputs.limits.check_quads(faces)?;
                faces += 1;
                // Adjacent faces of a box or an outlined glyph usually use
                // the same texture. Both capabilities are sticky for this pass.
                if check_textures && last_texture != Some(quad.texture) {
                    cpu |= self.textures.entity_texture_pass(quad.texture).is_some();
                    portal |= self.textures.portal_inputs(quad.texture).is_some();
                    last_texture = Some(quad.texture);
                }
                observe(origin, (!cpu && fixed_face(quad, mode)).then_some(quad));
                if current
                    .as_ref()
                    .is_none_or(|run| run.record != record || run.origin != origin)
                {
                    if let Some(run) = current.take() {
                        finish(run)?;
                    }
                    current = Some(Run {
                        record,
                        origin,
                        faces: 0,
                        model: self.model(record),
                    });
                }
                let run = current.as_mut().unwrap();
                if let Some((model, world)) = run.model {
                    model.check(world, origin, run.faces, quad, mode);
                }
                run.faces += 1;
                Ok(())
            },
        );
        // Retain the successful prefix even if a later record was malformed.
        if let Some(run) = current {
            finish(run)?;
        }
        Ok((result?, cpu, portal))
    }
}

// Bound intermediate storage by a window of records, even for long text runs.
// Ordinary preparation uses the original larger windows and a zero-sized group.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare<const CAPTURE: bool, G: Default + Send>(
    scene: &Scene,
    inputs: &EntityMeshInputs,
    textures: &TextureSet,
    offsets: TextureOffsets,
    signs: &SignAudit,
    templates: &Templates,
    fixed: &fixed::Models,
    options: ScenePreparationOptions,
    index: &mut PageIndex<IndexedRecord>,
    observe: impl Fn(&mut G, [i32; 3], Option<&EntityQuad>) + Sync,
    mut merge: impl FnMut(G),
) -> Result<(Summary, bool, bool), EntityMeshError> {
    let pass = Pass {
        scene,
        inputs,
        textures,
        offsets,
        signs,
        templates,
        fixed,
    };
    let mut records = records(scene, options.content);
    let mut push = |record, origin, n| {
        index.push_many(&inputs.limits, origin, IndexedRecord::new(record, n), n)
    };
    let (group, window) = if CAPTURE { (32, 2048) } else { (256, 65536) };
    // grow_bounds repairs an initially empty axis at its first finite vertex.
    // That operation, unlike min/max on valid bounds, is order dependent.
    let parallel = !cfg!(target_arch = "wasm32")
        && options.threads != 1
        && (0..3).all(|a| scene.bounds.min[a] < scene.bounds.max_exclusive[a]);
    let mut size = window;
    if CAPTURE && parallel {
        size = 0;
        for (r, region) in scene.regions.iter().enumerate() {
            if options.content.include_entities {
                size += scene.entity_count(r);
            }
            if options.content.include_block_entity_details {
                size += region.block_entities.len();
            }
            if size >= window {
                break;
            }
        }
    }
    let threads = if parallel && size >= 512 {
        blockscope_scene::worker_count(options.threads, size.min(window).div_ceil(group))
    } else {
        1
    };
    if threads == 1 {
        return pass.visit(records, push, |_, _| {});
    }
    let mut total = Summary {
        statistics: Default::default(),
        bounds: scene.bounds,
        diagnostics: vec![],
    };
    let mut cpu = false;
    let mut portal = false;
    let workers = Workers::new(threads);
    let mut batch = Vec::new();
    loop {
        batch.clear();
        batch.extend(records.by_ref().take(window));
        if batch.is_empty() {
            break;
        }
        let results = workers.map(batch.chunks(group).collect(), |_, chunk| {
            let mut entries = Vec::with_capacity(chunk.len());
            let mut collected = G::default();
            let result = pass.visit(
                chunk.iter().copied(),
                |record, origin, n| {
                    entries.push((record, origin, n));
                    Ok(())
                },
                |origin, quad| observe(&mut collected, origin, quad),
            );
            (entries, result, collected)
        });
        for (entries, result, collected) in results {
            // Charge in source order before propagating a later geometry error.
            for (record, origin, n) in entries {
                push(record, origin, n)?;
            }
            let (summary, special, effect) = result?;
            cpu |= special;
            portal |= effect;
            total.bounds = combined_bounds(total.bounds, summary.bounds);
            total.statistics.merge(summary.statistics);
            total.diagnostics.extend(summary.diagnostics);
            if total.statistics.entities > inputs.limits.max_entities as u64 {
                return Err(EntityMeshError::limit(format!(
                    "entity mesh exceeds {} entities",
                    inputs.limits.max_entities
                )));
            }
            merge(collected);
        }
    }
    Ok((total, cpu, portal))
}

impl Supplement {
    pub(super) fn replay_unfiltered<E>(
        &self,
        scene: &Scene,
        inputs: &EntityMeshInputs<'_>,
        textures: &TextureSet,
        threads: u32,
        sink: &mut impl MeshBatchSink<E>,
    ) -> Result<(), ReplayError<E>> {
        let width = blockscope_scene::worker_count(threads, PARALLEL_QUADS / BATCH_QUADS);
        let workers = Workers::new(width);
        let mut records = self
            .entities
            .pages
            .values()
            .flat_map(|(_, records)| records)
            .peekable();
        let mut skip = 0;
        while records.peek().is_some() {
            // Clone only cursors. Jobs straddling a record each pack a disjoint
            // range, preserving the serial cut points and page-local float tables.
            let mut jobs = Vec::with_capacity(width);
            while jobs.len() < width && records.peek().is_some() {
                let start = records.clone();
                let first = skip;
                let mut count = 0;
                let mut remaining = BATCH_QUADS;
                while remaining > 0
                    && let Some(record) = records.peek()
                {
                    count += 1;
                    let faces = record.faces() - skip;
                    if faces > remaining {
                        skip += remaining;
                        break;
                    }
                    remaining -= faces;
                    records.next();
                    skip = 0;
                }
                jobs.push((start.take(count), first));
            }
            let results = workers.map(jobs, |_, (job, mut skip)| {
                let mut builder = PageBuilder::new(self.limits.clone());
                visit_records::<false, EntityMeshError>(
                    scene,
                    inputs,
                    textures,
                    self.offsets,
                    &SignAudit::default(),
                    &self.templates,
                    job.map(IndexedRecord::source),
                    |_, origin, quad, mode| {
                        if skip != 0 {
                            skip -= 1;
                        } else if builder.quad_count() < BATCH_QUADS {
                            builder.push_face(origin, quad, mode)?;
                        }
                        Ok(())
                    },
                )?;
                Ok::<_, EntityMeshError>(builder.finish())
            });
            for result in results {
                if let ControlFlow::Break(error) = sink.push(result?) {
                    return Err(ReplayError::Sink(error));
                }
            }
        }
        Ok(())
    }
}
