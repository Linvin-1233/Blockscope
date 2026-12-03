//! Compact instance record for axis-aligned quads.
//!
//! The full [`super::instance::GpuQuad`] record carries four page-local
//! positions and a Q12 UV per corner so that any quad can be encoded. Block
//! geometry is axis-aligned on the 1/16 grid, so it only needs an origin, two
//! extents, and a face code. The shader rebuilds the four corners from those
//! fields with a constant corner table, which removes the per-vertex corner
//! selection, normal unpacking, and 92-byte stride of the full record.
//!
//! Quads that do not qualify are not an error; the region builder routes them
//! to the fallback arena with the full record.

use crate::RenderOptions;
use blockscope_mesh::{MeshPage, Quad, QuadPositions, RenderLayer};

/// Normal axis and sign packed into three bits. Values are also the shader's
/// face-group constant, so the order must stay stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum NormalCode {
    NegX = 0,
    PosX = 1,
    NegY = 2,
    PosY = 3,
    NegZ = 4,
    PosZ = 5,
}

/// Compact record for axis-aligned quads on the 1/16 grid inside one region.
/// The shader rebuilds the four corners from origin, size, and face group.
///
/// `packed` holds `normal` in bits 0..=2, `cutout` in bit 3, `translucent`
/// in bit 4, and `shade_off` in bit 5. Face shade has one value per face
/// group, so the shader derives it from the face-group constant and only
/// needs to know whether the quad opted out.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct CompactQuad {
    /// Region-local minimum corner in 1/16 block units. `w` is zero.
    pub(super) origin: [i16; 4],
    /// Corner 0 UV, then the signed UV span to corner 2, in Q12 units.
    pub(super) uv_rect: [i16; 4],
    /// Extent along the face's two tangent axes in 1/16 block units. Axis
    /// order follows [`corner_layout`].
    pub(super) size: [u16; 2],
    pub(super) color: [u8; 4],
    pub(super) ao: [u8; 4],
    pub(super) texture: u16,
    pub(super) packed: u16,
}

const PACK_NORMAL: u16 = 0b111;
const PACK_CUTOUT: u16 = 1 << 3;
const PACK_TRANSLUCENT: u16 = 1 << 4;
const PACK_SHADE_OFF: u16 = 1 << 5;

impl CompactQuad {
    /// Face group: 0..=5 for -X,+X,-Y,+Y,-Z,+Z. Mirrors
    /// `instance::face_group` for the six axis groups.
    pub(super) const fn face_group(self) -> usize {
        self.normal() as usize
    }

    // The accessors below are CPU mirrors of the shader's decoding. They are
    // the executable documentation of the record layout and are exercised by
    // the unit tests; production code decodes the packed fields in the shader.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) const fn normal(self) -> NormalCode {
        match self.packed & PACK_NORMAL {
            0 => NormalCode::NegX,
            1 => NormalCode::PosX,
            2 => NormalCode::NegY,
            3 => NormalCode::PosY,
            4 => NormalCode::NegZ,
            _ => NormalCode::PosZ,
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) const fn is_cutout(self) -> bool {
        self.packed & PACK_CUTOUT != 0
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) const fn is_translucent(self) -> bool {
        self.packed & PACK_TRANSLUCENT != 0
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) const fn shade_off(self) -> bool {
        self.packed & PACK_SHADE_OFF != 0
    }
}

const ATTRIBUTES: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
    0 => Sint16x4,
    1 => Sint16x4,
    2 => Uint16x2,
    3 => Unorm8x4,
    4 => Uint8x4,
    5 => Uint16,
    6 => Uint16
];

pub(super) fn layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<CompactQuad>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &ATTRIBUTES,
    }
}

/// Face groups with an axis normal. Group 6 (unassigned) has no compact
/// pipeline because those quads never qualify.
pub(super) const COMPACT_FACE_GROUPS: usize = 6;

/// `Region` uniform: one `vec4<f32>` per region. The per-region stride in
/// the shared buffer is padded to the device's
/// `min_uniform_buffer_offset_alignment`; this is only the binding size.
pub(super) const REGION_UNIFORM_SIZE: u64 = std::mem::size_of::<[f32; 4]>() as u64;

/// `FaceShades` uniform: six `vec4<f32>`.
pub(super) const FACE_SHADE_UNIFORM_SIZE: wgpu::BufferSize =
    wgpu::BufferSize::new((std::mem::size_of::<[f32; 4]>() * COMPACT_FACE_GROUPS) as u64)
        .expect("face shade uniform size");

/// Face shade per face group in the same order as the shader table, computed
/// with the same `LightingProfile::face_shade` the full record path uses.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct FaceShades {
    pub(super) shades: [[f32; 4]; COMPACT_FACE_GROUPS],
}

impl FaceShades {
    pub(super) fn new(lighting: crate::LightingProfile) -> Self {
        Self {
            shades: std::array::from_fn(|group| {
                let shade = lighting.face_shade(face_normal(group));
                [shade, 0.0, 0.0, 0.0]
            }),
        }
    }
}

/// One pipeline per axis face group. The face group is a pipeline constant so
/// the shader's tangent-axis and normal-axis selection folds to constants.
pub(super) fn create_pipelines(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> [wgpu::RenderPipeline; COMPACT_FACE_GROUPS] {
    std::array::from_fn(|group| {
        let constants = [("FACE_GROUP", group as f64)];
        let buffers = [Some(layout())];
        let targets = [Some(wgpu::ColorTargetState {
            format: super::backend::COLOR_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blockscope gpu compact"),
            layout: Some(pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &constants,
                    zero_initialize_workgroup_memory: true,
                },
                buffers: &buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: super::backend::DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: 1,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    })
}

/// One WBOIT pipeline per axis face group for the translucent layer. Same
/// vertex shader, vertex layout, and pipeline layout as [`create_pipelines`];
/// only the fragment entry point and blend state differ, both owned by
/// `backend::create_wboit_pipeline` so the WBOIT math has one definition.
pub(super) fn create_wboit_pipelines(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> [wgpu::RenderPipeline; COMPACT_FACE_GROUPS] {
    std::array::from_fn(|group| {
        super::backend::create_wboit_pipeline(
            device,
            pipeline_layout,
            shader,
            &[layout()],
            &[("FACE_GROUP", group as f64)],
        )
    })
}

/// Corner layout for a face group: which world axes the two tangent
/// coordinates use, and for each corner whether it sits at the max (true) or
/// min (false) extent along each axis.
///
/// The mesh emits corners in a winding that depends on the normal sign, so
/// the corner-to-extent mapping is per face group. Corner 2 is always the
/// opposite of corner 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CornerLayout {
    pub(super) u_axis: usize,
    pub(super) v_axis: usize,
    /// `(on_u_max, on_v_max)` for corners 0..=3.
    pub(super) signs: [(bool, bool); 4],
}

/// Corner layout per face group, derived from the mesh's face emission order.
pub(super) const fn corner_layout(group: usize) -> CornerLayout {
    match group {
        // -X: corners (y0,z1),(y1,z1),(y1,z0),(y0,z0); u = +Y, v = +Z.
        0 => CornerLayout {
            u_axis: 1,
            v_axis: 2,
            signs: [(false, true), (true, true), (true, false), (false, false)],
        },
        // +X: corners (y0,z0),(y1,z0),(y1,z1),(y0,z1); u = +Y, v = +Z.
        1 => CornerLayout {
            u_axis: 1,
            v_axis: 2,
            signs: [(false, false), (true, false), (true, true), (false, true)],
        },
        // -Y: corners (x0,z1),(x0,z0),(x1,z0),(x1,z1); u = +Z, v = +X.
        2 => CornerLayout {
            u_axis: 2,
            v_axis: 0,
            signs: [(true, false), (false, false), (false, true), (true, true)],
        },
        // +Y: corners (x0,z0),(x0,z1),(x1,z1),(x1,z0); u = +Z, v = +X.
        3 => CornerLayout {
            u_axis: 2,
            v_axis: 0,
            signs: [(false, false), (true, false), (true, true), (false, true)],
        },
        // -Z: corners (x0,y0),(x0,y1),(x1,y1),(x1,y0); u = +Y, v = +X.
        4 => CornerLayout {
            u_axis: 1,
            v_axis: 0,
            signs: [(false, false), (true, false), (true, true), (false, true)],
        },
        // +Z: corners (x1,y0),(x1,y1),(x0,y1),(x0,y0); u = +Y, v = +X.
        _ => CornerLayout {
            u_axis: 1,
            v_axis: 0,
            signs: [(false, true), (true, true), (true, false), (false, false)],
        },
    }
}

/// Normal vector for a face group, used for the CPU shade mirror.
pub(super) const fn face_normal(group: usize) -> [f32; 3] {
    match group {
        0 => [-1.0, 0.0, 0.0],
        1 => [1.0, 0.0, 0.0],
        2 => [0.0, -1.0, 0.0],
        3 => [0.0, 1.0, 0.0],
        4 => [0.0, 0.0, -1.0],
        _ => [0.0, 0.0, 1.0],
    }
}

/// Build a compact record when `quad` is an axis-aligned rectangle on the
/// 1/16 grid that fits inside the region starting at `region_origin` blocks.
pub(super) fn qualify(
    page: &MeshPage,
    quad: &Quad,
    region_origin: [i32; 3],
    options: &RenderOptions,
) -> Option<CompactQuad> {
    if quad.billboard != blockscope_mesh::BillboardMode::None {
        return None;
    }
    let QuadPositions::Grid { scale, positions } = quad.positions else {
        return None;
    };
    let normal = page.quad_normal(quad);
    // Exactly one axis component of magnitude one, the rest zero.
    let normal_axis = (0..3).find(|index| normal[*index].abs() > 0.5)?;
    if (normal[normal_axis].abs() - 1.0).abs() > 1e-6
        || (0..3)
            .filter(|index| *index != normal_axis)
            .any(|index| normal[index].abs() > 1e-6)
    {
        return None;
    }
    let group = match (normal_axis, normal[normal_axis] > 0.0) {
        (0, false) => NormalCode::NegX,
        (0, true) => NormalCode::PosX,
        (1, false) => NormalCode::NegY,
        (1, true) => NormalCode::PosY,
        (_, false) => NormalCode::NegZ,
        (_, true) => NormalCode::PosZ,
    };
    let layout = corner_layout(group as usize);
    let (u_axis, v_axis) = (layout.u_axis, layout.v_axis);

    // Rescale the grid units to 1/16 block units. Entity models may pack at
    // other scales; only exact multiples of 1/16 qualify.
    let to_sixteenths = |value: i16| -> Option<i64> {
        let scaled = i64::from(value) * 16;
        if scaled % i64::from(scale) != 0 {
            return None;
        }
        Some(scaled / i64::from(scale))
    };

    // Every corner must sit on one plane along the normal axis, and the
    // tangent coordinates must form a rectangle.
    let mut min = [i64::MAX; 3];
    let mut max = [i64::MIN; 3];
    let mut plane: Option<i64> = None;
    let mut corner_units = [[0i64; 3]; 4];
    for (corner, position) in positions.iter().enumerate() {
        for (axis_index, value) in position.iter().enumerate() {
            let units = to_sixteenths(*value)?;
            corner_units[corner][axis_index] = units;
            min[axis_index] = min[axis_index].min(units);
            max[axis_index] = max[axis_index].max(units);
        }
        match plane {
            None => plane = Some(corner_units[corner][normal_axis]),
            Some(value) if value != corner_units[corner][normal_axis] => return None,
            Some(_) => {}
        }
    }
    // Each corner must sit exactly where the face group's corner layout says
    // it does, so the shader's table rebuilds the same winding.
    for (corner, (on_u_max, on_v_max)) in layout.signs.iter().enumerate() {
        let u = corner_units[corner][u_axis];
        let v = corner_units[corner][v_axis];
        let u_expected = if *on_u_max { max[u_axis] } else { min[u_axis] };
        let v_expected = if *on_v_max { max[v_axis] } else { min[v_axis] };
        if u != u_expected || v != v_expected {
            return None;
        }
    }
    if max[u_axis] == min[u_axis] || max[v_axis] == min[v_axis] {
        return None;
    }

    let mut origin = [0i16; 4];
    for axis_index in 0..3 {
        let local = min[axis_index]
            + (i64::from(page.origin[axis_index]) - i64::from(region_origin[axis_index])) * 16;
        origin[axis_index] = i16::try_from(local).ok()?;
    }
    let extent = |axis_index: usize| u16::try_from(max[axis_index] - min[axis_index]).ok();
    let size = [extent(u_axis)?, extent(v_axis)?];

    // UVs must be an axis-aligned rectangle in texture space so that two
    // corners describe all four.
    let uvs = quad.uvs();
    let uv_rect = [
        uvs[0][0],
        uvs[0][1],
        uvs[2][0].checked_sub(uvs[0][0])?,
        uvs[2][1].checked_sub(uvs[0][1])?,
    ];
    let probe = CompactQuad {
        origin,
        uv_rect,
        size,
        color: quad.color,
        ao: quad.ao,
        texture: quad.texture,
        packed: group as u16,
    };
    if corner_uvs(probe) != uvs {
        return None;
    }

    let mut packed = group as u16;
    if quad.layer == RenderLayer::Cutout {
        packed |= PACK_CUTOUT;
    } else if quad.layer == RenderLayer::Translucent {
        packed |= PACK_TRANSLUCENT;
    }
    if !quad.shade {
        packed |= PACK_SHADE_OFF;
    }
    let ao = match options.lighting {
        crate::LightingProfile::FlatV1 => [3u8; 4],
        crate::LightingProfile::SimpleAoV1 => quad.ao,
    };
    Some(CompactQuad {
        packed,
        origin,
        uv_rect,
        size,
        color: quad.color,
        ao,
        texture: quad.texture,
    })
}

/// Corner UVs in the same corner order as [`Quad::uvs`].
///
/// `face_uv` in `blockscope-mesh` derives UVs from position with v running
/// top-down on every face, so for every face group corner 1 differs from
/// corner 0 along v only and corner 3 along u only. Corner 2 is the diagonal.
pub(super) fn corner_uvs(record: CompactQuad) -> [[i16; 2]; 4] {
    let [u0, v0, du, dv] = record.uv_rect;
    [
        [u0, v0],
        [u0, v0.saturating_add(dv)],
        [u0.saturating_add(du), v0.saturating_add(dv)],
        [u0.saturating_add(du), v0],
    ]
}

/// Page-local corner positions in the same corner order as
/// [`MeshPage::quad_positions`]. This is the CPU mirror of the shader's corner
/// table and is what the parity tests compare against.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn corner_positions(record: CompactQuad, page_origin: [i32; 3]) -> [[f32; 3]; 4] {
    let layout = corner_layout(record.face_group());
    let normal_axis = match record.normal() {
        NormalCode::NegX | NormalCode::PosX => 0,
        NormalCode::NegY | NormalCode::PosY => 1,
        NormalCode::NegZ | NormalCode::PosZ => 2,
    };
    let mut corners = [[0f32; 3]; 4];
    for (corner, position) in corners.iter_mut().enumerate() {
        let (on_u_max, on_v_max) = layout.signs[corner];
        let value = |axis_index: usize, extent: u16, use_max: bool| -> f32 {
            let units =
                i32::from(record.origin[axis_index]) + if use_max { i32::from(extent) } else { 0 };
            (f64::from(units) / 16.0 - f64::from(page_origin[axis_index])) as f32
        };
        position[normal_axis] = value(normal_axis, 0, false);
        position[layout.u_axis] = value(layout.u_axis, record.size[0], on_u_max);
        position[layout.v_axis] = value(layout.v_axis, record.size[1], on_v_max);
    }
    corners
}

/// Face group for a compact record. Mirrors `instance::face_group`.
pub(super) const fn face_group(record: CompactQuad) -> usize {
    (record.packed & PACK_NORMAL) as usize
}

/// CPU mirror of the shader shade: the face shade for the face group unless
/// the quad opted out, or 1.0 under flat lighting.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn shade(record: CompactQuad, lighting: crate::LightingProfile) -> f32 {
    if record.shade_off() {
        1.0
    } else {
        lighting.face_shade(face_normal(face_group(record)))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CompactQuad, FaceShades, PACK_CUTOUT, PACK_SHADE_OFF, corner_positions, corner_uvs,
        face_group, face_normal, layout, qualify, shade,
    };
    use crate::{LightingProfile, RenderOptions};
    use blockscope_mesh::FaceDirection;
    use blockscope_mesh::{BillboardMode, MeshPage, Quad, QuadPositions, RenderLayer, Vertex};

    /// The shaders select these flags with their own constants. A
    /// mismatch is invisible in a render test when nothing sits behind
    /// the quad: a fragment written with alpha 0 looks the same as a
    /// discarded one. So the constants are compared directly.
    ///
    /// The cutout flag was bit 0 in both shaders while the record packs
    /// it in bit 3, which is inside the face-group code. That made the
    /// alpha test depend on the face: it never ran on -X/-Y/-Z, so a
    /// tree's holes wrote depth and hid whatever was behind them.
    #[test]
    fn shader_flag_constants_match_the_record_packing() {
        for (name, shader) in [
            ("compact.wgsl", include_str!("compact.wgsl")),
            ("instanced.wgsl", include_str!("instanced.wgsl")),
        ] {
            for (constant, packed) in [
                ("FLAG_CUTOUT", PACK_CUTOUT),
                ("PACK_SHADE_OFF", PACK_SHADE_OFF),
            ] {
                let bit = packed.trailing_zeros();
                let expected = format!("const {constant}: u32 = 1u << {bit}u;");
                assert!(
                    shader.contains(&expected),
                    "{name} must declare `{expected}` to match the record packing; \
                     the record holds {constant} in bit {bit}"
                );
            }
        }
    }

    fn face_page(origin: [i32; 3], normal: [f32; 3], positions: [[f32; 3]; 4]) -> MeshPage {
        let mut float_positions = Vec::new();
        let mut float_normals = Vec::new();
        let uvs = [[0, 0], [4096, 0], [4096, 4096], [0, 4096]];
        let quad = Quad::new(
            std::array::from_fn(|index| Vertex {
                position: positions[index],
                uv: uvs[index],
            }),
            normal,
            [10, 20, 30, 255],
            [3, 2, 1, 0],
            7,
            RenderLayer::Cutout,
            true,
            &mut float_positions,
            &mut float_normals,
        );
        MeshPage {
            origin,
            quads: vec![quad],
            float_positions,
            float_normals,
            instances: Vec::new(),
        }
    }

    /// Emit one face exactly as `blockscope-mesh` does: corners follow the
    /// face group's layout and UVs follow `face_uv` for that direction.
    fn mesh_face(origin: [i32; 3], group: usize, min: [f32; 3], extent: [f32; 2]) -> MeshPage {
        let layout = super::corner_layout(group);
        let normal_axis = match group {
            0 | 1 => 0,
            2 | 3 => 1,
            _ => 2,
        };
        let mut positions = [[0f32; 3]; 4];
        for (corner, (on_u, on_v)) in layout.signs.iter().enumerate() {
            positions[corner][normal_axis] = min[normal_axis];
            positions[corner][layout.u_axis] =
                min[layout.u_axis] + if *on_u { extent[0] } else { 0.0 };
            positions[corner][layout.v_axis] =
                min[layout.v_axis] + if *on_v { extent[1] } else { 0.0 };
        }
        // UVs come from the same face_uv derivation the mesh uses, scaled to
        // Q12 like the mesh does.
        let direction = match group {
            0 => FaceDirection::West,
            1 => FaceDirection::East,
            2 => FaceDirection::Down,
            3 => FaceDirection::Up,
            4 => FaceDirection::North,
            _ => FaceDirection::South,
        };
        let uv_float = blockscope_mesh::face_uv(
            direction,
            positions.map(|position| position.map(|value| value * 16.0)),
        );
        let uvs = uv_float.map(blockscope_mesh::encode_uv);
        let mut float_positions = Vec::new();
        let mut float_normals = Vec::new();
        let mut normal = [0.0f32; 3];
        normal[normal_axis] = if group.is_multiple_of(2) { -1.0 } else { 1.0 };
        let quad = Quad::new(
            std::array::from_fn(|index| Vertex {
                position: positions[index],
                uv: uvs[index],
            }),
            normal,
            [10, 20, 30, 255],
            [3, 2, 1, 0],
            7,
            RenderLayer::Cutout,
            true,
            &mut float_positions,
            &mut float_normals,
        );
        MeshPage {
            origin,
            quads: vec![quad],
            float_positions,
            float_normals,
            instances: Vec::new(),
        }
    }

    fn south_face(origin: [i32; 3]) -> MeshPage {
        mesh_face(origin, 5, [0.0, 0.0, 1.0], [1.0, 1.0])
    }

    #[test]
    fn compact_record_is_32_bytes_without_padding() {
        assert_eq!(std::mem::size_of::<CompactQuad>(), 32);
        // All fields are at most 2-byte aligned, so the record itself is too.
        // wgpu only needs the stride to be a multiple of 4.
        let align = std::mem::align_of::<CompactQuad>();
        assert!(
            32u32.is_multiple_of(align as u32),
            "size must be a multiple of alignment"
        );
        assert!(32u32.is_multiple_of(4));
    }

    #[test]
    fn compact_layout_offsets_match_the_record() {
        let layout = layout();
        assert_eq!(layout.array_stride, 32);
        assert_eq!(layout.step_mode, wgpu::VertexStepMode::Instance);
        let offsets: Vec<u64> = layout.attributes.iter().map(|attr| attr.offset).collect();
        assert_eq!(offsets, vec![0, 8, 16, 20, 24, 28, 30]);
    }

    #[test]
    fn qualify_accepts_an_axis_aligned_grid_face() {
        let page = south_face([0, 0, 0]);
        let options = RenderOptions::default();
        let record =
            qualify(&page, &page.quads[0], [0, 0, 0], &options).expect("unit face qualifies");
        assert_eq!(face_group(record), 5);
        assert_eq!(record.origin, [0, 0, 16, 0]);
        assert_eq!(record.size, [16, 16]);
        assert_eq!(record.texture, 7);
        assert_eq!(record.color, [10, 20, 30, 255]);
        assert_eq!(record.ao, [3, 2, 1, 0]);
        assert!(record.is_cutout());
        assert!(!record.is_translucent());
        assert!(!record.shade_off());
    }

    #[test]
    fn qualify_rejects_off_grid_positions() {
        let page = face_page(
            [0, 0, 0],
            [0.0, 0.0, 1.0],
            [
                [0.0, 0.0, 1.0],
                [0.5, 0.0, 1.0],
                [0.5, 0.3, 1.0],
                [0.0, 0.3, 1.0],
            ],
        );
        assert!(matches!(page.quads[0].positions, QuadPositions::Float(_)));
        let options = RenderOptions::default();
        assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
    }

    #[test]
    fn qualify_rejects_float_normals() {
        let page = face_page(
            [0, 0, 0],
            [0.0, 0.6, 0.8],
            [
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
        );
        assert_eq!(page.quad_normal(&page.quads[0]), [0.0, 0.6, 0.8]);
        let options = RenderOptions::default();
        assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
    }

    #[test]
    fn qualify_rejects_billboards() {
        let mut page = south_face([0, 0, 0]);
        page.quads[0] = page.quads[0]
            .clone()
            .with_billboard(BillboardMode::Vertical);
        let options = RenderOptions::default();
        assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
    }

    #[test]
    fn qualify_rejects_non_planar_quads() {
        // The normal is axis-aligned but the corners are not on one plane
        // along that axis, so no (origin, size) pair reconstructs it.
        let page = face_page(
            [0, 0, 0],
            [0.0, 0.0, 1.0],
            [
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 1.0],
                [1.0, 1.0, 1.0],
                [0.0, 1.0, 0.0],
            ],
        );
        let options = RenderOptions::default();
        assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
    }

    #[test]
    fn qualify_rejects_non_rectangular_quads() {
        // Planar along Z, but the four corners do not form a rectangle.
        let page = face_page(
            [0, 0, 0],
            [0.0, 0.0, 1.0],
            [
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.5, 0.0],
                [0.0, 1.0, 0.0],
            ],
        );
        let options = RenderOptions::default();
        assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
    }

    #[test]
    fn qualify_rejects_origins_that_overflow_i16() {
        // The record stores region-local 1/16 units in i16, so a page more
        // than 2047 blocks from the region origin cannot be encoded. The
        // region builder must pass a region origin that keeps pages local.
        let page = south_face([2048, 0, 0]);
        let options = RenderOptions::default();
        assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
        // The same page qualifies once the region origin is next to it.
        assert!(qualify(&page, &page.quads[0], [2048, 0, 0], &options).is_some());
    }

    #[test]
    fn qualify_accepts_a_page_in_the_same_region_with_region_local_origin() {
        let page = south_face([16, 16, 16]);
        let options = RenderOptions::default();
        let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).expect("qualifies");
        // Page origin 16 blocks = 256 sixteenths, plus the face offset 16.
        assert_eq!(record.origin, [256, 256, 272, 0]);
    }

    #[test]
    fn qualify_rejects_uvs_that_are_not_a_rectangle() {
        let mut page = south_face([0, 0, 0]);
        page.quads[0].uvs = [[0, 0], [4096, 0], [4096, 4096], [100, 4096]];
        let options = RenderOptions::default();
        assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
    }

    #[test]
    fn corner_positions_round_trip_matches_page_positions() {
        let page = south_face([5, 7, 3]);
        let options = RenderOptions::default();
        let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).expect("qualifies");
        let reconstructed = corner_positions(record, [5, 7, 3]);
        assert_eq!(reconstructed, page.quad_positions(&page.quads[0]));
    }

    #[test]
    fn corner_positions_match_for_every_face_group() {
        // Asymmetric min and extent per axis, so a swapped tangent axis or a
        // flipped sign shows up as a position mismatch.
        let mins: [[f32; 3]; 6] = [
            [1.0, 2.0, 3.0],
            [1.0, 2.0, 3.0],
            [3.0, 1.0, 2.0],
            [3.0, 1.0, 2.0],
            [2.0, 3.0, 1.0],
            [2.0, 3.0, 1.0],
        ];
        let options = RenderOptions::default();
        for (group, min) in mins.into_iter().enumerate() {
            let page = mesh_face([0, 0, 0], group, min, [1.0, 2.0]);
            let record = qualify(&page, &page.quads[0], [0, 0, 0], &options)
                .unwrap_or_else(|| panic!("group {group} should qualify"));
            assert_eq!(face_group(record), group, "group {group}");
            assert_eq!(
                corner_positions(record, [0, 0, 0]),
                page.quad_positions(&page.quads[0]),
                "group {group}"
            );
            assert_eq!(corner_uvs(record), page.quads[0].uvs(), "group {group}");
        }
    }

    #[test]
    fn uv_rect_decodes_to_the_original_uvs() {
        let page = south_face([0, 0, 0]);
        let options = RenderOptions::default();
        let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).expect("qualifies");
        assert_eq!(corner_uvs(record), page.quads[0].uvs());
    }

    #[test]
    fn face_group_of_a_record_matches_the_face_group_rule() {
        // One unit face per axis through the mesh emitter helper, so the
        // normal sign maps to the same face group the full record path uses.
        for (group, normal) in [
            (0usize, [-1.0, 0.0, 0.0]),
            (1, [1.0, 0.0, 0.0]),
            (2, [0.0, -1.0, 0.0]),
            (3, [0.0, 1.0, 0.0]),
            (4, [0.0, 0.0, -1.0]),
            (5, [0.0, 0.0, 1.0]),
        ] {
            let page = mesh_face([0, 0, 0], group, [0.0; 3], [1.0, 1.0]);
            assert_eq!(page.quad_normal(&page.quads[0]), normal, "group {group}");
            let options = RenderOptions::default();
            let record = qualify(&page, &page.quads[0], [0, 0, 0], &options)
                .unwrap_or_else(|| panic!("group {group} should qualify"));
            assert_eq!(face_group(record), group, "group {group}");
            assert_eq!(face_normal(group), normal, "group {group}");
        }
    }

    #[test]
    fn shade_follows_lighting_profile_and_quad_shade_flag() {
        let mut page = south_face([0, 0, 0]);
        let options = RenderOptions {
            lighting: LightingProfile::SimpleAoV1,
            ..Default::default()
        };
        let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).unwrap();
        let expected = options.lighting.face_shade([0.0, 0.0, 1.0]);
        assert!((shade(record, options.lighting) - expected).abs() < 1e-6);

        page.quads[0].shade = false;
        let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).unwrap();
        assert_eq!(shade(record, options.lighting), 1.0);

        let flat = RenderOptions {
            lighting: LightingProfile::FlatV1,
            ..Default::default()
        };
        page.quads[0].shade = true;
        let record = qualify(&page, &page.quads[0], [0, 0, 0], &flat).unwrap();
        assert_eq!(shade(record, flat.lighting), 1.0);
        assert_eq!(record.ao, [3, 3, 3, 3]);
    }

    #[test]
    fn translucent_layer_is_flagged() {
        let mut page = south_face([0, 0, 0]);
        page.quads[0].layer = RenderLayer::Translucent;
        let options = RenderOptions::default();
        let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).unwrap();
        assert!(record.is_translucent());
        assert!(!record.is_cutout());
    }

    #[test]
    fn opaque_layer_sets_no_layer_flags() {
        let mut page = south_face([0, 0, 0]);
        page.quads[0].layer = RenderLayer::Opaque;
        let options = RenderOptions::default();
        let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).unwrap();
        assert!(!record.is_translucent());
        assert!(!record.is_cutout());
    }

    #[test]
    fn face_shades_match_the_lighting_profile_per_group() {
        let shades = FaceShades::new(LightingProfile::SimpleAoV1);
        assert_eq!(std::mem::size_of::<FaceShades>(), 96);
        for (group, shade) in shades.shades.iter().enumerate() {
            let expected = LightingProfile::SimpleAoV1.face_shade(face_normal(group));
            assert_eq!(shade[0], expected, "group {group}");
        }
        let flat = FaceShades::new(LightingProfile::FlatV1);
        assert!(flat.shades.iter().all(|shade| shade[0] == 1.0));
    }

    #[test]
    fn fluid_surface_quads_do_not_qualify_but_full_cube_translucent_quads_do() {
        use blockscope_mesh::{ColorBlockCatalog, Mesh, MeshLimits, build_mesh};
        use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
        let build = |palette: Vec<BlockStateKey>, cells: &[u32]| -> Mesh {
            let states =
                PackedIndices::from_values(PackedIndices::bits_for_palette(palette.len()), cells)
                    .unwrap();
            let region = Region {
                name: "main".to_string(),
                origin: [0, 0, 0],
                size: [2, 2, 2],
                data_version: 3700,
                palette,
                states,
                block_entities: Vec::new(),
                entities: Vec::new(),
                pending_block_tick_count: 0,
                pending_fluid_tick_count: 0,
            };
            let scene = Scene::new(
                SceneMetadata {
                    litematic_version: 7,
                    minecraft_data_version: 3700,
                    ..Default::default()
                },
                vec![region],
                Vec::new(),
            )
            .unwrap();
            build_mesh(
                &scene,
                &ColorBlockCatalog::default(),
                &MeshLimits::default(),
            )
            .unwrap()
        };
        let options = RenderOptions::default();
        let count = |mesh: &Mesh| -> (usize, usize) {
            let mut accepted = 0;
            let mut rejected = 0;
            for page in &mesh.pages {
                for quad in &page.quads {
                    if quad.layer != RenderLayer::Translucent {
                        continue;
                    }
                    if qualify(page, quad, [0, 0, 0], &options).is_some() {
                        accepted += 1;
                    } else {
                        rejected += 1;
                    }
                }
            }
            (accepted, rejected)
        };

        // Ice and glass are translucent full cubes on the 1/16 grid, so every
        // quad takes the compact record.
        let cubes = build(
            ["minecraft:air", "minecraft:ice", "minecraft:glass"]
                .iter()
                .map(|name| BlockStateKey::simple(*name))
                .collect(),
            &[1, 1, 1, 1, 2, 2, 2, 2],
        );
        assert_eq!(count(&cubes), (32, 0));

        // Water is never on the grid: a resting source surface sits at 8/9 of
        // a block and flowing water slopes between corner heights, so the mesh
        // emits float-position quads. These go to the fallback as full records
        // and the translucent session must still draw them there.
        let water = build(
            ["minecraft:air", "minecraft:stone", "minecraft:water"]
                .iter()
                .map(|name| BlockStateKey::simple(*name))
                .collect(),
            &[1, 1, 1, 1, 2, 2, 2, 2],
        );
        let (accepted, rejected) = count(&water);
        assert_eq!(accepted, 0);
        assert!(rejected > 0);
    }

    #[test]
    fn every_opaque_and_cutout_block_quad_in_a_real_mesh_qualifies() {
        // A real mesh mixes stone, leaves (cutout), and water (translucent).
        // All block faces are axis-aligned on the 1/16 grid, so every
        // opaque/cutout quad must take the compact record.
        use blockscope_mesh::{ColorBlockCatalog, MeshLimits, build_mesh};
        use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
        let palette: Vec<BlockStateKey> = [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:oak_leaves",
            "minecraft:water",
        ]
        .iter()
        .map(|name| BlockStateKey::simple(*name))
        .collect();
        let states = PackedIndices::from_values(
            PackedIndices::bits_for_palette(palette.len()),
            &[1, 2, 3, 1, 2, 3, 1, 2],
        )
        .unwrap();
        let region = Region {
            name: "main".to_string(),
            origin: [0, 0, 0],
            size: [2, 2, 2],
            data_version: 3700,
            palette,
            states,
            block_entities: Vec::new(),
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        };
        let scene = Scene::new(
            SceneMetadata {
                litematic_version: 7,
                minecraft_data_version: 3700,
                ..Default::default()
            },
            vec![region],
            Vec::new(),
        )
        .unwrap();
        let mesh = build_mesh(
            &scene,
            &ColorBlockCatalog::default(),
            &MeshLimits::default(),
        )
        .unwrap();
        eprintln!(
            "stats: opaque={} cutout={} translucent={} pages={}",
            mesh.statistics.opaque_quads,
            mesh.statistics.cutout_quads,
            mesh.statistics.translucent_quads,
            mesh.pages.len()
        );
        for page in &mesh.pages {
            eprintln!("page origin={:?} quads={}", page.origin, page.quads.len());
        }
        let options = RenderOptions::default();
        let mut rejected = Vec::new();
        let mut accepted = 0;
        for page in &mesh.pages {
            for quad in &page.quads {
                if quad.layer == RenderLayer::Translucent {
                    continue;
                }
                match qualify(page, quad, [0, 0, 0], &options) {
                    Some(_) => accepted += 1,
                    None => rejected.push(format!(
                        "layer={:?} positions={:?} normal={:?} corners={:?} uv0={:?} uv2={:?}",
                        quad.layer,
                        std::mem::discriminant(&quad.positions),
                        page.quad_normal(quad),
                        page.quad_positions(quad),
                        quad.uvs()[0],
                        quad.uvs()[2],
                    )),
                }
            }
        }
        assert!(!rejected.is_empty() || accepted > 0, "no quads found");
        assert!(
            rejected.is_empty(),
            "rejected {} quads:\n{}",
            rejected.len(),
            rejected.join("\n")
        );
    }
}
