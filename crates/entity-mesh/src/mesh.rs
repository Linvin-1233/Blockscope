use crate::diagnostics::EntityMeshDiagnostic;
use crate::error::EntityMeshError;
use crate::quad::EntityQuad;
use blockscope_material::TextureSet;
use blockscope_mesh::{
    BillboardMode, DisplayScale, Mesh, MeshLimits, MeshPage, ModelBillboard, Quad, RenderLayer,
    Vertex, encode_uv,
};
use blockscope_scene::Bounds;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityKindCounts {
    pub parts: u64,
    pub block: u64,
    pub item: u64,
    pub painting: u64,
    pub billboard: u64,
    pub display: u64,
    pub special: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityMeshStatistics {
    pub entities: u64,
    pub rendered: u64,
    pub block_entities: u64,
    pub rendered_block_entities: u64,
    pub unknown: u64,
    pub parts: u64,
    pub boxes: u64,
    pub quads: u64,
    pub vertices: u64,
    pub pages: u64,
    pub opaque_quads: u64,
    pub cutout_quads: u64,
    pub translucent_quads: u64,
    pub attachments: u64,
    pub special: u64,
    pub billboards: u64,
    pub missing_models: u64,
    pub missing_textures: u64,
    pub missing_special_handlers: u64,
    pub unsupported_displays: u64,
    pub malformed: u64,
    pub by_kind: EntityKindCounts,
}

impl EntityMeshStatistics {
    pub(crate) fn merge(&mut self, other: Self) {
        self.entities += other.entities;
        self.rendered += other.rendered;
        self.block_entities += other.block_entities;
        self.rendered_block_entities += other.rendered_block_entities;
        self.unknown += other.unknown;
        self.parts += other.parts;
        self.boxes += other.boxes;
        self.quads += other.quads;
        self.vertices += other.vertices;
        self.pages += other.pages;
        self.opaque_quads += other.opaque_quads;
        self.cutout_quads += other.cutout_quads;
        self.translucent_quads += other.translucent_quads;
        self.attachments += other.attachments;
        self.special += other.special;
        self.billboards += other.billboards;
        self.missing_models += other.missing_models;
        self.missing_textures += other.missing_textures;
        self.missing_special_handlers += other.missing_special_handlers;
        self.unsupported_displays += other.unsupported_displays;
        self.malformed += other.malformed;
        self.by_kind.parts += other.by_kind.parts;
        self.by_kind.block += other.by_kind.block;
        self.by_kind.item += other.by_kind.item;
        self.by_kind.painting += other.by_kind.painting;
        self.by_kind.billboard += other.by_kind.billboard;
        self.by_kind.display += other.by_kind.display;
        self.by_kind.special += other.by_kind.special;
    }

    pub(crate) fn add_quad(&mut self, layer: RenderLayer) {
        self.quads += 1;
        self.vertices += 4;
        match layer {
            RenderLayer::Opaque => self.opaque_quads += 1,
            RenderLayer::Cutout => self.cutout_quads += 1,
            RenderLayer::Translucent => self.translucent_quads += 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityMeshLimits {
    pub max_entities: usize,
    pub max_quads: usize,
    pub max_vertices: usize,
    pub max_pages: usize,
}

impl From<&MeshLimits> for EntityMeshLimits {
    fn from(limits: &MeshLimits) -> Self {
        EntityMeshLimits {
            max_entities: if limits.max_quads == usize::MAX {
                usize::MAX
            } else {
                EntityMeshLimits::default().max_entities
            },
            max_quads: limits.max_quads,
            max_vertices: limits.max_vertices,
            max_pages: limits.max_pages,
        }
    }
}

impl Default for EntityMeshLimits {
    fn default() -> Self {
        Self {
            max_entities: 1_000_000,
            max_quads: 5_000_000,
            max_vertices: 20_000_000,
            max_pages: 65_536,
        }
    }
}

#[derive(Debug, Clone)]
pub struct EntityMesh {
    pub pages: Vec<MeshPage>,
    pub textures: TextureSet,
    pub statistics: EntityMeshStatistics,
    pub bounds: Bounds,
    pub diagnostics: Vec<EntityMeshDiagnostic>,
}

impl EntityMesh {
    /// Append entity pages to a block mesh and update page/quad/vertex/layer
    /// statistics. Texture ids already reference `self.textures`.
    pub fn append_to(&mut self, mesh: &mut Mesh) {
        let mut opaque = 0u64;
        let mut cutout = 0u64;
        let mut translucent = 0u64;
        for page in &self.pages {
            for quad in &page.quads {
                match quad.layer {
                    RenderLayer::Opaque => opaque += 1,
                    RenderLayer::Cutout => cutout += 1,
                    RenderLayer::Translucent => translucent += 1,
                }
            }
        }
        mesh.pages.append(&mut self.pages);
        mesh.statistics.pages = mesh.pages.len() as u64;
        mesh.statistics.quads = mesh.statistics.quads.saturating_add(self.statistics.quads);
        mesh.statistics.vertices = mesh
            .statistics
            .vertices
            .saturating_add(self.statistics.vertices);
        mesh.statistics.opaque_quads = mesh.statistics.opaque_quads.saturating_add(opaque);
        mesh.statistics.cutout_quads = mesh.statistics.cutout_quads.saturating_add(cutout);
        mesh.statistics.translucent_quads = mesh
            .statistics
            .translucent_quads
            .saturating_add(translucent);
    }
}

impl EntityMeshLimits {
    pub(crate) fn check_quads(&self, quads: usize) -> Result<(), EntityMeshError> {
        if quads >= self.max_quads {
            return Err(EntityMeshError::limit(format!(
                "entity mesh exceeds {} quads",
                self.max_quads
            )));
        }
        if quads >= self.max_vertices / 4 {
            return Err(EntityMeshError::limit(format!(
                "entity mesh exceeds {} vertices",
                self.max_vertices
            )));
        }
        Ok(())
    }

    fn check_push<T>(
        &self,
        quads: usize,
        pages: &BTreeMap<[i32; 3], T>,
        origin: [i32; 3],
    ) -> Result<(), EntityMeshError> {
        self.check_quads(quads)?;
        if pages.len() >= self.max_pages && !pages.contains_key(&origin) {
            return Err(EntityMeshError::limit(format!(
                "entity mesh exceeds {} pages",
                self.max_pages
            )));
        }
        Ok(())
    }
}

/// One source reference per occupied origin, in original submission order.
pub(crate) struct PageIndex<R> {
    pub pages: BTreeMap<[i32; 3], (usize, Vec<R>)>,
    quads: usize,
}

impl<R> Default for PageIndex<R> {
    fn default() -> Self {
        Self {
            pages: BTreeMap::new(),
            quads: 0,
        }
    }
}

impl<R: PartialEq> PageIndex<R> {
    pub fn push(
        &mut self,
        limits: &EntityMeshLimits,
        origin: [i32; 3],
        record: R,
    ) -> Result<(), EntityMeshError> {
        self.push_many(limits, origin, record, 1)
    }
    pub(crate) fn push_many(
        &mut self,
        limits: &EntityMeshLimits,
        origin: [i32; 3],
        record: R,
        n: usize,
    ) -> Result<(), EntityMeshError> {
        // Only the first face can open a page. Later faces must fail on the
        // first exhausted quota, even if the run would exceed both.
        limits.check_push(self.quads, &self.pages, origin)?;
        let capacity = limits.max_quads.min(limits.max_vertices / 4);
        if n > capacity - self.quads {
            limits.check_quads(capacity)?;
        }
        let (count, records) = self.pages.entry(origin).or_default();
        *count += n;
        if records.last() != Some(&record) {
            records.push(record);
        }
        self.quads += n;
        Ok(())
    }
}

pub(crate) fn page_origin(world: [f64; 3]) -> Result<[i32; 3], EntityMeshError> {
    let mut origin = [0i32; 3];
    for (axis, value) in world.iter().enumerate() {
        let page = (value / 16.0).floor() * 16.0;
        if !page.is_finite() {
            return Err(EntityMeshError::coordinate(
                "entity geometry has a non-finite coordinate",
            ));
        }
        origin[axis] = i32::try_from(page as i64).map_err(|_| {
            EntityMeshError::coordinate(format!("entity page origin {page} does not fit in i32"))
        })?;
    }
    Ok(origin)
}

#[derive(Clone, Copy)]
pub(crate) enum FaceMode {
    Fixed,
    Display(DisplayScale),
    Model(ModelBillboard),
    DisplayBillboard {
        pivot: [f64; 3],
        orientation: blockscope_mesh::DisplayOrientation,
        scale: DisplayScale,
    },
}

impl FaceMode {
    pub(crate) fn transformed(self, transform: crate::Transform) -> Self {
        match self {
            Self::DisplayBillboard {
                pivot,
                mut orientation,
                scale,
            } => {
                // Containers apply a uniform scale and pitch, then translation.
                let [_, y, z] = transform.apply_vector([0., 1., 0.]);
                orientation.parent_pitch += z.atan2(y).to_degrees() as f32;
                Self::DisplayBillboard {
                    pivot: transform.apply_point(pivot),
                    orientation,
                    scale,
                }
            }
            other => other,
        }
    }

    pub(crate) fn orientation(self) -> Option<blockscope_mesh::DisplayOrientation> {
        match self {
            Self::DisplayBillboard { orientation, .. } => Some(orientation),
            _ => None,
        }
    }

    pub(crate) fn model(self, page: [i32; 3], quad: &EntityQuad) -> Option<ModelBillboard> {
        match self {
            Self::Model(model) => Some(model),
            Self::DisplayBillboard {
                pivot, orientation, ..
            } => {
                // Keep the placed quad for exports. Camera-facing geometry
                // needs the parent's scale, but its pitch comes after facing.
                let inverse = (orientation.parent_pitch != 0.)
                    .then(|| crate::Transform::rotation_x(-f64::from(orientation.parent_pitch)));
                let local =
                    |v: [f64; 3]| inverse.map_or(v, |t| t.apply_vector(v)).map(|x| x as f32);
                Some(ModelBillboard {
                    pivot: std::array::from_fn(|a| (pivot[a] - f64::from(page[a])) as f32),
                    offsets: quad
                        .positions
                        .map(|p| local(std::array::from_fn(|a| p[a] - pivot[a]))),
                    normal: local(quad.normal),
                })
            }
            Self::Fixed | Self::Display(_) => None,
        }
    }
}

/// Accumulates quads by page origin.
pub struct PageBuilder {
    limits: EntityMeshLimits,
    pages: BTreeMap<[i32; 3], PageBuffer>,
    quads: usize,
}

struct PageBuffer {
    quads: Vec<Quad>,
    float_positions: Vec<[[f32; 3]; 4]>,
    float_normals: Vec<[f32; 3]>,
}

impl PageBuilder {
    pub fn new(limits: EntityMeshLimits) -> Self {
        Self {
            limits,
            pages: BTreeMap::new(),
            quads: 0,
        }
    }

    pub fn page_origin(&self, world: [f64; 3]) -> Result<[i32; 3], EntityMeshError> {
        page_origin(world)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push(
        &mut self,
        origin: [i32; 3],
        positions: [[f64; 3]; 4],
        normal: [f64; 3],
        uv: [[f32; 2]; 4],
        texture: u16,
        color: [u8; 4],
        layer: RenderLayer,
        shade: bool,
        billboard: BillboardMode,
    ) -> Result<(), EntityMeshError> {
        self.push_entity(
            origin,
            &EntityQuad {
                positions,
                normal,
                uv,
                texture,
                color,
                layer,
                shade,
                billboard,
            },
        )
    }

    pub fn push_entity(
        &mut self,
        origin: [i32; 3],
        quad: &EntityQuad,
    ) -> Result<(), EntityMeshError> {
        self.push_face(origin, quad, FaceMode::Fixed)
    }

    pub(crate) fn push_face(
        &mut self,
        origin: [i32; 3],
        quad: &EntityQuad,
        mode: FaceMode,
    ) -> Result<(), EntityMeshError> {
        self.limits.check_push(self.quads, &self.pages, origin)?;

        let page = self.pages.entry(origin).or_insert_with(|| PageBuffer {
            quads: Vec::new(),
            float_positions: Vec::new(),
            float_normals: Vec::new(),
        });
        let vertices = std::array::from_fn(|index| Vertex {
            position: std::array::from_fn(|a| {
                (quad.positions[index][a] - f64::from(origin[a])) as f32
            }),
            uv: encode_uv(quad.uv[index]),
        });
        let normal = quad.normal.map(|v| v as f32);
        let mut packed = if let Some(model) = mode.model(origin, quad) {
            Quad::new_model_billboard(
                vertices,
                normal,
                quad.color,
                [3; 4],
                quad.texture,
                quad.layer,
                quad.shade,
                model,
                &mut page.float_positions,
                &mut page.float_normals,
            )
        } else {
            Quad::new(
                vertices,
                normal,
                quad.color,
                [3; 4],
                quad.texture,
                quad.layer,
                quad.shade,
                &mut page.float_positions,
                &mut page.float_normals,
            )
        };
        if let Some(orientation) = mode.orientation() {
            packed = packed.with_display_orientation(orientation, &mut page.float_normals);
        }
        if quad.billboard != BillboardMode::None {
            packed = packed.with_billboard(quad.billboard);
        }
        if let FaceMode::Display(scale) | FaceMode::DisplayBillboard { scale, .. } = mode
            && scale != DisplayScale::None
        {
            packed = packed.with_display_scale(scale);
        }
        page.quads.push(packed);
        self.quads += 1;
        Ok(())
    }

    pub(crate) fn quad_count(&self) -> usize {
        self.quads
    }

    pub fn finish(mut self) -> Vec<MeshPage> {
        let pages = std::mem::take(&mut self.pages);
        pages
            .into_iter()
            .map(|(origin, page)| MeshPage {
                origin,
                quads: page.quads,
                float_positions: page.float_positions,
                float_normals: page.float_normals,
                // Entity geometry is never block-instanced; it stays on the
                // fallback arena path.
                instances: Vec::new(),
            })
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }
}
