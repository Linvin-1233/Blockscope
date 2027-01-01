use super::*;
use crate::EntityMeshInputs;
use blockscope_mesh::BillboardMode;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

// Poses can depend on world position and matrix composition can round
// differently after translation. Share a fixed model only when preparation
// verifies every page-local vertex, material and normal at every placement.
pub(super) struct Model {
    pub quads: Vec<EntityQuad>,
    valid: AtomicBool,
}

impl Model {
    pub fn valid(&self) -> bool {
        self.valid.load(Relaxed)
    }

    pub fn check(
        &self,
        world: [f64; 3],
        origin: [i32; 3],
        face: usize,
        q: &EntityQuad,
        mode: FaceMode,
    ) {
        if !self.valid() {
            return;
        }
        let matches = self.quads.get(face).is_some_and(|template| {
            matches!(mode, FaceMode::Fixed)
                && template.normal == q.normal
                && template.color == q.color
                && template.texture == q.texture
                && template.uv == q.uv
                && template.layer == q.layer
                && template.shade == q.shade
                && template.billboard == q.billboard
                && template.positions.iter().zip(q.positions).all(|(v, w)| {
                    (0..3).all(|a| {
                        let local = |x: f64| ((x - f64::from(origin[a])) as f32).to_bits();
                        local(v[a] + world[a]) == local(w[a])
                    })
                })
        });
        if !matches {
            self.valid.store(false, Relaxed);
        }
    }

    pub fn finish(&self, count: usize) {
        if count != self.quads.len() {
            self.valid.store(false, Relaxed);
        }
    }
}

#[derive(Default)]
pub(super) struct Models(std::collections::HashMap<(usize, u32), Model>);
impl Models {
    pub fn get(&self, r: usize, id: u32) -> Option<&Model> {
        self.0.get(&(r, id))
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn build(
        scene: &Scene,
        inputs: &EntityMeshInputs,
        textures: &TextureSet,
        offsets: TextureOffsets,
        templates: &Templates,
    ) -> Self {
        let mut models = Self::default();
        let mut budget = (8 << 20) / size_of::<EntityQuad>();
        for (r, items) in scene.entity_instances.iter().enumerate() {
            let region = &scene.regions[r];
            if items.len() <= region.entities.len()
                || (0..region.entities.len()).all(|i| templates.get(r, i).is_some())
            {
                continue;
            }
            let mut first = std::collections::HashMap::new();
            for (i, item) in items.iter().enumerate() {
                let id = item.template();
                if item.scale().is_some() || templates.get(r, id as usize).is_some() {
                    continue;
                }
                let prior = first.entry(id).or_insert(i);
                if *prior == i || *prior == usize::MAX {
                    continue;
                }
                *prior = usize::MAX;
                let world: [f64; 3] =
                    std::array::from_fn(|a| region.origin[a] as f64 + item.position[a]);
                let mut quads = Vec::new();
                let result = visit_records::<false, EntityMeshError>(
                    scene,
                    inputs,
                    textures,
                    offsets,
                    &SignAudit::default(),
                    templates,
                    [Record::Entity(r, i)],
                    |_, _, q, mode| {
                        if !matches!(mode, FaceMode::Fixed)
                            || q.billboard != BillboardMode::None
                            || quads.len() >= budget
                        {
                            return Err(EntityMeshError::limit("not a shared fixed model"));
                        }
                        let mut q = q.clone();
                        q.positions = q
                            .positions
                            .map(|p| std::array::from_fn(|a| p[a] - world[a]));
                        quads.push(q);
                        Ok(())
                    },
                );
                if result.is_ok() && !quads.is_empty() {
                    budget -= quads.len();
                    models.0.insert(
                        (r, id),
                        Model {
                            quads,
                            valid: AtomicBool::new(true),
                        },
                    );
                    if budget == 0 {
                        return models;
                    }
                }
            }
        }
        models
    }
}
