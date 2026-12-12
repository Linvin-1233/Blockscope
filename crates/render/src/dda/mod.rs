//! Experimental CPU ray traversal for blocks with optional supplemental geometry.
mod budget;
mod hit;
mod index;
mod render;
mod supplement;
#[cfg(test)]
mod tests;
mod walk;
use crate::{Camera, RenderBackend, RenderError, RenderOptions, RenderPrecision};
use blockscope_material::TextureSet;
use blockscope_mesh::{BlockCatalog, MeshError, MeshLimits, SurfaceCatalog};
use blockscope_scene::Scene;
use budget::{Budget, limit};
use index::Grid;
use std::fmt;

#[derive(Debug)]
pub enum DdaError {
    Mesh(MeshError),
    Render(RenderError),
    Unsupported(String),
}
impl From<MeshError> for DdaError {
    fn from(e: MeshError) -> Self {
        Self::Mesh(e)
    }
}
impl From<RenderError> for DdaError {
    fn from(e: RenderError) -> Self {
        Self::Render(e)
    }
}
impl fmt::Display for DdaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mesh(e) => e.fmt(f),
            Self::Render(e) => e.fmt(f),
            Self::Unsupported(e) => f.write_str(e),
        }
    }
}
impl std::error::Error for DdaError {}

#[derive(Debug, Clone, Copy)]
pub struct DdaLimits {
    pub max_pages: usize,
    pub max_bytes: Option<usize>,
}
impl Default for DdaLimits {
    fn default() -> Self {
        Self::from_mesh(&MeshLimits::default(), false).expect("default DDA limit fits")
    }
}
impl DdaLimits {
    pub fn from_mesh(limits: &MeshLimits, force: bool) -> Result<Self, MeshError> {
        Ok(Self {
            max_pages: limits.max_pages,
            max_bytes: if force {
                None
            } else {
                Some(limits.max_quads.checked_mul(400).ok_or_else(limit)?)
            },
        })
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DdaStats {
    pub rays: u64,
    pub sections_skipped: u64,
    pub subcells_skipped: u64,
    pub cells_visited: u64,
    pub index_bytes: usize,
    pub peak_bytes: usize,
    pub peak_pixel_bytes: usize,
    pub encode_time: std::time::Duration,
}

pub struct DdaRenderer<'a> {
    grid: Grid,
    models: SurfaceCatalog,
    camera: Camera,
    options: RenderOptions,
    textures: Option<&'a TextureSet>,
    budget: Budget,
    skip: bool,
    supplement: supplement::Supplement,
}

fn unsupported(kind: &str, region: &str, item: impl std::fmt::Display) -> DdaError {
    DdaError::Unsupported(format!(
        "DDA_UNSUPPORTED_CONTENT: {kind} in region {region:?} at {item}; use --backend cpu --stream-mesh off with block-entity NBT and required assets"
    ))
}
pub fn check_scene(s: &Scene) -> Result<(), DdaError> {
    let mut first = None;
    let mut sign = None;
    for r in &s.regions {
        if let Some(e) = r.entities.first() {
            return Err(unsupported(
                "entity",
                &r.name,
                format_args!("{:?} ({})", e.local_pos, e.id),
            ));
        }
        for b in &r.block_entities {
            first.get_or_insert((&r.name, b.local_pos));
            if [
                "front_text",
                "back_text",
                "Text1",
                "Text2",
                "Text3",
                "Text4",
            ]
            .iter()
            .any(|k| b.data.get(k).is_some())
            {
                sign.get_or_insert((&r.name, b.local_pos));
            }
        }
    }
    if let Some((name, pos)) = sign.or(first) {
        return Err(unsupported(
            if sign.is_some() {
                "sign_text"
            } else {
                "block_entity"
            },
            name,
            format_args!("{pos:?}"),
        ));
    }
    Ok(())
}

impl<'a> DdaRenderer<'a> {
    pub fn new(
        scene: &Scene,
        catalog: &dyn BlockCatalog,
        textures: Option<&'a TextureSet>,
        options: &RenderOptions,
        limits: DdaLimits,
    ) -> Result<Self, DdaError> {
        check_scene(scene)?;
        Self::new_with_supplement(scene, catalog, textures, options, limits, &[])
    }

    /// Complete block DDA with entity/text pages sharing every sample resolve.
    pub fn new_with_supplement(
        scene: &Scene,
        catalog: &dyn BlockCatalog,
        textures: Option<&'a TextureSet>,
        options: &RenderOptions,
        limits: DdaLimits,
        pages: &[blockscope_mesh::MeshPage],
    ) -> Result<Self, DdaError> {
        options.validate()?;
        if options.precision != RenderPrecision::Exact || options.backend != RenderBackend::Cpu {
            return Err(RenderError::invalid("DDA requires CPU exact settings").into());
        }
        let options = options.clone();
        let camera = Camera::new(&scene.bounds, &options)?;
        let mut budget = Budget::new(limits.max_bytes);
        for r in &scene.regions {
            for state in &r.palette {
                let block = catalog.resolve(state);
                for q in &block.model.quads {
                    if q.normal
                        .iter()
                        .chain(q.vertices.iter().flatten())
                        .chain(q.uv.iter().flatten())
                        .any(|v| !v.is_finite())
                        || (q.texture != blockscope_mesh::NO_TEXTURE
                            && textures.and_then(|t| t.get(q.texture)).is_none())
                    {
                        return Err(unsupported("model", &r.name, state.canonical()));
                    }
                }
            }
        }
        let (models, temporary) =
            SurfaceCatalog::try_new(scene, catalog, |bytes| budget.charge(bytes))?;
        budget.release(temporary);
        debug_assert_eq!(budget.live(), models.bytes());
        let mut grid = Grid::new(scene, limits.max_pages, &mut budget)?;
        grid.add_overhangs(limits.max_pages, &mut budget, |[r, s]| {
            let model = catalog
                .resolve(&scene.regions[r as usize].palette[s as usize])
                .model;
            let mut lo = [0; 3];
            let mut hi = [0; 3];
            for p in model.quads.iter().flat_map(|q| q.vertices) {
                for i in 0..3 {
                    let v = p[i] as f64 / 16.;
                    if v.abs() >= i32::MAX as f64 {
                        return Err(MeshError::coordinate("DDA model footprint overflow"));
                    }
                    lo[i] = lo[i].min(v.floor() as i32);
                    hi[i] = hi[i].max(v.ceil() as i32 - 1);
                }
            }
            Ok((lo, hi))
        })?;
        let supplement = supplement::Supplement::new(pages, &camera, &options, &mut budget)?;
        Ok(Self {
            grid,
            models,
            camera,
            options,
            textures,
            budget,
            skip: true,
            supplement,
        })
    }
}
