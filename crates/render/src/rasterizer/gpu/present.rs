use super::PageResidencySession;
use super::backend;
use crate::{RenderError, RenderOptions, RenderStatistics};
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;

/// Presents one residency session on an opaque black window without CPU readback.
/// Created with [`PageResidencySession::create_presenter`]; the window target's
/// lifetime is retained by wgpu. Offline capture remains a separate operation.
pub struct GpuPresenter<'window> {
    context: Arc<backend::GpuContext>,
    surface: wgpu::Surface<'window>,
    config: wgpu::SurfaceConfiguration,
    source: wgpu::Texture,
    source_view: wgpu::TextureView,
    factor: u32,
    blit: Blit,
    suspended: bool,
    reconfigure: bool,
    timings: PresentationTimings,
}

/// CPU wall time for the last presented frame, in microseconds. Acquisition can
/// wait for presentation capacity; submission may include streaming backpressure.
/// These are not GPU timestamps or physical input-to-display measurements.
#[derive(Debug, Default, Clone, Copy)]
pub struct PresentationTimings {
    pub acquire_us: u64,
    pub render_submit_us: u64,
    pub present_us: u64,
}

impl PageResidencySession<'_> {
    /// Create a surface sharing this session's adapter/device. An incompatible
    /// window returns `BackendUnavailable` instead of falling back to readback.
    pub fn create_presenter<'window>(
        &self,
        target: impl Into<wgpu::SurfaceTarget<'window>>,
        width: u32,
        height: u32,
    ) -> Result<GpuPresenter<'window>, RenderError> {
        GpuPresenter::new(
            &self.context,
            self.frame_texture(),
            self.base_options.supersample,
            target,
            width,
            height,
        )
    }
}

impl<'window> GpuPresenter<'window> {
    pub(super) fn new(
        context: &Arc<backend::GpuContext>,
        source: &wgpu::Texture,
        factor: u32,
        target: impl Into<wgpu::SurfaceTarget<'window>>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let surface = context
            .instance
            .create_surface(target)
            .map_err(|e| RenderError::unavailable(format!("cannot create GPU surface: {e}")))?;
        let caps = surface.get_capabilities(&context.adapter);
        let mut config = surface
            .get_default_config(&context.adapter, width.max(1), height.max(1))
            .ok_or_else(|| {
                RenderError::unavailable("window is incompatible with the renderer adapter")
            })?;
        config.format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.has_srgb_suffix())
            .unwrap_or(config.format);
        config.present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
            wgpu::PresentMode::Mailbox
        } else {
            wgpu::PresentMode::Fifo
        };
        // Metal reserves one drawable for scanout. With only two, acquiring
        // before the synchronous ray pass also waits for the previous flip.
        config.desired_maximum_frame_latency = match context.adapter.get_info().backend {
            wgpu::Backend::Metal => 2,
            _ => 1,
        };
        config.alpha_mode = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
            wgpu::CompositeAlphaMode::Opaque
        } else {
            *caps
                .alpha_modes
                .first()
                .ok_or_else(|| RenderError::unavailable("surface has no alpha modes"))?
        };
        let source = source.clone();
        let source_view = source.create_view(&Default::default());
        let blit = Blit::new(
            &context.device,
            &source_view,
            [config.width, config.height],
            factor,
            config.format,
        );
        let mut presenter = GpuPresenter {
            context: Arc::clone(context),
            surface,
            config,
            source,
            source_view,
            factor,
            blit,
            suspended: true,
            reconfigure: false,
            timings: Default::default(),
        };
        presenter.resize(width, height)?;
        Ok(presenter)
    }
}

impl GpuPresenter<'_> {
    pub(super) fn replace_source(
        &mut self,
        old: &wgpu::Texture,
        new: &wgpu::Texture,
    ) -> Result<(), RenderError> {
        if self.source != *old {
            return Err(RenderError::invalid(
                "presenter belongs to another residency session",
            ));
        }
        self.source = new.clone();
        self.source_view = new.create_view(&Default::default());
        self.blit.bind_group = Blit::bind(
            &self.context.device,
            &self.blit.pipeline.get_bind_group_layout(0),
            &self.source_view,
            [self.config.width, self.config.height],
            self.factor,
            self.config.format,
        );
        Ok(())
    }

    /// Pace redraws with the display instead of replacing queued frames in Mailbox mode.
    pub fn use_fifo(&mut self) {
        if self.config.present_mode != wgpu::PresentMode::Fifo {
            self.config.present_mode = wgpu::PresentMode::Fifo;
            self.reconfigure = true;
        }
    }

    pub fn timings(&self) -> PresentationTimings {
        self.timings
    }

    /// Configure physical window dimensions. Zero suspends presentation.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        let limit = self.context.device.limits().max_texture_dimension_2d;
        if width > limit || height > limit {
            return Err(RenderError::invalid(
                "window dimensions exceed the GPU texture limit",
            ));
        }
        self.suspended = width == 0 || height == 0;
        if self.suspended {
            return Ok(());
        }
        if [self.config.width, self.config.height] != [width, height] {
            self.config.width = width;
            self.config.height = height;
            self.blit = Blit::new(
                &self.context.device,
                &self.source_view,
                [width, height],
                self.factor,
                self.config.format,
            );
        }
        self.surface.configure(&self.context.device, &self.config);
        self.reconfigure = false;
        Ok(())
    }

    /// Acquire before rendering to bound queued work. `None` means retry on a
    /// later redraw (timeout, occlusion, suspension or surface reconfiguration).
    /// A lost surface returns `BackendUnavailable`; recreate this presenter.
    pub fn present_frame(
        &mut self,
        session: &mut PageResidencySession<'_>,
        options: &RenderOptions,
    ) -> Result<Option<RenderStatistics>, RenderError> {
        let source = session.frame_texture().clone();
        self.present_with(&source, || session.render_frame_no_readback(options))
    }

    pub(super) fn present_with(
        &mut self,
        source: &wgpu::Texture,
        draw: impl FnOnce() -> Result<RenderStatistics, RenderError>,
    ) -> Result<Option<RenderStatistics>, RenderError> {
        if self.source != *source {
            return Err(RenderError::invalid(
                "presenter belongs to another residency session",
            ));
        }
        if self.suspended {
            return Ok(None);
        }
        if self.reconfigure {
            self.resize(self.config.width, self.config.height)?;
        }
        let acquire_started = Instant::now();
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                self.reconfigure = true;
                frame
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.reconfigure = true;
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                return Err(RenderError::unavailable(
                    "GPU surface lost; recreate presenter",
                ));
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(RenderError::gpu(
                    "GPU surface acquisition failed validation",
                ));
            }
        };
        let acquire_us = acquire_started.elapsed().as_micros() as u64;
        let render_started = Instant::now();
        let statistics = draw()?;
        let render_submit_us = render_started.elapsed().as_micros() as u64;
        let present_started = Instant::now();
        self.blit.draw(
            &self.context,
            &frame.texture.create_view(&Default::default()),
        );
        self.context.queue.present(frame);
        self.timings = PresentationTimings {
            acquire_us,
            render_submit_us,
            present_us: present_started.elapsed().as_micros() as u64,
        };
        if let Some(message) = backend::take_error(&self.context.errors) {
            return Err(RenderError::gpu(format!(
                "GPU presentation failed: {message}"
            )));
        }
        Ok(Some(statistics))
    }
}

struct Blit {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
}

impl Blit {
    fn new(
        device: &wgpu::Device,
        source: &wgpu::TextureView,
        size: [u32; 2],
        factor: u32,
        format: wgpu::TextureFormat,
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("presentation layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(16),
                    },
                    count: None,
                },
            ],
        });
        let bind_group = Self::bind(device, &layout, source, size, factor, format);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("presentation pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("presentation shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/present.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("presentation pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            multiview_mask: None,
            cache: None,
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
        });
        Self {
            pipeline,
            bind_group,
        }
    }

    fn bind(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        source: &wgpu::TextureView,
        size: [u32; 2],
        factor: u32,
        format: wgpu::TextureFormat,
    ) -> wgpu::BindGroup {
        let parameters = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("presentation parameters"),
            contents: bytemuck::cast_slice(&[
                size[0],
                size[1],
                factor,
                u32::from(format.has_srgb_suffix()),
            ]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("presentation input"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: parameters.as_entire_binding(),
                },
            ],
        })
    }

    fn draw(&self, context: &backend::GpuContext, target: &wgpu::TextureView) {
        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("GPU presentation"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("GPU presentation"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        context.queue.submit(Some(encoder.finish()));
    }
}

#[cfg(test)]
mod tests {
    use super::super::GpuFailure;
    use super::*;

    #[test]
    fn gpu_presentation_resolves_premultiplied_pixels_without_changing_display_rgb() {
        let context = match backend::shared_context().map_err(GpuFailure::into_error) {
            Ok(context) => context,
            Err(error) if error.code == crate::RenderErrorCode::BackendUnavailable => {
                eprintln!("skipping GPU presentation: {error}");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let device = &context.device;
        let source = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("presentation test source"),
            size: wgpu::Extent3d {
                width: 4,
                height: 2,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let pixels: [u8; 32] = [
            128, 0, 0, 128, 128, 0, 0, 128, 0, 0, 255, 255, 0, 0, 255, 255, 0, 128, 0, 128, 0, 128,
            0, 128, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        context.queue.write_texture(
            source.as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(16),
                rows_per_image: Some(2),
            },
            source.size(),
        );
        for format in [
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        ] {
            // Two supersampled pixels, scaled to four physical window pixels.
            let target = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("presentation test target"),
                size: wgpu::Extent3d {
                    width: 4,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let blit = Blit::new(
                device,
                &source.create_view(&Default::default()),
                [4, 1],
                2,
                format,
            );
            blit.draw(&context, &target.create_view(&Default::default()));
            let buffer = backend::create_readback_buffer(device, 256);
            let result = backend::read_back(
                device,
                &context.queue,
                &target,
                &buffer,
                4,
                1,
                256,
                |data| data[..16].to_vec(),
            )
            .map_err(GpuFailure::into_error)
            .unwrap();
            let expected = if matches!(
                format,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
            ) {
                [
                    0u8, 64, 64, 255, 0, 64, 64, 255, 128, 0, 0, 255, 128, 0, 0, 255,
                ]
            } else {
                [
                    64u8, 64, 0, 255, 64, 64, 0, 255, 0, 0, 128, 255, 0, 0, 128, 255,
                ]
            };
            for (actual, expected) in result.iter().zip(expected) {
                assert!(actual.abs_diff(expected) <= 1, "{format:?}: {result:?}");
            }
        }
    }
}
