use super::*;
use crate::EntityQuad;
use blockscope_scene::Entity;

#[derive(Default)]
pub(crate) struct Templates {
    displays: Vec<Vec<Option<Template>>>,
    pub(crate) resolutions: crate::prepare::entities::Resolutions,
}

pub(crate) struct Template {
    pub(crate) mode: FaceMode,
    pub(crate) scale: Option<[f32; 3]>,
    pub(crate) offset: [f64; 3],
    pub(crate) quads: Vec<EntityQuad>,
    extrema: [[f64; 3]; 2],
    special: bool,
}

impl Templates {
    pub(crate) fn build(
        scene: &Scene,
        inputs: &EntityMeshInputs<'_>,
        offsets: TextureOffsets,
    ) -> Self {
        let mut regions = Vec::new();
        let mut remaining = (64 << 20) / size_of::<EntityQuad>();
        for (r, instances) in scene.entity_instances.iter().enumerate() {
            let region = &scene.regions[r];
            let version = crate::block_entity::version(scene, region);
            let mut templates = Vec::new();
            if instances.len() > region.entities.len() {
                for entity in &region.entities {
                    if remaining == 0 {
                        break;
                    }
                    let template =
                        Template::build(entity, version, inputs, offsets, remaining, None);
                    if let Some(t) = &template {
                        remaining -= t.quads.len();
                    }
                    templates.push(template);
                }
            }
            regions.push(templates);
        }
        Self {
            displays: regions,
            resolutions: Default::default(),
        }
    }

    pub(crate) fn get(&self, region: usize, id: usize) -> Option<&Template> {
        self.displays.get(region)?.get(id)?.as_ref()
    }
}

impl Template {
    pub(crate) fn build(
        entity: &Entity,
        version: i32,
        inputs: &EntityMeshInputs<'_>,
        offsets: TextureOffsets,
        remaining: usize,
        scale_override: Option<[f32; 3]>,
    ) -> Option<Self> {
        let resolved = inputs.entities.resolved(entity, version);
        let VariantModel::Display(display) = &resolved.variant.model else {
            return None;
        };
        if !resolved.known
            || resolved.profile_fallback.is_some()
            || entity.data.get("Glowing").is_some()
        {
            return None;
        }
        inputs.entities.resolve(entity, version)?;
        // Preserve the original evaluation order: linear vertex + (translation + world).
        let offset = crate::display::display_offset(display, entity);
        let mut quads = Vec::new();
        let mut extrema = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
        let mut mode = FaceMode::Fixed;
        let result = crate::display::try_display_quads(
            entity,
            display,
            inputs.materials,
            inputs.items,
            inputs.text,
            offsets.item,
            offsets.text,
            version,
            offset.map(|v| -v),
            scale_override,
            |quad, face| {
                mode = face;
                if quads.len() >= remaining || quad.billboard != BillboardMode::None {
                    return Err(());
                }
                for point in quad.positions {
                    for (a, v) in point.into_iter().enumerate() {
                        if !v.is_finite() {
                            return Err(());
                        }
                        extrema[0][a] = extrema[0][a].min(v);
                        extrema[1][a] = extrema[1][a].max(v);
                    }
                }
                quads.push(quad);
                Ok(())
            },
        )
        .ok()?;
        if quads.is_empty()
            || result.invalid_transform
            || result.invalid_billboard
            || result.missing_block
            || result.missing_item
            || result.missing_text
            || result.missing_special_handler
        {
            return None;
        }
        Some(Self {
            mode,
            scale: crate::display::display_scale(entity),
            offset,
            quads,
            extrema,
            special: result.special,
        })
    }

    pub(super) fn place<const REPORT: bool, E>(
        &self,
        world: [f64; 3],
        bounds: &mut Bounds,
        stats: &mut EntityMeshStatistics,
        mut emit: impl FnMut(&EntityQuad) -> Result<(), E>,
    ) -> Result<(), E> {
        let translate = |p: [f64; 3]| std::array::from_fn(|a| p[a] + (self.offset[a] + world[a]));
        if REPORT {
            stats.rendered += 1;
            stats.by_kind.display += 1;
            stats.special += u64::from(self.special);
            grow_bounds(bounds, &self.extrema.map(translate));
        }
        for quad in &self.quads {
            let mut placed = quad.clone();
            placed.positions = placed.positions.map(translate);
            emit(&placed)?;
            if REPORT {
                stats.add_quad(quad.layer);
            }
        }
        Ok(())
    }
}
