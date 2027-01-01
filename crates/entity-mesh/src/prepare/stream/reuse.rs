use super::*;
use blockscope_mesh::DisplayScale;
use blockscope_mesh::occupancy::Occupancy;
use std::collections::HashMap;

#[derive(Clone)]
pub(super) enum Source<'a> {
    Borrowed(&'a Scene),
    Shared(Arc<Scene>),
}

impl Deref for Source<'_> {
    type Target = Scene;
    fn deref(&self) -> &Scene {
        match self {
            Self::Borrowed(s) => s,
            Self::Shared(s) => s,
        }
    }
}

#[derive(Default)]
pub(super) struct Tables {
    occupancy: Vec<Occupancy>,
    ids: HashMap<BlockStateKey, usize>,
    blocks: Vec<(usize, usize, ResolvedBlock)>,
    pub templates: Vec<(usize, u32)>,
    pub slots: Vec<Vec<Option<std::num::NonZeroU32>>>,
}

impl PreparedSceneStream<'static> {
    /// Prepare a retained stream without borrowing another cache entry.
    pub fn shared(
        scene: Arc<Scene>,
        materials: Option<&MaterialSet>,
        limits: &MeshLimits,
        options: ScenePreparationOptions,
    ) -> Result<Self, ScenePreparationError> {
        let mut stream = prepare(Source::Shared(scene), materials, limits, options, |_| {})?;
        stream.prepare_views();
        Ok(stream)
    }
}

impl PreparedSceneStream<'_> {
    /// Retain only camera-independent references. Screen bins, face filters,
    /// coverage, counters and budgets belong to the individual view.
    pub fn prepare_views(&mut self) {
        if self.reuse.is_some() || self.pull_limits().is_none() {
            return;
        }
        let mut tables = Tables::default();
        for (r, region) in self.scene.regions.iter().enumerate() {
            for (slot, state) in region.used_palette() {
                if !tables.ids.contains_key(state) {
                    tables.ids.insert(state.clone(), tables.blocks.len());
                    tables.blocks.push((r, slot, self.snapshot.resolve(state)));
                }
            }
        }
        if let Some(extra) = &self.supplement {
            for (r, items) in self.scene.entity_instances.iter().enumerate() {
                let mut slots = Vec::new();
                if items.len() > self.scene.regions[r].entities.len() {
                    for id in 0..self.scene.regions[r].entities.len() {
                        let slot = extra.shared_faces(r, id as u32).and_then(|_| {
                            tables.templates.push((r, id as u32));
                            std::num::NonZeroU32::new(tables.templates.len() as u32)
                        });
                        slots.push(slot);
                    }
                }
                tables.slots.push(slots);
            }
        }
        let threads = if cfg!(target_arch = "wasm32") {
            1
        } else {
            blockscope_scene::worker_count(self.options.threads, usize::MAX)
        };
        tables.occupancy = Occupancy::build(
            &self.scene,
            &blockscope_parallel::Workers::new(threads),
            |state| {
                // Include backfaces: another view may expose them.
                tables.blocks[tables.ids[state]]
                    .2
                    .model
                    .quads
                    .iter()
                    .any(|q| {
                        q.vertices
                            .iter()
                            .flatten()
                            .any(|&v| (f64::from(v / 16.) - 0.5).abs() > 0.50001)
                    })
            },
        );
        self.reuse = Some(tables);
    }

    pub fn occupancy(&self) -> Option<&[Occupancy]> {
        self.reuse.as_ref().map(|t| t.occupancy.as_slice())
    }

    pub fn model_ids(&self) -> Option<&HashMap<BlockStateKey, usize>> {
        self.reuse.as_ref().map(|t| &t.ids)
    }

    pub fn view_models(&self) -> Option<&[(usize, usize, ResolvedBlock)]> {
        self.reuse.as_ref().map(|t| t.blocks.as_slice())
    }

    pub fn threads(&self) -> u32 {
        self.options.threads
    }

    /// Scene, report and mutable texture allocations are charged separately.
    pub fn index_bytes(&self) -> u64 {
        let mut bytes = size_of_val(self) + self.suppressed.len() * size_of::<[i64; 3]>();
        if let Some(t) = &self.reuse {
            bytes += t.occupancy.capacity() * size_of::<Occupancy>()
                + t.occupancy
                    .iter()
                    .map(|o| (o.occupied.capacity() + o.protruding.capacity()) * size_of::<u64>())
                    .sum::<usize>();
            bytes += t.ids.capacity() * size_of::<(BlockStateKey, usize)>()
                + t.blocks.capacity() * size_of::<(usize, usize, ResolvedBlock)>()
                + t.templates.capacity() * size_of::<(usize, u32)>()
                + t.slots
                    .iter()
                    .map(|v| v.capacity() * size_of::<u32>())
                    .sum::<usize>();
            for (r, id, block) in &t.blocks {
                let key = &self.scene.regions[*r].palette[*id];
                bytes += key.name.capacity()
                    + key
                        .properties
                        .iter()
                        .map(|(k, v)| size_of::<(String, String)>() + k.capacity() + v.capacity())
                        .sum::<usize>();
                bytes += block.model.quads.capacity() * size_of::<ModelQuad>();
            }
        }
        if let Some(extra) = &self.supplement {
            for (_, records) in extra.entities.pages.values() {
                bytes += size_of::<([i32; 3], usize, Vec<IndexedRecord>)>()
                    + records.capacity() * size_of::<IndexedRecord>();
            }
            for (r, region) in self.scene.regions.iter().enumerate() {
                for id in 0..region.entities.len() {
                    if let Some((faces, _)) = extra.shared_faces(r, id as u32) {
                        bytes += size_of_val(faces);
                    }
                }
            }
        }
        bytes as u64
    }
}

impl Supplement {
    pub(super) fn shared_faces(&self, r: usize, id: u32) -> Option<(&[EntityQuad], DisplayScale)> {
        if let Some(template) = self.templates.get(r, id as usize) {
            let FaceMode::Display(mode) = template.mode else {
                return None;
            };
            Some((&template.quads, mode))
        } else {
            let model = self.fixed.get(r, id).filter(|m| m.valid())?;
            Some((&model.quads, DisplayScale::None))
        }
    }
}
