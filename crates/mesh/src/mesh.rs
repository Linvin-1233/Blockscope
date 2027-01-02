use crate::color::RenderLayer;
use serde::{Deserialize, Serialize};

/// Fixed-point scale for texture coordinates. Q12 covers [-8, 8), which is
/// well beyond the [-1, 2] range used by vanilla models.
pub const UV_SCALE: f32 = 4096.0;

/// The four ambient-occlusion levels produced by the mesh builder. Keeping the
/// exact expressions (rather than decimal literals) makes the decoded values
/// bit-identical to the previous floating-point path.
pub const AO_LEVELS: [f32; 4] = [
    0.55,
    0.55 + 0.45 * (1.0 - 2.0 / 3.0),
    0.55 + 0.45 * (1.0 - 1.0 / 3.0),
    0.55 + 0.45,
];

/// Decode a Q12 texture coordinate back to its float form.
#[inline]
pub fn decode_uv(uv: [i16; 2]) -> [f32; 2] {
    [f32::from(uv[0]) / UV_SCALE, f32::from(uv[1]) / UV_SCALE]
}

/// Encode texture coordinates as Q12 fixed point.
pub fn encode_uv(uv: [f32; 2]) -> [i16; 2] {
    [encode_uv_component(uv[0]), encode_uv_component(uv[1])]
}

fn encode_uv_component(value: f32) -> i16 {
    let scaled = (value * UV_SCALE).round();
    scaled.clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

/// Decode an ambient-occlusion level. Values outside 0..=3 are treated as the
/// fully lit level.
#[inline]
pub fn ambient_occlusion_level(level: u8) -> f32 {
    AO_LEVELS[usize::from(level).min(AO_LEVELS.len() - 1)]
}

/// A mesh vertex in page-local coordinates.
///
/// Texture coordinates use Q12 fixed point. Quad-uniform attributes (normal,
/// color, texture, layer, shade, and ambient-occlusion levels) are stored once
/// on [`Quad`], keeping vertex storage tight at 16 bytes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [i16; 2],
}

impl Vertex {
    /// Texture coordinates in the float domain.
    pub fn texture_coords(&self) -> [f32; 2] {
        decode_uv(self.uv)
    }
}

/// How non-grid vertex positions are handled during mesh packing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PositionPacking {
    /// Keep fractional positions in the page float table.
    #[default]
    Exact,
    /// Round positions to a 1/1440 block grid, which covers common model
    /// denominators such as 1/9, 1/5, and 1/16.
    Quantize,
}

/// Position storage for a mesh quad.
///
/// Model and cube geometry is always a multiple of 1/16 block, so it fits the
/// grid form exactly. Fluid surfaces and rotated model elements keep f32
/// positions in `MeshPage::float_positions` unless quantization is enabled.
#[derive(Debug, Clone, PartialEq)]
pub enum QuadPositions {
    /// Four page-local positions in `1 / scale` block units.
    Grid {
        scale: u16,
        positions: [[i16; 3]; 4],
    },
    /// Index into `MeshPage::float_positions`.
    Float(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum QuadNormal {
    /// One of the six axis directions, stored as signed unit components.
    Axis([i8; 3]),
    /// Index into `MeshPage::float_normals`.
    Float(u32),
    /// First of three vectors: fixed normal, page-local pivot and model normal.
    /// The corresponding float position pair holds fixed vertices and offsets.
    ModelBillboard(u32),
    /// As ModelBillboard, followed by the display and parent angles.
    DisplayBillboard(u32, DisplayScale),
    DisplayAxis([i8; 3], DisplayScale),
    DisplayFloat(u32, DisplayScale),
}

/// One face of a rigid camera-facing model. Every face uses the same page-local
/// pivot. Offsets and the normal are in camera coordinates (+Z toward the eye).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelBillboard {
    pub pivot: [f32; 3],
    pub offsets: [[f32; 3]; 4],
    pub normal: [f32; 3],
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DisplayOrientation {
    /// Saved pitch (vertical) or yaw (horizontal) in degrees; unused for center.
    pub angle: f32,
    /// Rotation about X applied outside the camera-facing transform, in degrees.
    pub parent_pitch: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BillboardMode {
    #[default]
    None,
    Vertical,
    Horizontal,
    Center,
}

/// Whole-display scale survives splitting the model into separate faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisplayScale {
    #[default]
    None,
    Enlarged,
    /// Upper bound on the shortest block axis, in powers of one half.
    Reduced {
        shift: u8,
        thin_axis: u8,
    },
}

/// A renderable quad with its vertices and uniform material and lighting attributes.
#[derive(Debug, Clone, PartialEq)]
pub struct Quad {
    pub positions: QuadPositions,
    pub normal: QuadNormal,
    pub uvs: [[i16; 2]; 4],
    pub color: [u8; 4],
    pub ao: [u8; 4],
    pub texture: u16,
    pub layer: RenderLayer,
    pub shade: bool,
    pub billboard: BillboardMode,
}

impl Quad {
    /// Pack one quad, appending float positions or normals when the vertices
    /// are not on the 1/16 grid or the normal is not axis-aligned.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        vertices: [Vertex; 4],
        normal: [f32; 3],
        color: [u8; 4],
        ao: [u8; 4],
        texture: u16,
        layer: RenderLayer,
        shade: bool,
        float_positions: &mut Vec<[[f32; 3]; 4]>,
        float_normals: &mut Vec<[f32; 3]>,
    ) -> Self {
        Self::new_with_packing(
            vertices,
            normal,
            color,
            ao,
            texture,
            layer,
            shade,
            float_positions,
            float_normals,
            PositionPacking::Exact,
        )
    }

    /// Pack one quad using the requested position precision.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_packing(
        vertices: [Vertex; 4],
        normal: [f32; 3],
        color: [u8; 4],
        ao: [u8; 4],
        texture: u16,
        layer: RenderLayer,
        shade: bool,
        float_positions: &mut Vec<[[f32; 3]; 4]>,
        float_normals: &mut Vec<[f32; 3]>,
        packing: PositionPacking,
    ) -> Self {
        let positions = match grid_positions(&vertices, packing) {
            Some((scale, positions)) => QuadPositions::Grid { scale, positions },
            None => {
                let index =
                    u32::try_from(float_positions.len()).expect("float position index fits u32");
                float_positions.push(vertices.map(|vertex| vertex.position));
                QuadPositions::Float(index)
            }
        };
        let normal = match axis_normal(normal) {
            Some(axis) => QuadNormal::Axis(axis),
            None => {
                let index =
                    u32::try_from(float_normals.len()).expect("float normal index fits u32");
                float_normals.push(normal);
                QuadNormal::Float(index)
            }
        };
        Self {
            positions,
            normal,
            uvs: vertices.map(|vertex| vertex.uv),
            color,
            ao,
            texture,
            layer,
            shade,
            billboard: BillboardMode::None,
        }
    }

    /// Keep the ordinary fixed pose available to camera-free consumers such as
    /// OBJ and PLY. Only these faces pay for a second set of positions.
    #[allow(clippy::too_many_arguments)]
    pub fn new_model_billboard(
        vertices: [Vertex; 4],
        normal: [f32; 3],
        color: [u8; 4],
        ao: [u8; 4],
        texture: u16,
        layer: RenderLayer,
        shade: bool,
        model: ModelBillboard,
        float_positions: &mut Vec<[[f32; 3]; 4]>,
        float_normals: &mut Vec<[f32; 3]>,
    ) -> Self {
        let p = u32::try_from(float_positions.len()).expect("float position index fits u32");
        let n = u32::try_from(float_normals.len()).expect("float normal index fits u32");
        float_positions.extend([vertices.map(|v| v.position), model.offsets]);
        float_normals.extend([normal, model.pivot, model.normal]);
        Self {
            positions: QuadPositions::Float(p),
            normal: QuadNormal::ModelBillboard(n),
            uvs: vertices.map(|v| v.uv),
            color,
            ao,
            texture,
            layer,
            shade,
            billboard: BillboardMode::Center,
        }
    }

    /// Attach display angles when packing a model billboard into its page.
    pub fn with_display_orientation(
        mut self,
        orientation: DisplayOrientation,
        normals: &mut Vec<[f32; 3]>,
    ) -> Self {
        let QuadNormal::ModelBillboard(n) = self.normal else {
            panic!("display orientation requires a model billboard");
        };
        assert_eq!(normals.len(), n as usize + 3);
        // Match ordinary display packing, including signed zero in OBJ normals.
        let normal = &mut normals[n as usize];
        if let Some(axis) = axis_normal(*normal) {
            *normal = axis.map(f32::from);
        }
        normals.push([orientation.angle, orientation.parent_pitch, 0.]);
        self.normal = QuadNormal::DisplayBillboard(n, DisplayScale::None);
        self
    }

    pub fn display_orientation(&self, page: &MeshPage) -> Option<DisplayOrientation> {
        let QuadNormal::DisplayBillboard(n, _) = self.normal else {
            return None;
        };
        let [angle, parent_pitch, _] = page.float_normals[n as usize + 3];
        Some(DisplayOrientation {
            angle,
            parent_pitch,
        })
    }

    /// Keep display sampling with the packed orientation, leaving ordinary
    /// block faces and the public quad fields unchanged.
    pub fn with_display_scale(mut self, scale: DisplayScale) -> Self {
        self.normal = match self.normal {
            QuadNormal::Axis(n) | QuadNormal::DisplayAxis(n, _) => {
                QuadNormal::DisplayAxis(n, scale)
            }
            QuadNormal::Float(n) | QuadNormal::DisplayFloat(n, _) => {
                QuadNormal::DisplayFloat(n, scale)
            }
            QuadNormal::DisplayBillboard(n, _) => QuadNormal::DisplayBillboard(n, scale),
            model => model,
        };
        self
    }

    pub fn display_scale(&self) -> DisplayScale {
        match self.normal {
            QuadNormal::DisplayAxis(_, scale)
            | QuadNormal::DisplayFloat(_, scale)
            | QuadNormal::DisplayBillboard(_, scale) => scale,
            _ => DisplayScale::None,
        }
    }

    pub fn model_billboard(&self, page: &MeshPage) -> Option<ModelBillboard> {
        let n = match self.normal {
            QuadNormal::ModelBillboard(n) | QuadNormal::DisplayBillboard(n, _) => n as usize,
            _ => return None,
        };
        let QuadPositions::Float(p) = self.positions else {
            return None;
        };
        Some(ModelBillboard {
            pivot: page.float_normals[n + 1],
            offsets: page.float_positions[p as usize + 1],
            normal: page.float_normals[n + 2],
        })
    }

    /// Mark the quad as camera-facing. Flat billboards are emitted in the
    /// canonical bottom-left, bottom-right, top-right, top-left order.
    pub fn with_billboard(mut self, billboard: BillboardMode) -> Self {
        self.billboard = billboard;
        self
    }

    /// Page-local vertex positions reconstructed exactly.
    pub fn positions(&self, page: &MeshPage) -> [[f32; 3]; 4] {
        self.positions_with(&page.float_positions)
    }

    /// Page-local vertex positions with an explicit float table.
    pub fn positions_with(&self, float_positions: &[[[f32; 3]; 4]]) -> [[f32; 3]; 4] {
        match self.positions {
            QuadPositions::Grid { scale, positions } => {
                positions.map(|position| position.map(|value| f32::from(value) / f32::from(scale)))
            }
            QuadPositions::Float(index) => float_positions[index as usize],
        }
    }

    pub fn uvs(&self) -> [[i16; 2]; 4] {
        self.uvs
    }

    /// Unit normal reconstructed exactly for axis directions.
    pub fn normal(&self, page: &MeshPage) -> [f32; 3] {
        self.normal_with(&page.float_normals)
    }

    pub fn normal_with(&self, float_normals: &[[f32; 3]]) -> [f32; 3] {
        match self.normal {
            QuadNormal::Axis(axis) | QuadNormal::DisplayAxis(axis, _) => axis.map(f32::from),
            QuadNormal::Float(index)
            | QuadNormal::DisplayFloat(index, _)
            | QuadNormal::ModelBillboard(index)
            | QuadNormal::DisplayBillboard(index, _) => float_normals[index as usize],
        }
    }

    /// Ambient-occlusion factor for vertex `index` in the float domain.
    pub fn ambient_occlusion(&self, index: usize) -> f32 {
        ambient_occlusion_level(self.ao[index])
    }
}

pub(crate) fn axis_normal(normal: [f32; 3]) -> Option<[i8; 3]> {
    let mut axis = [0i8; 3];
    for (component, packed) in normal.iter().zip(&mut axis) {
        *packed = if *component == 0.0 {
            // Equality canonicalizes -0.0 to +0.0. Rendering is unchanged and
            // keeping the sign would push many axis normals into the float table.
            0
        } else if *component == 1.0 {
            1
        } else if *component == -1.0 {
            -1
        } else {
            return None;
        };
    }
    Some(axis)
}

fn grid_positions(
    vertices: &[Vertex; 4],
    packing: PositionPacking,
) -> Option<(u16, [[i16; 3]; 4])> {
    let mut positions = [[0i16; 3]; 4];
    if packing == PositionPacking::Exact {
        // Every i16 / 16 is exactly representable. A single round trip rejects
        // fractions, saturation and non-finite inputs, accepting either zero sign.
        for (vertex, position) in vertices.iter().zip(&mut positions) {
            *position = vertex.position.map(|value| (value * 16.0) as i16);
            if position.map(|value| f32::from(value) / 16.0) != vertex.position {
                return None;
            }
        }
        return Some((16, positions));
    }

    // 1440 is the least common multiple of the common model denominators
    // (2, 3, 4, 5, 8, 9, 16), so vanilla fluid and plant fractions stay
    // exact. Arbitrary rotations land within 1/2880 block.
    for (vertex, position) in vertices.iter().zip(&mut positions) {
        for (axis, slot) in position.iter_mut().enumerate() {
            let scaled = vertex.position[axis] * 1440.0;
            if !scaled.is_finite() {
                return None;
            }
            let rounded = scaled.round();
            if rounded < f32::from(i16::MIN) || rounded > f32::from(i16::MAX) {
                return None;
            }
            *slot = rounded as i16;
        }
    }
    Some((1440, positions))
}

/// A 16x16x16 mesh page. Vertex positions are local to `origin`.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshPage {
    pub origin: [i32; 3],
    pub quads: Vec<Quad>,
    /// Non-grid positions and paired fixed/model positions for model billboards.
    pub float_positions: Vec<[[f32; 3]; 4]>,
    /// Non-axis normals and the normal/pivot records for model billboards.
    pub float_normals: Vec<[f32; 3]>,
    /// Per-block instance data, populated only by structured builds. Empty
    /// for the default quad-only build so every existing consumer is
    /// unaffected.
    pub instances: Vec<BlockInstance>,
}

/// One rendered block in a structured mesh: enough to place a shared block
/// model in the world and decide which of its quads are visible.
///
/// `visible_quads` indexes into the state's `BlockModel::quads` and `ao` is
/// parallel to it, one ambient-occlusion level per corner. `quad_range` is
/// the half-open range into `MeshPage::quads` that this block's model quads
/// occupy, so a consumer that draws the block through shared geometry knows
/// exactly which page quads to leave out of its own arena. Blocks that the
/// builder culled entirely (fully enclosed full cubes) emit no instance, and
/// fluid blocks emit none because their geometry depends on neighbours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockInstance {
    /// Page-local block position in whole blocks.
    pub position: [i32; 3],
    /// Canonical state id shared by equal states across every region.
    pub state_id: u32,
    /// Indices into the state's model quads that passed face culling.
    pub visible_quads: Vec<u8>,
    /// Per visible quad, four AO levels 0..=3.
    pub ao: Vec<[u8; 4]>,
    /// `[start, end)` into the page's quad vector for this block's model
    /// quads, in `visible_quads` order.
    pub quad_range: (u32, u32),
}

impl MeshPage {
    /// Page-local vertex positions for `quad`, reconstructed exactly.
    pub fn quad_positions(&self, quad: &Quad) -> [[f32; 3]; 4] {
        quad.positions(self)
    }

    /// Unit normal for `quad`, reconstructed exactly for axis directions.
    pub fn quad_normal(&self, quad: &Quad) -> [f32; 3] {
        quad.normal(self)
    }
}

/// One resolved block state for GPU instancing: the shared geometry, the
/// palette colour untextured quads render with, and the block name.
#[derive(Debug, Clone, PartialEq)]
pub struct StateGeometry {
    pub name: String,
    pub model: std::sync::Arc<crate::model::BlockModel>,
    pub color: crate::color::Rgba,
}

/// How much of a structured mesh a block-state instancing layout can take.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StateInstancingEligibility {
    pub instanced_states: u64,
    pub arena_only_states: u64,
    pub instanced_quads: u64,
    pub arena_only_quads: u64,
}

/// A deterministic mesh split into pages.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    pub pages: Vec<MeshPage>,
    pub statistics: MeshStatistics,
    /// Resolved block states indexed by canonical state id. Populated only
    /// by structured builds; empty otherwise.
    pub states: Vec<StateGeometry>,
    /// Block name per canonical state id, parallel to `states`.
    pub state_names: Vec<String>,
}

impl Mesh {
    /// The block model for a canonical state id.
    pub fn state_model(&self, state_id: u32) -> Option<&crate::model::BlockModel> {
        self.states
            .get(state_id as usize)
            .map(|state| state.model.as_ref())
    }

    /// Look up a canonical state id by block name. Structured meshes only.
    pub fn state_id(&self, name: &str) -> Option<u32> {
        self.state_names
            .iter()
            .position(|candidate| candidate == name)
            .map(|index| index as u32)
    }

    /// Every canonical state with its model, in state-id order. Empty for a
    /// default build.
    pub fn states(&self) -> impl Iterator<Item = (u32, &crate::model::BlockModel)> {
        self.states
            .iter()
            .enumerate()
            .map(|(index, state)| (index as u32, state.model.as_ref()))
    }

    /// How much of a structured mesh a block-state instancing layout can
    /// take. A state is eligible when every model quad is axis-aligned on
    /// the 1/16 grid, is not a billboard, and the model has at most 32
    /// quads; everything else stays on a per-quad arena. This mirrors the
    /// renderer's rule but is an estimate: the GPU state table decides.
    pub fn state_instancing_eligibility(&self) -> StateInstancingEligibility {
        const MAX_STATE_QUADS: usize = 32;
        let eligible: Vec<bool> = self
            .states
            .iter()
            .map(|state| {
                state.model.quads.len() <= MAX_STATE_QUADS
                    && state.model.quads.iter().all(|quad| {
                        quad.vertices.iter().all(|position| {
                            position.iter().all(|value| (value * 16.0).fract() == 0.0)
                        })
                    })
            })
            .collect();
        let mut result = StateInstancingEligibility::default();
        for is_eligible in &eligible {
            if *is_eligible {
                result.instanced_states += 1;
            } else {
                result.arena_only_states += 1;
            }
        }
        for page in &self.pages {
            for instance in &page.instances {
                let quads = (instance.quad_range.1 - instance.quad_range.0) as u64;
                if eligible
                    .get(instance.state_id as usize)
                    .copied()
                    .unwrap_or(false)
                {
                    result.instanced_quads += quads;
                } else {
                    result.arena_only_quads += quads;
                }
            }
        }
        result
    }

    /// Whether any quad requires camera-facing projection.
    pub fn has_billboards(&self) -> bool {
        self.pages.iter().any(|page| {
            page.quads
                .iter()
                .any(|quad| quad.billboard != BillboardMode::None)
        })
    }

    /// Estimated heap bytes held by page vectors and quad storage.
    pub fn heap_bytes(&self) -> u64 {
        let mut total = self.pages.capacity() as u64 * std::mem::size_of::<MeshPage>() as u64;
        for page in &self.pages {
            total += page.quads.capacity() as u64 * std::mem::size_of::<Quad>() as u64;
            total += page.float_positions.capacity() as u64
                * std::mem::size_of::<[[f32; 3]; 4]>() as u64;
            total += page.float_normals.capacity() as u64 * std::mem::size_of::<[f32; 3]>() as u64;
        }
        total
    }
}

/// Mesh counters used by the CLI and golden tests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshStatistics {
    pub pages: u64,
    pub quads: u64,
    pub vertices: u64,
    pub blocks_visited: u64,
    pub blocks_rendered: u64,
    pub unknown_blocks: u64,
    pub opaque_quads: u64,
    pub cutout_quads: u64,
    pub translucent_quads: u64,
}

/// Optional mesh construction behavior.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MeshBuildOptions {
    /// Merge coplanar unit faces with identical material, lighting, and UV
    /// mapping into larger quads. Disabled by default because it only pays off
    /// on builds with contiguous surfaces.
    pub greedy: bool,
    /// Round positions to a 1/1440 block grid instead of storing fractional
    /// fluid and plant vertices in the page float table. This lowers mesh
    /// memory but can move a small number of edge pixels.
    pub quantize_positions: bool,
    /// Also emit one [`BlockInstance`] per rendered block and the resolved
    /// block models on [`Mesh::states`]. The quad stream is unchanged, so
    /// this is purely additive for consumers that want to instance shared
    /// block geometry on the GPU.
    pub structured: bool,
}

impl MeshBuildOptions {
    /// Enable conservative greedy merging.
    pub const GREEDY: Self = Self {
        greedy: true,
        quantize_positions: false,
        structured: false,
    };

    /// Greedy merging collapses quads across neighbouring blocks, which
    /// breaks the one-instance-per-block contract. Refuse the combination
    /// rather than emit instances whose visible-quad list no longer matches
    /// the quad stream.
    pub fn validate(self) -> Result<(), crate::error::MeshError> {
        if self.greedy && self.structured {
            return Err(crate::error::MeshError::invalid_options(
                "greedy merging and structured output cannot be combined",
            ));
        }
        Ok(())
    }
}

/// Hard limits for a single mesh build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshLimits {
    pub max_pages: usize,
    pub max_quads: usize,
    pub max_vertices: usize,
}

impl Default for MeshLimits {
    fn default() -> Self {
        Self {
            max_pages: 65_536,
            max_quads: 5_000_000,
            max_vertices: 20_000_000,
        }
    }
}

impl MeshLimits {
    pub fn small() -> Self {
        Self {
            max_pages: 2,
            max_quads: 20,
            max_vertices: 80,
        }
    }
}

impl MeshStatistics {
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

#[cfg(test)]
mod tests {
    use super::{PositionPacking, Quad, QuadNormal, QuadPositions, Vertex, grid_positions};

    #[test]
    fn quad_stays_compact() {
        // Grid geometry is the dominant case. Keep accidental field growth
        // visible; the old f32-vertex form was 88 bytes.
        assert_eq!(std::mem::size_of::<QuadPositions>(), 28);
        assert_eq!(std::mem::size_of::<QuadNormal>(), 8);
        assert_eq!(std::mem::size_of::<Quad>(), 68);
    }

    #[test]
    fn exact_grid_requires_a_round_trip_even_at_the_last_coordinate() {
        let min = f32::from(i16::MIN) / 16.0;
        let max = f32::from(i16::MAX) / 16.0;
        let mut vertices = [Vertex {
            position: [min, -0.0, max],
            uv: [0; 2],
        }; 4];
        assert_eq!(
            grid_positions(&vertices, PositionPacking::Exact),
            Some((16, [[i16::MIN, 0, i16::MAX]; 4]))
        );

        for value in [
            min.next_down(),
            max.next_up(),
            max + 1.0 / 16.0,
            1.0_f32.next_down(),
            f32::from_bits(1),
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ] {
            vertices[3].position[2] = value;
            assert!(grid_positions(&vertices, PositionPacking::Exact).is_none());
        }
    }

    #[test]
    fn quantized_positions_use_the_common_denominator_scale() {
        let vertices = [
            Vertex {
                position: [0.2, 0.8, 0.0],
                uv: [0, 0],
            },
            Vertex {
                position: [1.0, 0.8, 0.0],
                uv: [0, 0],
            },
            Vertex {
                position: [1.0, 1.0, 0.0],
                uv: [0, 0],
            },
            Vertex {
                position: [0.2, 1.0, 0.0],
                uv: [0, 0],
            },
        ];

        assert!(grid_positions(&vertices, PositionPacking::Exact).is_none());
        let (scale, positions) = grid_positions(&vertices, PositionPacking::Quantize).unwrap();
        assert_eq!(scale, 1440);
        assert_eq!(positions[0], [288, 1152, 0]);
        assert_eq!(positions[1], [1440, 1152, 0]);
    }

    #[test]
    fn mesh_reports_billboard_quads() {
        use super::{BillboardMode, Mesh, MeshPage, MeshStatistics};
        use crate::color::RenderLayer;

        let quad = Quad {
            positions: QuadPositions::Grid {
                scale: 16,
                positions: [[0; 3]; 4],
            },
            normal: QuadNormal::Axis([0, 0, 1]),
            uvs: [[0; 2]; 4],
            color: [255; 4],
            ao: [3; 4],
            texture: 0,
            layer: RenderLayer::Opaque,
            shade: false,
            billboard: BillboardMode::Center,
        };
        let mesh = Mesh {
            pages: vec![MeshPage {
                origin: [0; 3],
                quads: vec![quad],
                float_positions: Vec::new(),
                float_normals: Vec::new(),
                instances: Vec::new(),
            }],
            statistics: MeshStatistics::default(),
            states: Vec::new(),
            state_names: Vec::new(),
        };
        assert!(mesh.has_billboards());
    }
}
