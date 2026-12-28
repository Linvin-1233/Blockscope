//! One immutable command buffer per complete page selection and visible face mask.
//! Keep the original page order even for opaque draws: equal depths use Less.

use super::super::{backend, compact, residency_wboit};
use super::{PageResidencySession, drawing::LayerDraws};
use wgpu::util::DrawIndexedIndirectArgs;

pub(in super::super) struct ResidentPipelines {
    origins: wgpu::BindGroupLayout,
    opaque: wgpu::RenderPipeline,
    glass: Option<wgpu::RenderPipeline>,
}

impl ResidentPipelines {
    fn get(context: &backend::GpuContext) -> &Self {
        context.resident_pipelines.get_or_init(|| {
            let device = &context.device;
            let origins = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("resident origin table"),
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
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("resident compact draws"),
                bind_group_layouts: &[
                    Some(&context.bind_group_layout),
                    Some(&context.camera_layout),
                    Some(&origins),
                    Some(&context.face_shade_layout),
                ],
                immediate_size: 0,
            });
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("resident compact draws"),
                source: wgpu::ShaderSource::Wgsl(
                    concat!(
                        include_str!("../shaders/compact.wgsl"),
                        include_str!("../shaders/compact_indirect.wgsl"),
                        include_str!("../shaders/atlas.wgsl"),
                        include_str!("../shaders/opaque.wgsl")
                    )
                    .into(),
                ),
            });
            let inputs = [compact::layout()];
            let opaque = backend::create_pipeline(
                device,
                &layout,
                &shader,
                "resident compact opaque",
                None,
                true,
                &inputs,
            );
            let glass = context
                .wboit_supported
                .then(|| backend::create_wboit_pipeline(device, &layout, &shader, &inputs, &[]));
            Self {
                origins,
                opaque,
                glass,
            }
        })
    }

    // Low three bits carry the corner index. The remaining bits address the
    // page's vec4 in the padded origin buffer, not its logical page number.
    pub(super) fn base_vertex(origin_offset: u32) -> i32 {
        ((origin_offset / compact::REGION_UNIFORM_SIZE as u32) << 3) as i32
    }

    pub(super) fn origin_group(
        context: &backend::GpuContext,
        buffer: &wgpu::Buffer,
    ) -> Option<wgpu::BindGroup> {
        let device = &context.device;
        if !device
            .features()
            .contains(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT)
            || buffer.size()
                > device
                    .limits()
                    .max_storage_buffer_binding_size
                    .min(u32::MAX as u64)
        {
            return None;
        }
        Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("page origins"),
            layout: &Self::get(context).origins,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        }))
    }

    pub(super) fn bind(
        pass: &mut wgpu::RenderPass<'_>,
        context: &backend::GpuContext,
        origins: &wgpu::BindGroup,
        translucent: bool,
    ) {
        let pipelines = Self::get(context);
        pass.set_pipeline(if translucent {
            pipelines.glass.as_ref().expect("WBOIT supported")
        } else {
            &pipelines.opaque
        });
        pass.set_bind_group(2, origins, &[]);
    }
}

const ARG_BYTES: u64 = size_of::<DrawIndexedIndirectArgs>() as u64;

struct Batch {
    offset: u64,
    compact_count: u32,
    // Only adjacent draws using the same dictionary can share a command.
    fallback_runs: Vec<(Option<u8>, u32)>,
}

impl LayerDraws {
    fn command_count(&self) -> u64 {
        (self
            .compact
            .iter()
            .map(|(_, ranges)| ranges.len())
            .sum::<usize>()
            + self.fallback.len()) as u64
    }

    fn encode(
        &self,
        offset: u64,
        origin_stride: u32,
        mut write: impl FnMut(DrawIndexedIndirectArgs),
    ) -> Batch {
        let mut compact_count = 0;
        for (slot, ranges) in &self.compact {
            for range in ranges {
                write(DrawIndexedIndirectArgs {
                    index_count: 6,
                    instance_count: range.count,
                    first_index: 0,
                    base_vertex: ResidentPipelines::base_vertex(*slot as u32 * origin_stride),
                    first_instance: range.first,
                });
                compact_count += 1;
            }
        }
        let mut fallback_runs = Vec::new();
        for run in self.fallback.chunk_by(|a, b| a.bank == b.bank) {
            fallback_runs.push((run[0].bank, run.len() as u32));
            for range in run {
                write(DrawIndexedIndirectArgs {
                    index_count: 6,
                    instance_count: range.count,
                    first_index: 0,
                    base_vertex: 0,
                    first_instance: range.first,
                });
            }
        }
        Batch {
            offset,
            compact_count,
            fallback_runs,
        }
    }
}

pub(super) struct Commands {
    buffer: wgpu::Buffer,
    origins: wgpu::BindGroup,
    opaque: Batch,
    glass: Batch,
}

impl Commands {
    pub(super) fn new(
        session: &PageResidencySession<'_>,
        opaque: &LayerDraws,
        glass: &LayerDraws,
    ) -> Option<Self> {
        let context = &session.context;
        let device = &context.device;
        let opaque_bytes = opaque.command_count() * ARG_BYTES;
        let size = opaque_bytes + glass.command_count() * ARG_BYTES;
        let limits = device.limits();
        let uniforms = &session.region_uniforms;
        // Never displace a page to keep draw commands. Observe both the charged
        // page budget and the arena growth ceiling, including class padding.
        let reserved = session
            .retained
            .as_ref()
            .map_or(0, |cache| cache.buffer.size());
        if size == 0 || size > limits.max_buffer_size || size + reserved > session.spare_bytes() {
            return None;
        }
        let origins = ResidentPipelines::origin_group(context, &uniforms._buffer)?;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("resident draw commands"),
            size,
            usage: wgpu::BufferUsages::INDIRECT,
            mapped_at_creation: true,
        });
        let (opaque, glass) = {
            let mut view = buffer
                .slice(..)
                .get_mapped_range_mut()
                .expect("mapped at creation");
            let mut offset = 0;
            let mut write = |args: DrawIndexedIndirectArgs| {
                let end = offset + size_of::<DrawIndexedIndirectArgs>();
                view.slice(offset..end).copy_from_slice(args.as_bytes());
                offset = end;
            };
            (
                opaque.encode(0, uniforms.stride, &mut write),
                glass.encode(opaque_bytes, uniforms.stride, write),
            )
        };
        buffer.unmap();
        Some(Self {
            buffer,
            origins,
            opaque,
            glass,
        })
    }

    pub(super) fn draw(
        &self,
        session: &PageResidencySession<'_>,
        atlas: &wgpu::BindGroup,
        translucent: bool,
    ) {
        let (batch, compact, fallback) = if translucent {
            let arenas = session.translucent_arenas.as_ref().expect("resident glass");
            (
                &self.glass,
                arenas.compact.buffer(),
                arenas.fallback.buffer(),
            )
        } else {
            (
                &self.opaque,
                session.compact_arena.buffer(),
                session.fallback_arena.buffer(),
            )
        };
        let context = &session.context;
        residency_wboit::with_pass(
            context,
            &session.targets,
            atlas,
            &session.camera_bind_group,
            translucent,
            |pass| {
                let mut offset = batch.offset;
                pass.set_index_buffer(session.quad_indices.slice(..), wgpu::IndexFormat::Uint16);
                if batch.compact_count != 0 {
                    ResidentPipelines::bind(pass, context, &self.origins, translucent);
                    pass.set_bind_group(3, &session.face_shade_bind_group, &[]);
                    pass.set_vertex_buffer(0, compact.slice(..));
                    pass.multi_draw_indexed_indirect(&self.buffer, offset, batch.compact_count);
                    offset += u64::from(batch.compact_count) * ARG_BYTES;
                }
                if !batch.fallback_runs.is_empty() {
                    let table = session
                        .stream
                        .as_ref()
                        .and_then(|stream| stream.table.as_ref());
                    pass.set_vertex_buffer(0, fallback.slice(..));
                    for &(bank, count) in &batch.fallback_runs {
                        residency_wboit::set_fallback(pass, context, table, bank, translucent);
                        pass.multi_draw_indexed_indirect(&self.buffer, offset, count);
                        offset += u64::from(count) * ARG_BYTES;
                    }
                }
            },
        );
    }
}
