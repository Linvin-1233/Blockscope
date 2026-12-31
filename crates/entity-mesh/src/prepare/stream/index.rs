use super::*;
use crate::EntityMeshInputs;
use blockscope_parallel::Workers;

// Preparation needs bounds, diagnostics, and one source reference per record.
// Bound intermediate storage by a window of records, even for long text runs.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare(
    scene: &Scene,
    inputs: &EntityMeshInputs,
    textures: &TextureSet,
    offsets: TextureOffsets,
    signs: &SignAudit,
    templates: &Templates,
    fixed: &fixed::Models,
    options: ScenePreparationOptions,
    index: &mut PageIndex<Record>,
) -> Result<(Summary, bool, bool), EntityMeshError> {
    let mut records = records(scene, options.content);
    let mut total = Summary {
        statistics: Default::default(),
        bounds: scene.bounds,
        diagnostics: vec![],
    };
    let mut cpu = false;
    let mut portal = false;
    let workers = Workers::new(if cfg!(target_arch = "wasm32") {
        1
    } else {
        blockscope_scene::worker_count(options.threads, 256)
    });
    let mut batch = Vec::new();
    loop {
        batch.clear();
        batch.extend(records.by_ref().take(65536));
        if batch.is_empty() {
            break;
        }
        let results = workers.map(batch.chunks(256).collect(), |_, chunk| {
            let mut entries = Vec::with_capacity(chunk.len());
            let mut special = false;
            let mut effect = false;
            let mut current = None;
            let summary = visit_records::<true, EntityMeshError>(
                scene,
                inputs,
                textures,
                offsets,
                signs,
                templates,
                chunk.iter().copied(),
                |record, origin, quad, mode| {
                    special |= textures.entity_texture_pass(quad.texture).is_some();
                    effect |= textures.portal_inputs(quad.texture).is_some();
                    if let Some((r, o, n)) = entries.last_mut()
                        && *r == record
                        && *o == origin
                    {
                        *n += 1;
                    } else {
                        entries.push((record, origin, 1usize));
                        current = None;
                        if !fixed.is_empty()
                            && let Record::Entity(r, i) = record
                            && let Some(item) = scene.entity_instances.get(r).and_then(|v| v.get(i))
                            && let Some(model) = fixed.get(r, item.template())
                        {
                            current = Some((
                                model,
                                std::array::from_fn(|a| {
                                    scene.regions[r].origin[a] as f64 + item.position[a]
                                }),
                            ));
                        }
                    }
                    if let Some((model, world)) = current {
                        model.check(world, origin, entries.last().unwrap().2 - 1, quad, mode);
                    }
                    Ok(())
                },
            )?;
            Ok::<_, EntityMeshError>((summary, entries, special, effect))
        });
        for result in results {
            let (summary, entries, special, effect) = result?;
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
            for (record, origin, n) in entries {
                if !fixed.is_empty()
                    && let Record::Entity(r, i) = record
                    && let Some(item) = scene.entity_instances.get(r).and_then(|v| v.get(i))
                    && let Some(model) = fixed.get(r, item.template())
                {
                    model.finish(n);
                }
                index.push_many(&inputs.limits, origin, record, n)?;
            }
        }
    }
    Ok((total, cpu, portal))
}
