use super::backend::{CompactRange, GpuContext};
use super::frame::RegionUniforms;
use super::targets::RenderTargets;

#[allow(clippy::too_many_arguments)]
pub(super) fn accumulate(
    context: &GpuContext,
    targets: &RenderTargets,
    atlas: &wgpu::BindGroup,
    camera: &wgpu::BindGroup,
    origins: &RegionUniforms,
    shades: &wgpu::BindGroup,
    compact: &wgpu::Buffer,
    full: &wgpu::Buffer,
    draws: &[(usize, Vec<CompactRange>)],
    fallback: &[(u32, u32)],
) {
    let device = &context.device;
    let queue = &context.queue;
    let wboit = targets.wboit.as_ref().expect("WBOIT checked before upload");
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("resident translucent pages"),
    });
    {
        let attachment = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("resident WBOIT"),
            color_attachments: &[
                attachment(&wboit.accum_view),
                attachment(&wboit.reveal_view),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth_view,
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
        pass.set_bind_group(0, atlas, &[]);
        pass.set_bind_group(1, camera, &[]);
        if !draws.is_empty() {
            pass.set_bind_group(3, shades, &[]);
            pass.set_vertex_buffer(0, compact.slice(..));
            let pipelines = context
                .compact_wboit_pipelines
                .as_ref()
                .expect("WBOIT supported");
            for (slot, ranges) in draws {
                pass.set_bind_group(2, &origins.bind_group, &[*slot as u32 * origins.stride]);
                for range in ranges {
                    pass.set_pipeline(&pipelines[range.group]);
                    pass.draw(0..6, range.first..range.first + range.count);
                }
            }
        }
        if !fallback.is_empty() {
            pass.set_pipeline(
                context
                    .instance_wboit_pipeline
                    .as_ref()
                    .expect("WBOIT supported"),
            );
            pass.set_vertex_buffer(0, full.slice(..));
            for &(first, count) in fallback {
                pass.draw(0..6, first..first + count);
            }
        }
    }
    queue.submit(Some(encoder.finish()));
}
