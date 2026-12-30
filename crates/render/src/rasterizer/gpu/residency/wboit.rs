use super::backend::{CompactRange, GpuContext};
use super::frame::RegionUniforms;
use super::indexed::Table;
use super::targets::RenderTargets;

pub(super) struct CompactDraws<'a> {
    pub(super) origins: &'a RegionUniforms,
    pub(super) shades: &'a wgpu::BindGroup,
    pub(super) buffer: &'a wgpu::Buffer,
    pub(super) draws: &'a [(usize, Vec<CompactRange>)],
}

pub(super) struct Range {
    pub(super) first: u32,
    pub(super) count: u32,
    pub(super) bank: Option<u8>,
}

/// One ordered fallback stream, possibly alternating native and dictionary
/// pages. Regrouping by pipeline would change depth ties and glass rounding.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    context: &GpuContext,
    targets: &RenderTargets,
    atlas: &wgpu::BindGroup,
    camera: &wgpu::BindGroup,
    compact: Option<CompactDraws<'_>>,
    full: &wgpu::Buffer,
    fallback: &[Range],
    table: Option<&Table>,
    translucent: bool,
) {
    with_pass(context, targets, atlas, camera, translucent, |pass| {
        if let Some(CompactDraws {
            origins,
            shades,
            buffer,
            draws,
        }) = compact
            && !draws.is_empty()
        {
            pass.set_bind_group(3, shades, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            let pipelines = context
                .mesh()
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
            pass.set_vertex_buffer(0, full.slice(..));
            let mut active = None;
            for range in fallback {
                if active != Some(range.bank) {
                    set_fallback(pass, context, table, range.bank, translucent);
                    active = Some(range.bank);
                }
                pass.draw(0..6, range.first..range.first + range.count);
            }
        }
    });
}

pub(super) fn set_fallback(
    pass: &mut wgpu::RenderPass<'_>,
    context: &GpuContext,
    table: Option<&Table>,
    bank: Option<u8>,
    translucent: bool,
) {
    let (opaque, glass) = if let Some(bank) = bank {
        let table = table.expect("indexed page has a dictionary");
        pass.set_bind_group(2, &table.groups[bank as usize], &[]);
        (&table.opaque, &table.glass)
    } else {
        (
            &context.mesh().instance_pipeline,
            &context.mesh().instance_wboit_pipeline,
        )
    };
    pass.set_pipeline(if translucent {
        glass.as_ref().expect("WBOIT supported")
    } else {
        opaque
    });
}

pub(super) fn with_pass(
    context: &GpuContext,
    targets: &RenderTargets,
    atlas: &wgpu::BindGroup,
    camera: &wgpu::BindGroup,
    translucent: bool,
    draw: impl FnOnce(&mut wgpu::RenderPass<'_>),
) {
    let mut encoder = context
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("resident pages"),
        });
    encode_pass(&mut encoder, targets, atlas, camera, translucent, draw);
    context.queue.submit(Some(encoder.finish()));
}

pub(super) fn encode_pass(
    encoder: &mut wgpu::CommandEncoder,
    targets: &RenderTargets,
    atlas: &wgpu::BindGroup,
    camera: &wgpu::BindGroup,
    translucent: bool,
    draw: impl FnOnce(&mut wgpu::RenderPass<'_>),
) {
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
    let colors: &[_] = if translucent {
        let wboit = targets.wboit.as_ref().expect("WBOIT checked before upload");
        &[
            attachment(&wboit.accum_view),
            attachment(&wboit.reveal_view),
        ]
    } else {
        &[attachment(&targets.color_view)]
    };
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("resident pages"),
            color_attachments: colors,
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
        draw(&mut pass);
    }
}
