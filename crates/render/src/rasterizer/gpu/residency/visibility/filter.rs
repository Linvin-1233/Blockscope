use super::super::super::residency_wboit;
use super::super::{PageResidencySession, ResidentPipelines, drawing::LayerDraws};
use super::{JOB_BYTES, SCRATCH, Visibility, bind, entry};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub(in super::super) struct Input {
    pub(in super::super) first: u32,
    pub(in super::super) count: u32,
    pub(in super::super) compact: bool,
    pub(in super::super) bank: Option<u8>,
    pub(in super::super) origin_offset: u32,
    pub(in super::super) origin: [f32; 3],
}

const COMPACT: u32 = u32::MAX;
const RECORDS: u32 = 2048;
pub(super) const MASK_BYTES: u32 = 2 * (RECORDS / 8);
const COMMAND: u64 = size_of::<wgpu::util::DrawIndexedIndirectArgs>() as u64;

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Task {
    first: u32,
    count: u32,
    output: u32,
    bank: u32,
    origin: [f32; 3],
    base: i32,
}

pub(in super::super) struct Batch<'a> {
    pub(in super::super) session: &'a PageResidencySession<'a>,
    pub(in super::super) atlas: &'a wgpu::BindGroup,
    pub(in super::super) origins: &'a wgpu::BindGroup,
    pub(in super::super) translucent: bool,
    pub(in super::super) limit: f32,
}

impl Batch<'_> {
    pub(in super::super) fn draw(
        &self,
        source: &wgpu::Buffer,
        inputs: impl Iterator<Item = Input>,
    ) -> wgpu::CommandEncoder {
        let mut tasks = Vec::new();
        let mut used = JOB_BYTES;
        for input in inputs {
            let (bank, stride, base) = if input.compact {
                (
                    COMPACT,
                    32,
                    ResidentPipelines::base_vertex(input.origin_offset),
                )
            } else {
                (
                    u32::from(input.bank.expect("indexed")) << 16,
                    24,
                    input.origin_offset as i32,
                )
            };
            let mut first = input.first;
            let mut remaining = input.count;
            while remaining != 0 {
                let count = remaining.min(RECORDS);
                used = used.next_multiple_of(stride);
                let bytes = u64::from(count) * stride;
                if used + bytes > SCRATCH
                    || (tasks.len() + 1) * size_of::<Task>() + 16 > JOB_BYTES as usize
                {
                    self.session
                        .context
                        .queue
                        .submit(Some(self.encode(source, &tasks).finish()));
                    tasks.clear();
                    used = JOB_BYTES.next_multiple_of(stride);
                }
                tasks.push(Task {
                    first,
                    count,
                    output: (used / stride) as u32,
                    bank,
                    origin: input.origin,
                    base,
                });
                used += bytes;
                first += count;
                remaining -= count;
            }
        }
        self.encode(source, &tasks)
    }

    fn encode(&self, source: &wgpu::Buffer, tasks: &[Task]) -> wgpu::CommandEncoder {
        let session = self.session;
        let v = session.visibility.as_ref().unwrap();
        let context = &session.context;
        let table = session.stream.as_ref().unwrap().table.as_ref().unwrap();
        let device = &context.device;
        let make_inputs = || {
            bind(
                device,
                &v.filter.get_bind_group_layout(0),
                &[
                    entry(0, &session.camera_buffer),
                    entry(1, &v.blocks),
                    entry(2, source),
                    entry(3, v.store.as_ref().map_or(&table.buffer, |s| &s.rows)),
                    entry(4, &v.jobs),
                    entry(5, &v.scratch),
                ],
            )
        };
        let temporary;
        let inputs = if let Some(store) = &v.store {
            store.filter_inputs.get_or_init(make_inputs)
        } else {
            temporary = make_inputs();
            &temporary
        };
        let queue = &context.queue;
        let header = [self.limit.to_bits(), u32::from(v.store.is_some()), 0, 0];
        let bytes = bytemuck::cast_slice(tasks);
        let size = wgpu::BufferSize::new(16 + bytes.len() as u64).unwrap();
        if let Some(mut staging) = queue.write_buffer_with(&v.jobs, 0, size) {
            staging
                .slice(..16)
                .copy_from_slice(bytemuck::cast_slice(&header));
            staging.slice(16..).copy_from_slice(bytes);
        } else {
            queue.write_buffer(&v.jobs, 0, bytemuck::cast_slice(&header));
            queue.write_buffer(&v.jobs, 16, bytes);
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&v.filter);
            pass.set_bind_group(0, inputs, &[]);
            pass.dispatch_workgroups(tasks.len() as u32, 1, 1);
        }
        residency_wboit::encode_pass(
            &mut encoder,
            &session.targets,
            self.atlas,
            &session.camera_bind_group,
            self.translucent,
            |pass| {
                pass.set_index_buffer(session.quad_indices.slice(..), wgpu::IndexFormat::Uint16);
                pass.set_vertex_buffer(0, v.scratch.slice(..));
                let mut offset = 0;
                for run in tasks.chunk_by(|a, b| a.bank == b.bank) {
                    if run[0].bank == COMPACT {
                        ResidentPipelines::bind(pass, context, self.origins, self.translucent);
                        pass.set_bind_group(3, &session.face_shade_bind_group, &[]);
                    } else {
                        let bank = (run[0].bank >> 16) as u8;
                        residency_wboit::set_fallback(
                            pass,
                            context,
                            Some(table),
                            Some(bank),
                            self.translucent,
                        );
                    }
                    pass.multi_draw_indexed_indirect(&v.scratch, offset, run.len() as u32);
                    offset += run.len() as u64 * COMMAND;
                }
            },
        );
        encoder
    }
}

impl Visibility {
    pub(in super::super) fn resident(
        &self,
        session: &PageResidencySession<'_>,
        atlas: &wgpu::BindGroup,
        layer: &LayerDraws,
        translucent: bool,
    ) {
        if self.store.is_some() {
            layer.shared.submit(
                session,
                atlas,
                translucent,
                if translucent { 1. } else { 0. },
                None,
            );
            return;
        }
        let uniforms = &session.region_uniforms;
        let origins = ResidentPipelines::origin_group(&session.context, &uniforms._buffer).unwrap();
        let batch = Batch {
            session,
            atlas,
            origins: &origins,
            translucent,
            limit: if translucent { 1.0 } else { 0.0 },
        };
        let (compact, fallback) = if translucent {
            let arenas = session.translucent_arenas.as_ref().unwrap();
            (arenas.compact.buffer(), arenas.fallback.buffer())
        } else {
            (
                session.compact_arena.buffer(),
                session.fallback_arena.buffer(),
            )
        };
        if !layer.compact.is_empty() {
            let encoder = batch.draw(
                compact,
                layer.compact.iter().flat_map(|(slot, ranges)| {
                    let [x, y, z, _] = session.region_origins[*slot];
                    ranges.iter().map(move |r| Input {
                        first: r.first,
                        count: r.count,
                        compact: true,
                        bank: None,
                        origin_offset: *slot as u32 * uniforms.stride,
                        origin: [x, y, z],
                    })
                }),
            );
            session.context.queue.submit(Some(encoder.finish()));
        }
        if !layer.fallback.is_empty() {
            let encoder = batch.draw(
                fallback,
                layer.fallback.iter().map(|r| Input {
                    first: r.first,
                    count: r.count,
                    compact: false,
                    bank: r.bank,
                    origin_offset: 0,
                    origin: [0.; 3],
                }),
            );
            session.context.queue.submit(Some(encoder.finish()));
        }
    }
}
