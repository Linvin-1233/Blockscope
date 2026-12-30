//! Dense, fully prepared selections can prove occlusion before the first
//! depth band. This optional working set uses slack, never eviction credit.
use super::super::{indexed, instance};
use super::{PageResidencySession, backend, cells::Grid, ram::RamGeometry};
use crate::camera::GpuCamera;
use wgpu::util::DeviceExt;

mod filter;
mod store;
pub(super) use filter::{Batch, Input};
pub(super) use store::Draws;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Float;
const JOB_BYTES: u64 = 512 << 10;
const SCRATCH: u64 = 40 << 20;

pub(super) struct Visibility {
    pub(super) bytes: u64,
    store: Option<store::Store>,
    grid: Grid,
    limits: Vec<f32>,
    // Keep host indices, not references, across mutable page promotion.
    pub(super) ordered: Vec<(super::Footprint, usize)>,
    pub(super) candidate_bytes: u64,
    pub(super) resolved: u64,
    trace: wgpu::ComputePipeline,
    trace_inputs: wgpu::BindGroup,
    raster: wgpu::RenderPipeline,
    raster_inputs: wgpu::BindGroup,
    pages: wgpu::ComputePipeline,
    page_inputs: wgpu::BindGroup,
    reduce: wgpu::ComputePipeline,
    reduce_inputs: wgpu::BindGroup,
    blocks: wgpu::Buffer,
    cover: wgpu::TextureView,
    jobs: wgpu::Buffer,
    scratch: wgpu::Buffer,
    filter: wgpu::ComputePipeline,
    pub(super) submitted: Option<wgpu::SubmissionIndex>,
    last_forward: [f32; 3],
    pub(super) approaching: Option<usize>,
}

fn buffer(
    device: &wgpu::Device,
    label: &'static str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: usage | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    entries: &[wgpu::BindGroupEntry<'_>],
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("visibility inputs"),
        layout,
        entries,
    })
}

fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

fn compute(
    device: &wgpu::Device,
    source: &'static str,
    name: &'static str,
) -> wgpu::ComputePipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(name),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(name),
        layout: None,
        module: &module,
        entry_point: Some(name),
        compilation_options: Default::default(),
        cache: None,
    })
}

impl PageResidencySession<'_> {
    pub(super) fn store(&self) -> Option<&store::Store> {
        self.visibility.as_ref()?.store.as_ref()
    }

    pub(super) fn active_visibility(&self) -> Option<&Visibility> {
        self.visibility.as_ref().filter(|v| v.submitted.is_some())
    }
}

impl Visibility {
    pub(super) fn new(
        session: &PageResidencySession<'_>,
        ram: &RamGeometry,
        table: &indexed::Table,
    ) -> Result<Option<Self>, super::RenderError> {
        let Some(mut visibility) = Self::create(session, ram, table) else {
            return Ok(None);
        };
        let available = session.max_bytes - visibility.bytes;
        visibility.store = store::Store::new(session, ram, &visibility.grid, table, available)?;
        visibility.bytes += visibility.store.as_ref().map_or(0, |s| s.bytes);
        if session.stream.as_ref().is_some_and(|s| s.trace()) {
            eprintln!(
                "visibility: bytes={} pages={}",
                visibility.bytes,
                visibility.limits.len()
            );
        }
        Ok(Some(visibility))
    }

    fn create(
        session: &PageResidencySession<'_>,
        ram: &RamGeometry,
        table: &indexed::Table,
    ) -> Option<Self> {
        let context = &session.context;
        let device = &context.device;
        let limits = device.limits();
        let pixels = u64::from(session.width) * u64::from(session.height);
        let block_bytes =
            8 * u64::from(session.width.div_ceil(2)) * u64::from(session.height.div_ceil(2));
        let fixed = JOB_BYTES + SCRATCH + pixels * 8 + 32 + block_bytes;
        let allowance = (session.max_bytes / 7).checked_sub(fixed)?;
        if !device
            .features()
            .contains(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT)
            || !context
                .adapter
                .get_downlevel_capabilities()
                .flags
                .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
            || pixels * 8 + 16 > SCRATCH
            || limits.max_storage_buffer_binding_size < SCRATCH
            || limits.max_compute_invocations_per_workgroup < 256
            || limits.max_compute_workgroup_size_x < 256
            || limits.max_compute_workgroup_storage_size < filter::MASK_BYTES
            || limits.max_storage_buffers_per_shader_stage < 5
            || !context
                .adapter
                .get_texture_format_features(FORMAT)
                .allowed_usages
                .contains(
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                )
            || ram.bytes < session.max_bytes
            || !session.direct_geometry_upload
            || !session.draw_bundles_enabled
        {
            return None;
        }
        let mut grid = Grid::build(
            ram,
            &session.drawable,
            table.rows(),
            allowance.min(limits.max_storage_buffer_binding_size),
        )?;
        let pages = grid.size.into_iter().product::<u32>() as usize;
        let offset = instance::page_offset(grid.base, session.frame_origin);
        if offset.iter().any(|a| a.abs() > 512.) {
            return None;
        }
        let mut info = [0u32; 8];
        info[..3].copy_from_slice(&offset.map(f32::to_bits));
        info[4..7].copy_from_slice(&grid.size);
        info[7] = grid.bounds;
        if pages as u64 * 4 > session.readback_buffer.size() {
            return None;
        }
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("occlusion grid extent"),
            contents: bytemuck::cast_slice(&info),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let cells = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("occluder grid"),
            contents: bytemuck::cast_slice(&grid.data),
            usage: wgpu::BufferUsages::STORAGE,
        });
        grid.data = Vec::new();
        let jobs = buffer(
            device,
            "visibility jobs",
            JOB_BYTES,
            wgpu::BufferUsages::empty(),
        );
        let blocks = buffer(
            device,
            "occlusion blocks",
            block_bytes,
            wgpu::BufferUsages::empty(),
        );
        let scratch = buffer(
            device,
            "ordered visible records",
            SCRATCH,
            wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_SRC,
        );
        let cover = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("opaque coverage"),
            size: wgpu::Extent3d {
                width: session.width,
                height: session.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            texture_binding_view_dimension: None,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        if pollster::block_on(memory.pop()).is_some() {
            return None;
        }
        let source = include_str!("../shaders/residency_seed.wgsl");
        let trace = compute(device, source, "trace");
        let trace_inputs = bind(
            device,
            &trace.get_bind_group_layout(0),
            &[
                entry(0, &session.camera_buffer),
                entry(1, &params),
                entry(2, &cells),
                entry(3, &scratch),
            ],
        );
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("occluder raster"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let raster = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("occluder raster"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("project"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Uint32x2],
                })],
            },
            primitive: Default::default(),
            multisample: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: backend::DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("proof"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let raster_inputs = bind(
            device,
            &raster.get_bind_group_layout(0),
            &[
                entry(0, &session.camera_buffer),
                entry(1, &params),
                entry(4, &jobs),
            ],
        );
        let cover = cover.create_view(&Default::default());
        let reduce = compute(device, source, "reduce");
        let reduce_inputs = bind(
            device,
            &reduce.get_bind_group_layout(0),
            &[
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&cover),
                },
                entry(7, &blocks),
            ],
        );
        let page_pipeline = compute(device, source, "pages");
        let page_inputs = bind(
            device,
            &page_pipeline.get_bind_group_layout(0),
            &[
                entry(0, &session.camera_buffer),
                entry(1, &params),
                entry(2, &cells),
                entry(4, &jobs),
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&cover),
                },
                entry(6, &scratch),
                entry(7, &blocks),
            ],
        );
        let filter = compute(
            device,
            include_str!("../shaders/residency_filter.wgsl"),
            "filter_records",
        );
        Some(Self {
            grid,
            bytes: fixed + cells.size(),
            store: None,
            limits: vec![0.; pages],
            ordered: Vec::new(),
            candidate_bytes: 0,
            resolved: 0,
            trace,
            trace_inputs,
            raster,
            raster_inputs,
            cover,
            pages: page_pipeline,
            page_inputs,
            reduce,
            reduce_inputs,
            blocks,
            jobs,
            scratch,
            filter,
            submitted: None,
            last_forward: [0.; 3],
            approaching: None,
        })
    }

    pub(super) fn limit(&self, origin: [i32; 3]) -> f32 {
        self.limits[self.grid.page(origin)]
    }

    pub(super) fn assign_limits(&mut self, ram: &RamGeometry, step: usize) {
        self.limits.fill(-2.0);
        for band in self.ordered.chunks(step) {
            let limit = band.last().unwrap().0.near;
            for &(_, i) in band {
                self.limits[self.grid.page(ram.page(i).0)] = limit;
            }
        }
    }

    pub(super) fn mask(
        &self,
        session: &PageResidencySession<'_>,
    ) -> Result<Vec<u32>, super::RenderError> {
        backend::map_readback_after(
            &session.context.device,
            &session.readback_buffer,
            self.limits.len() as u64 * 4,
            self.submitted.clone(),
            None,
            |bytes| bytemuck::cast_slice(bytes).to_vec(),
        )
        .map_err(super::GpuFailure::into_error)
    }

    pub(super) fn hidden(&self, origin: [i32; 3], mask: &[u32]) -> bool {
        mask[self.grid.page(origin)] == 0
    }

    pub(super) fn seed(
        &mut self,
        context: &backend::GpuContext,
        depth: &wgpu::TextureView,
        camera: &GpuCamera,
        readback: &wgpu::Buffer,
    ) {
        let forward = [camera.forward[0], camera.forward[1], camera.forward[2]];
        self.approaching = approaching(self.last_forward, forward);
        self.last_forward = forward;
        let queue = &context.queue;
        queue.write_buffer(&self.jobs, 0, bytemuck::cast_slice(&self.limits));
        queue.write_buffer(&self.scratch, 0, bytemuck::cast_slice(&[6u32, 0, 0, 0]));
        let mut encoder = context.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.trace);
            pass.set_bind_group(0, &self.trace_inputs, &[]);
            pass.dispatch_workgroups(
                (camera.size[0] as u32).div_ceil(8),
                (camera.size[1] as u32).div_ceil(8),
                1,
            );
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rasterize chosen blockers"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.cover,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.raster);
            pass.set_bind_group(0, &self.raster_inputs, &[]);
            pass.set_vertex_buffer(0, self.scratch.slice(16..));
            pass.draw_indirect(&self.scratch, 0);
        }
        let size = self.limits.len() as u64 * 4;
        encoder.clear_buffer(&self.scratch, 0, Some(size));
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.reduce);
            pass.set_bind_group(0, &self.reduce_inputs, &[]);
            pass.dispatch_workgroups(
                (camera.size[0] as u32).div_ceil(16),
                (camera.size[1] as u32).div_ceil(16),
                1,
            );
            pass.set_pipeline(&self.pages);
            pass.set_bind_group(0, &self.page_inputs, &[]);
            pass.dispatch_workgroups(self.limits.len() as u32, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&self.scratch, 0, readback, 0, size);
        self.submitted = queue.submit(Some(encoder.finish()));
    }
}

// Predict the next newly exposed orientation from the actual camera motion.
// Don't speculate on a static view or on a discontinuous jump.
fn approaching(previous: [f32; 3], current: [f32; 3]) -> Option<usize> {
    (0..3)
        .filter_map(|i| {
            let speed = previous[i].abs() - current[i].abs();
            if previous[i] * current[i] <= 0. || !(0.0001..0.1).contains(&speed) {
                return None;
            }
            let frames = current[i].abs() / speed;
            (frames <= 16.).then_some((frames, i * 2 + usize::from(current[i] > 0.)))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, axis)| axis)
}
