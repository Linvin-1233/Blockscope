use super::*;

impl PreparedSceneStream<'_> {
    /// Visit translated models in submission order. Page totals give the start
    /// of each page without adding per-record counts to the still renderer.
    pub fn visit_display_instances<E>(
        &self,
        on_error: impl Fn(EntityMeshError) -> E,
        mut place: impl FnMut(usize, [i32; 3], [f64; 3], &[EntityQuad]) -> Result<(), E>,
    ) -> Result<(), E> {
        let Some(extra) = &self.supplement else {
            return Ok(());
        };
        let inputs = extra.resources.inputs(Some(&self.snapshot), &extra.limits);
        let mut first = 0;
        for (&page, (count, records)) in &extra.entities.pages {
            let mut order = first;
            let mut start = 0;
            for (i, &record) in records.iter().enumerate() {
                let Some((pos, quads)) = extra.placement(&self.scene, record) else {
                    continue;
                };
                // Only a gap preceding a placement on the same page needs
                // counting. A trailing run is covered by the page total.
                if start < i {
                    visit_records::<false, EntityMeshError>(
                        &self.scene,
                        &inputs,
                        &self.textures,
                        extra.offsets,
                        &SignAudit::default(),
                        &extra.templates,
                        records[start..i].iter().copied(),
                        |_, _, _, _| {
                            order += 1;
                            Ok(())
                        },
                    )
                    .map_err(&on_error)?;
                }
                place(order, page, pos, quads)?;
                order += quads.len();
                start = i + 1;
            }
            first += count;
        }
        Ok(())
    }

    /// Build renderer-owned batches directly from the prepared geometry.
    /// Each worker starts at the original submission index of its pages.
    /// Supply one slot per reported quad excluding `visit_display_instances`.
    pub fn map_uninstanced<T: Send>(
        &self,
        workers: &blockscope_parallel::Workers,
        mut output: &mut [T],
        emit: impl Fn(usize, [i32; 3], &EntityQuad, Option<blockscope_mesh::ModelBillboard>) -> T + Sync,
    ) -> Result<(), EntityMeshError> {
        let Some(extra) = &self.supplement else {
            return Ok(());
        };
        let inputs = extra.resources.inputs(Some(&self.snapshot), &extra.limits);
        let wrong_size = || EntityMeshError::limit("incorrect uninstanced quad buffer length");
        let mut first = 0;
        let mut entities = Vec::new();
        for (count, records) in extra.entities.pages.values() {
            let shared: usize = records
                .iter()
                .filter_map(|&r| extra.placement(&self.scene, r))
                .map(|(_, q)| q.len())
                .sum();
            if *count != shared {
                let (slice, rest) = output
                    .split_at_mut_checked(count - shared)
                    .ok_or_else(wrong_size)?;
                output = rest;
                entities.push((first, records.as_slice(), slice));
            }
            first += count;
        }
        let model = |mode| match mode {
            FaceMode::Model(model) => Some(model),
            _ => None,
        };
        let batches = workers.map(entities.chunks_mut(16).collect(), |_, chunk| {
            for (first, records, slice) in chunk {
                let mut at = 0;
                let mut order = *first;
                let mut remaining = *records;
                while !remaining.is_empty() {
                    let n = remaining
                        .iter()
                        .position(|&r| extra.placement(&self.scene, r).is_some())
                        .unwrap_or(remaining.len());
                    if n > 0 {
                        visit_records::<false, EntityMeshError>(
                            &self.scene,
                            &inputs,
                            &self.textures,
                            extra.offsets,
                            &SignAudit::default(),
                            &extra.templates,
                            remaining[..n].iter().copied(),
                            |_, origin, quad, mode| {
                                slice[at] = emit(order, origin, quad, model(mode));
                                at += 1;
                                order += 1;
                                Ok(())
                            },
                        )?;
                    }
                    let Some((&record, rest)) = remaining[n..].split_first() else {
                        break;
                    };
                    order += extra.placement(&self.scene, record).unwrap().1.len();
                    remaining = rest;
                }
                debug_assert_eq!(at, slice.len());
            }
            Ok::<_, EntityMeshError>(())
        });
        for batch in batches {
            batch?;
        }
        if let Some(details) = &extra.details {
            let pages: Vec<_> = details.index.pages.iter().collect();
            let mut jobs = Vec::new();
            for chunk in pages.chunks(16) {
                let count = chunk.iter().map(|(_, (n, _))| n).sum::<usize>();
                let (slice, rest) = output.split_at_mut_checked(count).ok_or_else(wrong_size)?;
                output = rest;
                jobs.push((first, chunk, slice));
                first += count;
            }
            for result in workers.map(jobs, |_, (first, chunk, slice)| {
                let mut at = 0;
                details.replay_pages(
                    &self.scene,
                    &extra.resources.items,
                    extra.resources.text.as_ref(),
                    chunk.iter().copied(),
                    |origin, quad, mode| {
                        slice[at] = emit(first + at, origin, quad, model(mode));
                        at += 1;
                        Ok::<_, EntityMeshError>(())
                    },
                )?;
                debug_assert_eq!(at, slice.len());
                Ok::<_, EntityMeshError>(())
            }) {
                result?;
            }
        }
        if !output.is_empty() {
            return Err(wrong_size());
        }
        Ok(())
    }
}

impl Supplement {
    fn placement(&self, scene: &Scene, record: Record) -> Option<([f64; 3], &[EntityQuad])> {
        let Record::Entity(r, i) = record else {
            return None;
        };
        let item = scene.entity_instances.get(r)?.get(i)?;
        let template = self.templates.get(r, item.template() as usize)?;
        if item.scale().is_some() && item.scale() != template.scale {
            return None;
        }
        let origin = scene.regions[r].origin;
        let pos =
            std::array::from_fn(|a| template.offset[a] + (origin[a] as f64 + item.position[a]));
        Some((pos, &template.quads))
    }
}
