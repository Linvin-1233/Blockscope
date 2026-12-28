//! Transfer one exact maximum per tile instead of a full depth texture.
use super::{GpuFailure, PageResidencySession, RenderError, backend, depth::TILE};

pub(super) struct Reducer {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    pub(super) size: u64,
    dispatch: [u32; 2],
}

const REDUCE: &str = r#"
@group(0) @binding(0) var depth: texture_depth_2d;
@group(0) @binding(1) var<storage, read_write> tiles: array<f32>;

// Each lane reduces 4x4 pixels. Repeat the last pixel of a partial
// tile instead of sampling beyond the image; max is idempotent.
var<workgroup> partial: array<f32, 64>;
@compute @workgroup_size(8, 8)
fn reduce(@builtin(global_invocation_id) id: vec3<u32>,
          @builtin(local_invocation_index) lane: u32) {
    let size = textureDimensions(depth);
    let base = id.xy * 4u;
    var far = 0.0;
    for (var y = 0u; y < 4u; y++) {
        for (var x = 0u; x < 4u; x++) {
            let pos = min(base + vec2<u32>(x, y), size - 1u);
            far = max(far, textureLoad(depth, vec2<i32>(pos), 0));
        }
    }
    partial[lane] = far;
    workgroupBarrier();
    // Even x and y: top-left lane in each 2x2 group.
    if ((lane & 9u) == 0u && all(base < size)) {
        let address = (id.y / 2u) * ((size.x + 7u) / 8u) + id.x / 2u;
        tiles[address] = max(max(far, partial[lane + 1u]),
                             max(partial[lane + 8u], partial[lane + 9u]));
    }
}
"#;

impl Reducer {
    pub(super) fn new(session: &PageResidencySession<'_>) -> Option<Self> {
        const { assert!(TILE == 8) };
        let device = &session.context.device;
        let limits = device.limits();
        let [columns, rows] = [session.width, session.height].map(|n| n.div_ceil(TILE as u32));
        let size = u64::from(columns) * u64::from(rows) * 4;
        let buffer = &session.stream.as_ref()?.vertex;
        if !buffer.usage().contains(wgpu::BufferUsages::STORAGE)
            || limits.max_compute_invocations_per_workgroup < 64
            || limits.max_compute_workgroup_size_x < 8
            || limits.max_compute_workgroup_size_y < 8
            || limits.max_compute_workgroup_storage_size < 256
            || size > limits.max_storage_buffer_binding_size
            || size > buffer.size()
            || columns.div_ceil(4).max(rows.div_ceil(4))
                > limits.max_compute_workgroups_per_dimension
        {
            return None;
        }
        let label = Some("opaque depth maxima");
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label,
            source: wgpu::ShaderSource::Wgsl(REDUCE.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label,
            layout: None,
            module: &shader,
            entry_point: Some("reduce"),
            compilation_options: Default::default(),
            cache: None,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&session.targets.depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(size),
                    }),
                },
            ],
        });
        Some(Self {
            pipeline,
            size,
            group,
            dispatch: [columns.div_ceil(4), rows.div_ceil(4)],
        })
    }

    pub(super) fn submit(&self, session: &PageResidencySession<'_>) {
        let context = &session.context;
        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("initial depth probe"),
            });
        self.encode(session, &mut encoder, 0);
        context.queue.submit(Some(encoder.finish()));
    }

    // A band has consumed the stream window before this dispatch. Its next
    // user cannot overwrite it until the readback copy completes.
    pub(super) fn encode(
        &self,
        session: &PageResidencySession<'_>,
        encoder: &mut wgpu::CommandEncoder,
        offset: u64,
    ) {
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("reduce depth tiles"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.dispatch_workgroups(self.dispatch[0], self.dispatch[1], 1);
        }
        let buffer = &session.stream.as_ref().expect("streaming").vertex;
        encoder.copy_buffer_to_buffer(buffer, 0, &session.readback_buffer, offset, self.size);
    }

    pub(super) fn read(
        &self,
        session: &PageResidencySession<'_>,
        out: &mut [f32],
    ) -> Result<(), RenderError> {
        backend::map_readback(
            &session.context.device,
            &session.readback_buffer,
            self.size,
            |bytes| {
                out.copy_from_slice(bytemuck::cast_slice(bytes));
            },
        )
        .map_err(GpuFailure::into_error)
    }
}
