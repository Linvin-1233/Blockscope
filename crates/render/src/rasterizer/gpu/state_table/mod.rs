//! Shared geometry table for block-state instancing.
//!
//! The compact arena stores one record per exposed quad. When a scene has
//! many distinct non-full blocks, 99.7% of those records are copies of the
//! same per-state faces. This table stores each state's model quads once as
//! `CompactQuad` records in model space (a unit cell at the origin); the
//! draw path then places them with one small record per block instance.
//!
//! The encoding reuses [`super::compact::qualify`] through a one-block page
//! so the corner layout, face group, and UV rules are identical to the arena
//! path. States whose model has a quad that does not qualify, or more than
//! [`MAX_STATE_QUADS`] quads, are marked `arena_only` and keep their quads on
//! the fallback arena.
//!
//! Below the table, [`InstanceRecord`] is the 16-byte per-block record and
//! [`InstanceSideTable`] holds the two per-instance values that do not fit
//! in it: the visible-quad mask and the per-corner AO.

use super::compact::{self, COMPACT_FACE_GROUPS, CompactQuad};
use crate::RenderOptions;
use blockscope_mesh::{MeshPage, Quad, StateGeometry, Vertex};
use wgpu::util::DeviceExt;

/// A state with more quads than fit in the per-instance visibility mask
/// stays on the arena path.
pub(super) const MAX_STATE_QUADS: usize = 32;

/// Per-state slice of the shared record table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StateRange {
    /// First record in `StateTable::records`.
    pub(super) offset: u32,
    /// Number of records. Zero for `arena_only` states and for air.
    pub(super) count: u8,
    /// Model quads in state order mapped to their record index, or `None`
    /// when the quad did not qualify. Kept so the per-instance
    /// `visible_quads` indices (which index `BlockModel::quads`) can be
    /// translated to record indices without a linear search.
    pub(super) quad_to_record: [Option<u8>; MAX_STATE_QUADS],
    pub(super) arena_only: bool,
}

/// One shared geometry table per session.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct StateTable {
    pub(super) records: Vec<CompactQuad>,
    pub(super) ranges: Vec<StateRange>,
}

impl StateTable {
    /// Encode every state's model quads. `states` is indexed by canonical
    /// state id, matching `Mesh::states`. Untextured quads take the state's
    /// palette colour; the model tint only applies to textured quads.
    pub(super) fn build(states: &[StateGeometry], options: &RenderOptions) -> Self {
        let mut records = Vec::new();
        let mut ranges = Vec::with_capacity(states.len());
        for state in states {
            ranges.push(encode_state(state, options, &mut records));
        }
        Self { records, ranges }
    }

    pub(super) fn range(&self, state_id: u32) -> Option<&StateRange> {
        self.ranges.get(state_id as usize)
    }

    /// Whether a state can be drawn through the instance path.
    pub(super) fn is_instanced(&self, state_id: u32) -> bool {
        self.range(state_id)
            .is_some_and(|range| !range.arena_only && range.count > 0)
    }

    /// Total bytes the table will occupy on the GPU.
    pub(super) fn bytes(&self) -> u64 {
        (self.records.len() * std::mem::size_of::<CompactQuad>()) as u64
    }
}

fn encode_state(
    state: &StateGeometry,
    options: &RenderOptions,
    records: &mut Vec<CompactQuad>,
) -> StateRange {
    let model = state.model.as_ref();
    let mut range = StateRange {
        offset: records.len() as u32,
        count: 0,
        quad_to_record: [None; MAX_STATE_QUADS],
        arena_only: false,
    };
    if model.quads.len() > MAX_STATE_QUADS {
        range.arena_only = true;
        return range;
    }
    // One throwaway page per state so qualify sees exactly what the arena
    // path sees for a block at the origin.
    let mut page = MeshPage {
        origin: [0; 3],
        quads: Vec::with_capacity(model.quads.len()),
        float_positions: Vec::new(),
        float_normals: Vec::new(),
        instances: Vec::new(),
    };
    for model_quad in &model.quads {
        // Model vertices are in 1/16 block units, matching the builder's
        // `corner / 16.0` before it emits a page quad.
        let uv = model_quad.uv.map(blockscope_mesh::encode_uv);
        // Untextured quads use the state's palette colour, as the builder
        // does; the model tint is only for textured quads.
        let color = if model_quad.texture == blockscope_mesh::NO_TEXTURE {
            state.color
        } else {
            model_quad.tint
        };
        page.quads.push(Quad::new_with_packing(
            std::array::from_fn(|index| Vertex {
                position: std::array::from_fn(|axis| model_quad.vertices[index][axis] / 16.0),
                uv: uv[index],
            }),
            model_quad.normal,
            color.to_array(),
            [3; 4],
            model_quad.texture,
            model_quad
                .layer
                .unwrap_or(blockscope_mesh::RenderLayer::Opaque),
            model_quad.shade,
            &mut page.float_positions,
            &mut page.float_normals,
            blockscope_mesh::PositionPacking::Exact,
        ));
    }
    for (index, quad) in page.quads.iter().enumerate() {
        match compact::qualify(&page, quad, [0; 3], options) {
            Some(record) => {
                range.quad_to_record[index] = Some(range.count);
                range.count += 1;
                records.push(record);
            }
            None => {
                // Roll back any records already committed for this state so
                // the next state's offset stays correct.
                records.truncate(range.offset as usize);
                range.count = 0;
                range.quad_to_record = [None; MAX_STATE_QUADS];
                range.arena_only = true;
                return range;
            }
        }
    }
    range
}

/// One block instance, 16 bytes. The shader adds `position` to each of the
/// state's model-space records and reads the mask and AO for the instance
/// from [`InstanceSideTable`] at `side_offset`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct InstanceRecord {
    /// Region-local block position in 1/16 units. `w` is zero.
    pub(super) position: [i16; 4],
    /// Canonical state id into the state table.
    pub(super) state_id: u32,
    /// Byte offset into the side table for this instance's entry.
    pub(super) side_offset: u32,
}

const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![
    0 => Sint16x4,
    1 => Uint32,
    2 => Uint32
];

pub(super) fn instance_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<InstanceRecord>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &INSTANCE_ATTRIBUTES,
    }
}

/// One instanced pipeline per axis face group. The face group is a pipeline
/// constant so the shader can reject quads outside the current draw's group
/// without a second vertex-buffer pass.
pub(super) fn create_pipelines(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> [wgpu::RenderPipeline; COMPACT_FACE_GROUPS] {
    std::array::from_fn(|group| {
        let constants = [("FACE_GROUP", group as f64)];
        let buffers = [Some(instance_layout())];
        let targets = [Some(wgpu::ColorTargetState {
            format: super::backend::COLOR_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blockscope gpu instanced"),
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

/// Storage view of `StateRange` for the shader: `offset.x` is the first
/// record and `offset.y` the count.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuStateRange {
    offset: [u32; 2],
    _pad: [u32; 2],
}

/// GPU buffers for the shared state table, bound as one group.
pub(super) struct StateTableBuffers {
    pub(super) bind_group: wgpu::BindGroup,
    _records: wgpu::Buffer,
    _ranges: wgpu::Buffer,
    _side: wgpu::Buffer,
}

/// Upload the state table and the concatenated per-region side tables.
///
/// Side table offsets in instance records are region-local, so the regions'
/// side bytes are concatenated and each region's instance records are
/// rebased by the running offset before upload.
pub(super) fn upload(
    device: &wgpu::Device,
    context: &super::backend::GpuContext,
    table: &StateTable,
    instances: &mut [EncodedInstances],
) -> StateTableBuffers {
    // Storage buffers cannot be empty; an all-arena_only table still needs
    // one valid record and one range slot for the shader to read safely.
    let mut record_bytes: Vec<u8> = bytemuck::cast_slice(&table.records).to_vec();
    if record_bytes.is_empty() {
        record_bytes.resize(std::mem::size_of::<CompactQuad>(), 0);
    }
    let records = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("blockscope gpu state records"),
        contents: &record_bytes,
        usage: wgpu::BufferUsages::STORAGE,
    });
    let ranges: Vec<GpuStateRange> = table
        .ranges
        .iter()
        .map(|range| GpuStateRange {
            offset: [range.offset, u32::from(range.count)],
            _pad: [0; 2],
        })
        .collect();
    let range_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("blockscope gpu state ranges"),
        contents: bytemuck::cast_slice(&ranges),
        usage: wgpu::BufferUsages::STORAGE,
    });
    // Concatenate side tables, padding each region to a whole u32 so the
    // shader's word reads never straddle a region boundary.
    let mut side_bytes: Vec<u8> = Vec::new();
    let mut side_base = 0u32;
    for encoded in instances.iter_mut() {
        for record in encoded.records.iter_mut() {
            record.side_offset += side_base;
        }
        side_bytes.extend_from_slice(&encoded.side.bytes);
        let padded = (encoded.side.bytes.len() + 3) & !3;
        side_bytes.resize(side_bytes.len() + (padded - encoded.side.bytes.len()), 0);
        side_base = side_bytes.len() as u32;
    }
    if side_bytes.is_empty() {
        side_bytes.extend_from_slice(&[0; 4]);
    }
    let side = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("blockscope gpu state side"),
        contents: &side_bytes,
        usage: wgpu::BufferUsages::STORAGE,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("blockscope gpu state table bind group"),
        layout: &context.state_table_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: records.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: range_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: side.as_entire_binding(),
            },
        ],
    });
    StateTableBuffers {
        bind_group,
        _records: records,
        _ranges: range_buffer,
        _side: side,
    }
}

/// Per-instance data that does not fit in [`InstanceRecord`]: one visibility
/// bit per model quad and four 2-bit AO levels per visible quad.
///
/// Entries are variable length, so the record stores a byte offset. The
/// shader decodes: `mask_bytes = ceil(state.count / 8)`, then
/// `ao_bytes = visible_count * 4`, where `visible_count` is the popcount of
/// the mask and the AO values are packed in model-quad order skipping
/// culled quads.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct InstanceSideTable {
    pub(super) bytes: Vec<u8>,
}

/// Which resident layout admission picked, with both candidate sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LayoutChoice {
    pub(super) state: bool,
    pub(super) arena_bytes: u64,
    pub(super) state_bytes: u64,
}

/// Encoded instances for one region plus their slice of the side table.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct EncodedInstances {
    pub(super) records: Vec<InstanceRecord>,
    pub(super) side: InstanceSideTable,
    /// Opaque/cutout quads that stay on the arena because their state is
    /// `arena_only`, their block is a fluid, or they are entity geometry.
    /// Each entry is `(page_index, quad_index)`.
    pub(super) arena_quads: Vec<(usize, u32)>,
}

/// Encode the instances of one region plus their slice of the side table.
///
/// `pages` are the region's pages and `page_offset` is the index of the
/// first in `mesh.pages`, so the arena list can name quads by page index.
/// A block whose state is `arena_only` keeps its quads on the arena; an
/// instanced block removes its range from the arena and becomes one
/// 16-byte record plus one side entry.
pub(super) fn encode_instances(
    table: &StateTable,
    pages: &[(usize, &MeshPage)],
    region_origin: [i32; 3],
) -> EncodedInstances {
    let mut encoded = EncodedInstances::default();
    let mut claimed: Vec<Vec<bool>> = pages
        .iter()
        .map(|(_, page)| vec![false; page.quads.len()])
        .collect();

    for ((_, page), page_claimed) in pages.iter().zip(claimed.iter_mut()) {
        for instance in &page.instances {
            let Some(range) = table.range(instance.state_id) else {
                continue;
            };
            if range.arena_only {
                continue;
            }
            let mut position = [0i16; 4];
            for axis in 0..3 {
                let blocks = i64::from(page.origin[axis]) + i64::from(instance.position[axis])
                    - i64::from(region_origin[axis]);
                position[axis] = i16::try_from(blocks * 16).unwrap_or(i16::MAX);
            }
            let side_offset = encoded.side.bytes.len() as u32;
            push_side_entry(
                &mut encoded.side,
                range.count,
                &instance.visible_quads,
                &instance.ao,
            );
            encoded.records.push(InstanceRecord {
                position,
                state_id: instance.state_id,
                side_offset,
            });
            let (start, end) = instance.quad_range;
            for is_claimed in page_claimed[start as usize..end as usize].iter_mut() {
                *is_claimed = true;
            }
        }
    }
    for ((page_index, _), page_claimed) in pages.iter().zip(claimed.iter()) {
        for (quad_index, is_claimed) in page_claimed.iter().enumerate() {
            if !is_claimed {
                encoded.arena_quads.push((*page_index, quad_index as u32));
            }
        }
    }
    // Group instances by state so the draw loop can submit one draw per
    // (region, state) and let the shader derive quad and block from
    // `instance_index`. Stable sort keeps the page order inside a group.
    encoded.records.sort_by_key(|record| record.state_id);
    encoded
}

fn push_side_entry(side: &mut InstanceSideTable, state_count: u8, visible: &[u8], ao: &[[u8; 4]]) {
    let mask_bytes = (state_count as usize).div_ceil(8);
    let start = side.bytes.len();
    side.bytes.resize(start + mask_bytes, 0);
    for &quad in visible {
        side.bytes[start + (quad / 8) as usize] |= 1 << (quad % 8);
    }
    for quad_ao in ao {
        let packed = quad_ao[0] | (quad_ao[1] << 2) | (quad_ao[2] << 4) | (quad_ao[3] << 6);
        side.bytes.push(packed);
    }
}

impl InstanceSideTable {
    /// Mask bit for `quad` of the entry at `offset`. CPU mirror of the
    /// shader decode for tests.
    pub(super) fn visible(&self, offset: u32, quad: u8) -> bool {
        let index = offset as usize + (quad / 8) as usize;
        self.bytes
            .get(index)
            .is_some_and(|byte| byte & (1 << (quad % 8)) != 0)
    }

    /// AO level 0..=3 for `corner` of the `visible_index`-th visible quad.
    pub(super) fn ao(
        &self,
        offset: u32,
        state_count: u8,
        visible_index: usize,
        corner: usize,
    ) -> u8 {
        let mask_bytes = (state_count as usize).div_ceil(8);
        let index = offset as usize + mask_bytes + visible_index;
        self.bytes
            .get(index)
            .map_or(3, |byte| (byte >> (corner * 2)) & 3)
    }
}

/// Bytes one region's encoded instances need on the GPU, excluding the
/// shared state table. Each record is expanded to one entry per (block,
/// visible quad) pair at upload time, so the byte count reflects that
/// expansion. The fallback arena for unclaimed quads is included because
/// the state layout uploads it alongside the instances.
pub(super) fn instance_layout_bytes(table: &StateTable, encoded: &EncodedInstances) -> u64 {
    (expanded_record_count(table, encoded) * std::mem::size_of::<InstanceRecord>()) as u64
        + encoded.side.bytes.len() as u64
        + fallback_bytes(encoded)
}

/// Full-record bytes for the quads no instance claims. Translucent quads
/// are skipped at upload, so they are skipped here too.
pub(super) fn fallback_bytes(encoded: &EncodedInstances) -> u64 {
    (encoded.arena_quads.len() * std::mem::size_of::<super::instance::GpuQuad>()) as u64
}

/// Records after the (block, visible quad) expansion the upload performs.
/// Only visible quads get a record, so this is the popcount of every
/// instance's mask.
pub(super) fn expanded_record_count(table: &StateTable, encoded: &EncodedInstances) -> usize {
    encoded
        .records
        .iter()
        .map(|record| {
            let count = table
                .range(record.state_id)
                .map_or(1, |range| u32::from(range.count).max(1));
            (0..count)
                .filter(|quad| encoded.side.visible(record.side_offset, *quad as u8))
                .count()
        })
        .sum()
}

/// Bytes the state layout needs on the GPU for these encoded instances,
/// including the shared table once.
pub(super) fn state_layout_bytes(table: &StateTable, encoded: &EncodedInstances) -> u64 {
    table.bytes() + instance_layout_bytes(table, encoded)
}

/// Choose the resident layout.
///
/// The state layout saves bytes but costs far more GPU time per vertex: on
/// the reference card it measured 37.7 ms against the arena's 4.1 ms on a
/// 2.3M-quad scene, a 9x gap that byte counts do not predict. So the arena
/// wins whenever it fits the working set, and the state layout is the
/// fallback that makes a scene renderable at all when the arena does not.
/// `arena_fits` is whether the arena's bytes fit the budget once targets
/// and the translucent buffer are accounted for. When the arena does not
/// fit, the state layout is used regardless of which is smaller: nothing
/// else can draw the scene, and the caller's budget check refuses if even
/// the state layout does not fit.
pub(super) fn choose_layout(arena_bytes: u64, state_bytes: u64, arena_fits: bool) -> LayoutChoice {
    LayoutChoice {
        state: !arena_fits,
        arena_bytes,
        state_bytes,
    }
}

#[cfg(test)]
mod tests;
