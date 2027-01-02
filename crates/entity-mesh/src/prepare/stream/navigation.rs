use super::*;

impl PreparedSceneStream<'_> {
    /// Page and placement of each translated model in submission order.
    pub fn display_instances(&self) -> impl Iterator<Item = ([i32; 3], [f64; 3], &[EntityQuad])> {
        self.supplement.iter().flat_map(move |extra| {
            extra
                .entities
                .pages
                .iter()
                .flat_map(move |(&page, (_, records))| {
                    records.iter().filter_map(move |&r| {
                        let (pos, quads) = extra.placement(&self.scene, r)?;
                        Some((page, pos, quads))
                    })
                })
        })
    }

    /// Build renderer-owned batches directly from the prepared geometry.
    /// Each worker starts at the original submission index of its pages.
    /// Supply one slot per unshared quad and one order per `display_instances`
    /// entry. Filling both together avoids replaying gaps to count their faces.
    pub fn map_uninstanced<T: Send>(
        &self,
        workers: &blockscope_parallel::Workers,
        output: &mut [T],
        orders: &mut [u32],
        emit: impl Fn(usize, [i32; 3], &EntityQuad, Option<blockscope_mesh::ModelBillboard>) -> T + Sync,
    ) -> Result<(), EntityMeshError> {
        self.map_uninstanced_oriented(workers, output, orders, |i, page, quad, model, _| {
            emit(i, page, quad, model)
        })
    }

    /// Like `map_uninstanced`, with the retained display angles for projection.
    pub fn map_uninstanced_oriented<T: Send>(
        &self,
        workers: &blockscope_parallel::Workers,
        mut output: &mut [T],
        mut orders: &mut [u32],
        emit: impl Fn(
            usize,
            [i32; 3],
            &EntityQuad,
            Option<blockscope_mesh::ModelBillboard>,
            Option<blockscope_mesh::DisplayOrientation>,
        ) -> T
        + Sync,
    ) -> Result<(), EntityMeshError> {
        let Some(extra) = &self.supplement else {
            return Ok(());
        };
        let inputs = extra.resources.inputs(Some(&self.snapshot), &extra.limits);
        let wrong_size = || EntityMeshError::limit("incorrect uninstanced quad buffer length");
        let mut first = 0;
        let mut entities = Vec::new();
        for (count, records) in extra.entities.pages.values() {
            let mut shared = 0;
            let mut placements = 0;
            for &record in records {
                if let Some((_, quads)) = extra.placement(&self.scene, record) {
                    shared += quads.len();
                    placements += 1;
                }
            }
            let (order_slice, rest) = orders
                .split_at_mut_checked(placements)
                .ok_or_else(wrong_size)?;
            orders = rest;
            let (slice, rest) = output
                .split_at_mut_checked(count - shared)
                .ok_or_else(wrong_size)?;
            output = rest;
            entities.push((first, records.as_slice(), slice, order_slice));
            first += count;
        }
        let batches = workers.map(entities.chunks_mut(16).collect(), |_, chunk| {
            for (first, records, slice, order_slice) in chunk {
                let mut slots = order_slice.iter_mut();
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
                            remaining[..n].iter().map(IndexedRecord::source),
                            |_, origin, quad, mode| {
                                slice[at] = emit(
                                    order,
                                    origin,
                                    quad,
                                    mode.model(origin, quad),
                                    mode.orientation(),
                                );
                                at += 1;
                                order += 1;
                                Ok(())
                            },
                        )?;
                    }
                    let Some((&record, rest)) = remaining[n..].split_first() else {
                        break;
                    };
                    *slots.next().unwrap() = order as u32;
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
                        slice[at] = emit(
                            first + at,
                            origin,
                            quad,
                            mode.model(origin, quad),
                            mode.orientation(),
                        );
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
        if !output.is_empty() || !orders.is_empty() {
            return Err(wrong_size());
        }
        Ok(())
    }
}

impl Supplement {
    fn placement(&self, scene: &Scene, record: IndexedRecord) -> Option<([f64; 3], &[EntityQuad])> {
        let Record::Entity(r, i) = record.source() else {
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
