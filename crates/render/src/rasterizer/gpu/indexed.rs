//! RAM-backed pages share exact corner tuples. In particular a rotated model
//! may have thousands of placements but only sixteen translations along X.
//! Intern each axis independently, using float bits rather than quantization.
use super::{backend, instance::GpuQuad};

#[cfg(test)]
mod tests;

const ROWS: usize = 1 << 16;
type Row = [u32; 4];
const BANK_BYTES: u64 = (ROWS * size_of::<Row>()) as u64;

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(super) struct IndexedQuad {
    xyz_uv: [u16; 4],
    origin: u16,
    texture: u16,
    color: [u8; 4],
    shade: f32,
    pub(super) flags: u8,
    ao: u8,
    pad: [u8; 2],
}

pub(super) enum Fallback {
    Full(Vec<GpuQuad>),
    // A layer always addresses a single 16-bit dictionary bank.
    Indexed(Vec<IndexedQuad>, u8),
}

impl Fallback {
    pub(super) fn bank(&self) -> Option<u8> {
        match self {
            Self::Full(_) => None,
            Self::Indexed(_, bank) => Some(*bank),
        }
    }

    pub(super) fn len(&self) -> usize {
        match self {
            Self::Full(v) => v.len(),
            Self::Indexed(v, _) => v.len(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(super) fn stride(&self) -> usize {
        match self {
            Self::Full(_) => size_of::<GpuQuad>(),
            Self::Indexed(..) => size_of::<IndexedQuad>(),
        }
    }

    pub(super) fn capacity_bytes(&self) -> u64 {
        let count = match self {
            Self::Full(v) => v.capacity(),
            Self::Indexed(v, _) => v.capacity(),
        };
        (count * self.stride()) as u64
    }

    pub(super) fn data(&self) -> &[u8] {
        match self {
            Self::Full(v) => bytemuck::cast_slice(v),
            Self::Indexed(v, _) => bytemuck::cast_slice(v),
        }
    }

    pub(super) fn visit_positions(&self, rows: &[Row], mut visit: impl FnMut([[f32; 3]; 4])) {
        match self {
            Self::Full(v) => v.iter().for_each(|q| visit(q.positions)),
            Self::Indexed(v, bank) => {
                let rows = &rows[*bank as usize * ROWS..];
                for q in v {
                    visit(std::array::from_fn(|i| {
                        std::array::from_fn(|axis| f32::from_bits(rows[q.xyz_uv[axis] as usize][i]))
                    }));
                }
            }
        }
    }
}

// Fixed-size open addressing, never used for identity without a full row
// comparison. Excessive collisions or a full dictionary retain the entire
// original layer, including the order of its face groups.
#[derive(Default)]
pub(super) struct Encoder {
    slots: Vec<u32>,
    rows: Vec<Row>,
    bank: u8,
}

impl Encoder {
    #[inline]
    fn intern(&mut self, row: Row) -> Option<u16> {
        let [a, b, c, d] = row;
        let h =
            a.wrapping_mul(0x9e3779b1) ^ b.rotate_left(11) ^ c.rotate_right(5) ^ d.rotate_left(19);
        let h = (h ^ (h >> 16)).wrapping_mul(0x85ebca6b);
        let start = (h >> 15) as usize;
        let base = self.bank as usize * ROWS;
        for i in 0..64 {
            let slot = &mut self.slots[(start + i) & (2 * ROWS - 1)];
            if *slot == 0 {
                let index = u16::try_from(self.rows.len() - base).ok()?;
                self.rows.push(row);
                *slot = u32::from(index) + 1;
                return Some(index);
            }
            let index = (*slot - 1) as u16;
            if self.rows[base + index as usize] == row {
                return Some(index);
            }
        }
        None
    }

    fn encode(&mut self, records: &mut Fallback, second_bank: bool) {
        let Fallback::Full(full) = records else {
            return;
        };
        if full.is_empty() {
            return;
        }
        let mut packed = self.pack(full);
        if packed.is_none() && second_bank && self.bank == 0 && self.rows.len() == ROWS {
            // Previous pages can be live in either GPU arena. Never renumber
            // them; retry this entire layer using fresh 16-bit addresses.
            self.bank = 1;
            self.slots.fill(0);
            packed = self.pack(full);
        }
        if let Some(packed) = packed {
            *records = Fallback::Indexed(packed, self.bank);
        }
    }

    fn pack(&mut self, full: &[GpuQuad]) -> Option<Vec<IndexedQuad>> {
        let first = &full[0];
        if self.slots.is_empty() {
            self.slots.resize(2 * ROWS, 0);
        }
        let [x, y, z] = first.page_offset;
        let origin = self.intern([x.to_bits(), y.to_bits(), z.to_bits(), 0])?;
        let mut packed = Vec::with_capacity(full.len());
        for q in full.iter() {
            debug_assert_eq!(first.page_offset, q.page_offset);
            let mut xyz_uv = [0; 4];
            for (axis, id) in xyz_uv[..3].iter_mut().enumerate() {
                *id = self.intern(q.positions.map(|p| p[axis].to_bits()))?;
            }
            let texcoords = q
                .uvs
                .map(|[u, v]| u32::from(u as u16) | (u32::from(v as u16) << 16));
            xyz_uv[3] = self.intern(texcoords)?;
            let [a, b, c, d] = q.ao;
            if (a | b | c | d) > 3 {
                return None;
            }
            packed.push(IndexedQuad {
                xyz_uv,
                origin,
                texture: q.texture,
                color: q.color,
                shade: q.shade,
                flags: q.flags,
                ao: a | (b << 2) | (c << 4) | (d << 6),
                pad: [0; 2],
            });
        }
        Some(packed)
    }
}

const ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    0 => Uint16x4, 1 => Uint16x2, 2 => Unorm8x4, 3 => Float32, 4 => Uint8x2
];

pub(super) struct Table {
    encoder: Encoder,
    pub(super) buffer: wgpu::Buffer,
    pub(super) groups: Vec<wgpu::BindGroup>,
    pub(super) opaque: wgpu::RenderPipeline,
    pub(super) glass: Option<wgpu::RenderPipeline>,
}

impl Table {
    pub(super) fn bytes(&self) -> u64 {
        self.buffer.size()
    }

    pub(super) fn new(context: &backend::GpuContext, window: u64) -> Option<Self> {
        // Keep at least half the original window for staging. Small streams
        // use the original single bank or uncompressed records as before.
        let banks = (window / (2 * BANK_BYTES)).min(2);
        if banks == 0 {
            return None;
        }
        let device = &context.device;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shared quad components"),
            size: banks * BANK_BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shared quad components"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        // Binding a bank per run keeps the vertex format and the shader's
        // row addresses unchanged even after the first dictionary fills.
        let groups = (0..banks)
            .map(|bank| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("shared quad components"),
                    layout: &layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &buffer,
                            offset: bank * BANK_BYTES,
                            size: wgpu::BufferSize::new(BANK_BYTES),
                        }),
                    }],
                })
            })
            .collect();
        let pipeline = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("indexed quads"),
            bind_group_layouts: &[
                Some(&context.bind_group_layout),
                Some(&context.camera_layout),
                Some(&layout),
            ],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("indexed quads"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/indexed.wgsl"),
                    include_str!("shaders/instance_common.wgsl"),
                    include_str!("shaders/atlas.wgsl"),
                    include_str!("shaders/opaque.wgsl")
                )
                .into(),
            ),
        });
        let inputs = [wgpu::VertexBufferLayout {
            array_stride: size_of::<IndexedQuad>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &ATTRIBUTES,
        }];
        let opaque = backend::create_pipeline(
            device,
            &pipeline,
            &shader,
            "indexed opaque",
            None,
            true,
            &inputs,
        );
        let glass = context
            .wboit_supported
            .then(|| backend::create_wboit_pipeline(device, &pipeline, &shader, &inputs, &[]));
        Some(Self {
            encoder: Encoder::default(),
            buffer,
            groups,
            opaque,
            glass,
        })
    }

    pub(super) fn encode_page(
        &mut self,
        records: &mut super::residency_encode::PageRecords,
        queue: &wgpu::Queue,
    ) {
        let start = self.encoder.rows.len();
        let second_bank = self.groups.len() > 1;
        self.encoder
            .encode(&mut records.opaque.fallback, second_bank);
        self.encoder
            .encode(&mut records.translucent.fallback, second_bank);
        let added = &self.encoder.rows[start..];
        if !added.is_empty() {
            queue.write_buffer(
                &self.buffer,
                (start * size_of::<Row>()) as u64,
                bytemuck::cast_slice(added),
            );
        }
    }

    pub(super) fn finish(&mut self) {
        self.encoder.slots = Vec::new();
        if !super::block_visibility::enabled() {
            self.encoder.rows = Vec::new();
        }
    }

    pub(super) fn rows(&self) -> &[Row] {
        &self.encoder.rows
    }
}
