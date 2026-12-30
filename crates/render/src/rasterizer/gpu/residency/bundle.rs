use super::super::{backend, frame::RegionUniforms};

// Keep one command list, rather than retaining every camera or old arena.
// Require the same plan twice so loading/eviction does not repeatedly compile
// bundles that would be obsolete before the next frame.
#[derive(Default)]
pub(super) struct CompactBundle {
    draws: Vec<(usize, Vec<backend::CompactRange>)>,
    arena: Option<wgpu::Buffer>,
    origins: Option<wgpu::BindGroup>,
    atlas: Option<wgpu::BindGroup>,
    bundle: Option<wgpu::RenderBundle>,
}

impl CompactBundle {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        context: &backend::GpuContext,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        atlas: &wgpu::BindGroup,
        camera: &wgpu::BindGroup,
        origins: &RegionUniforms,
        shades: &wgpu::BindGroup,
        arena: &wgpu::Buffer,
        draws: &[(usize, Vec<backend::CompactRange>)],
    ) -> bool {
        if self.draws != draws
            || self.arena.as_ref() != Some(arena)
            || self.origins.as_ref() != Some(&origins.bind_group)
            || self.atlas.as_ref() != Some(atlas)
        {
            self.clear();
            self.draws = draws.to_vec();
            self.arena = Some(arena.clone());
            self.origins = Some(origins.bind_group.clone());
            self.atlas = Some(atlas.clone());
            return false;
        }
        let device = &context.device;
        let bundle = self.bundle.get_or_insert_with(|| {
            let mut encoder =
                device.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                    label: Some("resident compact page commands"),
                    color_formats: &[Some(backend::COLOR_FORMAT)],
                    depth_stencil: Some(wgpu::RenderBundleDepthStencil {
                        format: backend::DEPTH_FORMAT,
                        depth_read_only: false,
                        stencil_read_only: true,
                    }),
                    sample_count: 1,
                    multiview: None,
                });
            encoder.set_bind_group(0, atlas, &[]);
            encoder.set_bind_group(1, camera, &[]);
            encoder.set_bind_group(3, shades, &[]);
            encoder.set_vertex_buffer(0, arena.slice(..));
            for (slot, ranges) in draws {
                encoder.set_bind_group(2, &origins.bind_group, &[*slot as u32 * origins.stride]);
                for range in ranges {
                    encoder.set_pipeline(&context.mesh().compact_pipelines[range.group]);
                    encoder.draw(0..6, range.first..range.first + range.count);
                }
            }
            encoder.finish(&wgpu::RenderBundleDescriptor {
                label: Some("resident compact page commands"),
            })
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("resident compact bundle draw"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("resident compact bundle draw"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.execute_bundles(std::iter::once(&*bundle));
        }
        context.queue.submit(Some(encoder.finish()));
        true
    }
}
