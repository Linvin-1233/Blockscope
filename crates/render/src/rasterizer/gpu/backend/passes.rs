use super::super::{frame, instance, state_table};
use super::*;

pub(in super::super) fn clear_color(background: crate::Background) -> wgpu::Color {
    // The color attachment holds premultiplied alpha, so a solid background is
    // scaled by its own alpha before clearing.
    match background {
        crate::Background::Transparent => wgpu::Color::TRANSPARENT,
        crate::Background::Solid(color) => {
            let alpha = f64::from(color.a) / 255.0;
            wgpu::Color {
                r: f64::from(color.r) / 255.0 * alpha,
                g: f64::from(color.g) / 255.0 * alpha,
                b: f64::from(color.b) / 255.0 * alpha,
                a: alpha,
            }
        }
    }
}

pub(in super::super) fn clear_targets(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    background: crate::Background,
) {
    let clear = clear_color(background);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu clear"),
    });
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("blockscope gpu clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(clear),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    queue.submit(Some(encoder.finish()));
}

/// Record every compact region draw into one encoder and submit once.
///
/// Compact regions share the atlas, camera, and face-shade bind groups. The
/// region origin bind group is rebound per region with a dynamic offset, and
/// the vertex buffer is rebound per region. Each visible face group is one
/// draw with its own pipeline. The fallback buffer, when present, is drawn
/// once after the regions through the full-record instance pipeline.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn draw_compact_regions(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    atlas_bind_group: &wgpu::BindGroup,
    camera_bind_group: &wgpu::BindGroup,
    region_uniforms: &frame::RegionUniforms,
    face_shade_bind_group: &wgpu::BindGroup,
    regions: &[frame::ResidentRegion],
    draws: &[(usize, Vec<CompactRange>)],
    compact_pipelines: &[wgpu::RenderPipeline],
    instance_pipeline: &wgpu::RenderPipeline,
    fallback: Option<&frame::FallbackBatch>,
    forward: [f64; 3],
    timer: Option<&FrameTimer>,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu compact region draw"),
    });
    {
        let timestamp_writes = timer.map(|timer| {
            timer.timestamp_writes(Some(TIMESTAMP_OPAQUE_BEGIN), Some(TIMESTAMP_OPAQUE_END))
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu compact regions"),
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
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, atlas_bind_group, &[]);
        pass.set_bind_group(1, camera_bind_group, &[]);
        pass.set_bind_group(3, face_shade_bind_group, &[]);
        for (index, ranges) in draws {
            let region = &regions[*index];
            let offset = *index as u32 * region_uniforms.stride;
            pass.set_bind_group(2, &region_uniforms.bind_group, &[offset]);
            pass.set_vertex_buffer(0, region.compact.slice(..));
            for range in ranges {
                pass.set_pipeline(&compact_pipelines[range.group]);
                pass.draw(0..6, range.first..range.first.saturating_add(range.count));
            }
        }
        if let Some(fallback) = fallback {
            pass.set_pipeline(instance_pipeline);
            pass.set_vertex_buffer(0, fallback.buffer.slice(..));
            for (group, &(first, count)) in fallback.ranges.iter().enumerate() {
                if count == 0 || !instance::face_visible(group, forward) {
                    continue;
                }
                pass.draw(0..6, first..first.saturating_add(count));
            }
        }
    }
    queue.submit(Some(encoder.finish()));
}

/// Record every translucent compact region draw into the WBOIT accumulate
/// and reveal targets and submit once.
///
/// Same loop as [`draw_compact_regions`]: atlas, camera, and face-shade bind
/// groups are shared, the region origin is rebound per region with a dynamic
/// offset, and each visible face group is one draw through its compact WBOIT
/// pipeline. The translucent fallback buffer, when present, is drawn after
/// the regions through the full-record WBOIT pipeline. Depth is tested but
/// not written, so opaque geometry occludes translucent quads and translucent
/// quads never occlude each other.
///
/// Draw resident pages out of one shared arena in a single render pass.
///
/// The arena is bound once. Each page is addressed through its region
/// uniform slot (dynamic offset) and each visible face group is one draw
/// with its own pipeline; `CompactRange::first` is already absolute in the
/// arena so no vertex buffer is rebound between pages. Returns the number
/// of `set_vertex_buffer` calls recorded, which is always 1.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn draw_compact_pages(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    atlas_bind_group: &wgpu::BindGroup,
    camera_bind_group: &wgpu::BindGroup,
    region_uniforms: &frame::RegionUniforms,
    face_shade_bind_group: &wgpu::BindGroup,
    arena: &wgpu::Buffer,
    draws: &[(usize, Vec<CompactRange>)],
    compact_pipelines: &[wgpu::RenderPipeline],
) -> u64 {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu compact page draw"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu compact pages"),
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
        pass.set_bind_group(0, atlas_bind_group, &[]);
        pass.set_bind_group(1, camera_bind_group, &[]);
        pass.set_bind_group(3, face_shade_bind_group, &[]);
        pass.set_vertex_buffer(0, arena.slice(..));
        for (slot, ranges) in draws {
            let offset = *slot as u32 * region_uniforms.stride;
            pass.set_bind_group(2, &region_uniforms.bind_group, &[offset]);
            for range in ranges {
                pass.set_pipeline(&compact_pipelines[range.group]);
                pass.draw(0..6, range.first..range.first.saturating_add(range.count));
            }
        }
    }
    queue.submit(Some(encoder.finish()));
    1
}

/// Record every translucent compact region draw into the WBOIT accumulate
/// and reveal targets and submit once.
///
/// Same loop as [`draw_compact_regions`]: atlas, camera, and face-shade bind
/// groups are shared, the region origin is rebound per region with a dynamic
/// offset, and each visible face group is one draw through its compact WBOIT
/// pipeline. The translucent fallback buffer, when present, is drawn after
/// the regions through the full-record WBOIT pipeline. Depth is tested but
/// not written, so opaque geometry occludes translucent quads and translucent
/// quads never occlude each other.
///
/// The pass carries no timestamp writes: the caller brackets the translucent
/// span, including the composite, with marker passes.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn draw_compact_regions_wboit(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    accum: &wgpu::TextureView,
    reveal: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    atlas_bind_group: &wgpu::BindGroup,
    camera_bind_group: &wgpu::BindGroup,
    region_uniforms: &frame::RegionUniforms,
    face_shade_bind_group: &wgpu::BindGroup,
    regions: &[frame::TranslucentRegion],
    draws: &[(usize, Vec<CompactRange>)],
    compact_wboit_pipelines: &[wgpu::RenderPipeline],
    instance_wboit_pipeline: &wgpu::RenderPipeline,
    fallback: Option<&frame::FallbackBatch>,
    forward: [f64; 3],
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu compact wboit draw"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu compact wboit"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: accum,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(wgpu::RenderPassColorAttachment {
                    view: reveal,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                }),
            ],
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
        pass.set_bind_group(0, atlas_bind_group, &[]);
        pass.set_bind_group(1, camera_bind_group, &[]);
        pass.set_bind_group(3, face_shade_bind_group, &[]);
        for (index, ranges) in draws {
            let offset = *index as u32 * region_uniforms.stride;
            pass.set_bind_group(2, &region_uniforms.bind_group, &[offset]);
            pass.set_vertex_buffer(0, regions[*index].buffer.slice(..));
            for range in ranges {
                pass.set_pipeline(&compact_wboit_pipelines[range.group]);
                pass.draw(0..6, range.first..range.first.saturating_add(range.count));
            }
        }
        if let Some(fallback) = fallback {
            pass.set_pipeline(instance_wboit_pipeline);
            pass.set_vertex_buffer(0, fallback.buffer.slice(..));
            for (group, &(first, count)) in fallback.ranges.iter().enumerate() {
                if count == 0 || !instance::face_visible(group, forward) {
                    continue;
                }
                pass.draw(0..6, first..first.saturating_add(count));
            }
        }
    }
    queue.submit(Some(encoder.finish()));
}

/// One consecutive run of instances sharing a state inside a region.
#[derive(Debug, Clone, Copy)]
pub(in super::super) struct StateRun {
    pub(in super::super) first: u32,
    pub(in super::super) count: u32,
    pub(in super::super) quads: u32,
}

/// Record every state-instanced region draw into one encoder and submit once.
///
/// Instances are sorted by state inside each region. Each run becomes one
/// draw of `instances * quads_per_state` invocations; the shader recovers
/// the block and the quad from `instance_index` and rejects quads outside
/// the pipeline's face group. The arena fallback for unclaimed quads is
/// drawn once after the regions, exactly as in the compact path.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn draw_instanced_regions(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    atlas_bind_group: &wgpu::BindGroup,
    camera_bind_group: &wgpu::BindGroup,
    region_bind_group: &wgpu::BindGroup,
    region_stride: u32,
    face_shade_bind_group: &wgpu::BindGroup,
    state_bind_group: &wgpu::BindGroup,
    regions: &[frame::StateRegion],
    draws: &[(usize, Vec<StateRun>)],
    instanced_pipelines: &[wgpu::RenderPipeline],
    instance_pipeline: &wgpu::RenderPipeline,
    fallback: Option<&frame::FallbackBatch>,
    forward: [f64; 3],
    timer: Option<&FrameTimer>,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu instanced region draw"),
    });
    {
        let timestamp_writes = timer.map(|timer| {
            timer.timestamp_writes(Some(TIMESTAMP_OPAQUE_BEGIN), Some(TIMESTAMP_OPAQUE_END))
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu instanced regions"),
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
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, atlas_bind_group, &[]);
        pass.set_bind_group(1, camera_bind_group, &[]);
        pass.set_bind_group(3, face_shade_bind_group, &[]);
        pass.set_bind_group(4, state_bind_group, &[]);
        for (index, runs) in draws {
            let region = &regions[*index];
            let offset = *index as u32 * region_stride;
            pass.set_bind_group(2, region_bind_group, &[offset]);
            pass.set_vertex_buffer(0, region.instances.slice(..));
            for run in runs {
                // The vertex buffer is sliced to the run so `instance_index`
                // starts at zero and the shader derives block and quad from
                // it directly. Every pipeline is submitted for the run; the
                // shader drops quads whose face group differs.
                let start = u64::from(run.first)
                    * std::mem::size_of::<state_table::InstanceRecord>() as u64;
                pass.set_vertex_buffer(0, region.instances.slice(start..));
                let total = run.count * run.quads;
                for pipeline in instanced_pipelines {
                    pass.set_pipeline(pipeline);
                    pass.draw(0..6, 0..total);
                }
            }
        }
        if let Some(fallback) = fallback {
            pass.set_pipeline(instance_pipeline);
            pass.set_vertex_buffer(0, fallback.buffer.slice(..));
            for (group, &(first, count)) in fallback.ranges.iter().enumerate() {
                if count == 0 || !instance::face_visible(group, forward) {
                    continue;
                }
                pass.draw(0..6, first..first.saturating_add(count));
            }
        }
    }
    queue.submit(Some(encoder.finish()));
}

#[allow(clippy::too_many_arguments)]
pub(in super::super) fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
    buffer: &wgpu::Buffer,
    vertex_count: usize,
    translucent: bool,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu draw"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(if translucent {
                "blockscope gpu translucent"
            } else {
                "blockscope gpu opaque"
            }),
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
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..vertex_count as u32, 0..1);
    }
    queue.submit(Some(encoder.finish()));
}

pub(in super::super) fn clear_wboit_targets(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    accum: &wgpu::TextureView,
    reveal: &wgpu::TextureView,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu wboit clear"),
    });
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("blockscope gpu wboit clear"),
        color_attachments: &[
            Some(wgpu::RenderPassColorAttachment {
                view: accum,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            }),
            Some(wgpu::RenderPassColorAttachment {
                view: reveal,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            }),
        ],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    queue.submit(Some(encoder.finish()));
}

#[allow(clippy::too_many_arguments)]
pub(in super::super) fn draw_wboit(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    accum: &wgpu::TextureView,
    reveal: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
    buffer: &wgpu::Buffer,
    vertex_count: usize,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu wboit draw"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu wboit"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: accum,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(wgpu::RenderPassColorAttachment {
                    view: reveal,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                }),
            ],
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
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..vertex_count as u32, 0..1);
    }
    queue.submit(Some(encoder.finish()));
}

pub(in super::super) fn composite_wboit(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("blockscope gpu wboit composite"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blockscope gpu wboit composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
    queue.submit(Some(encoder.finish()));
}
