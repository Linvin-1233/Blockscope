// Compile the block and entity kernels in parallel. Only mixed scenes
// benefit from fusing them later: their glass state triples the traffic.
use super::{NavigationPipeline, projection::Shaders};
use std::sync::{Arc, OnceLock};

// One vec4 per lane, plus two for glass in mixed scenes. Keep the
// allocation bounded even for a viewport larger than a single band.
pub(super) const BYTES: u64 = 16 << 20;
const GROUPS: u32 = BYTES as u32 / (8 * 8 * 16);

// wgpu error scopes are thread-local. Fields drop in declaration order:
// pop the inner scope first even when a sibling compilation fails early.
pub(super) struct CompileScope {
    memory: wgpu::ErrorScopeGuard,
    validation: wgpu::ErrorScopeGuard,
}

impl CompileScope {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        Self {
            validation: device.push_error_scope(wgpu::ErrorFilter::Validation),
            memory: device.push_error_scope(wgpu::ErrorFilter::OutOfMemory),
        }
    }

    pub(super) fn finish<T>(self, pipeline: T) -> Option<T> {
        let oom = pollster::block_on(self.memory.pop());
        let invalid = pollster::block_on(self.validation.pop());
        if let Some(error) = oom.or(invalid) {
            if std::env::var_os("BLOCKSCOPE_RESIDENCY_TRACE").is_some() {
                eprintln!("navigation pipeline unavailable: {error}");
            }
            return None;
        }
        Some(pipeline)
    }
}

#[derive(Clone)]
pub(super) struct Split {
    groups: u32,
    blocks: wgpu::ComputePipeline,
    fused: Option<Arc<OnceLock<wgpu::ComputePipeline>>>,
}

// Only the spawned job needs its own wgpu error scopes. On thread creation
// failure run it inline under the caller's existing scopes.
pub(super) fn parallel<A: Send, B>(
    device: &wgpu::Device,
    worker: impl Fn() -> A + Sync,
    local: impl FnOnce() -> Option<B>,
) -> Option<(A, B)> {
    std::thread::scope(|scope| {
        let job = std::thread::Builder::new()
            .spawn_scoped(scope, || CompileScope::new(device).finish(worker()));
        let result = local()?;
        let other = match job {
            Ok(job) => job.join().expect("navigation compiler panicked")?,
            Err(_) => worker(),
        };
        Some((other, result))
    })
}

pub(super) fn compile(
    device: &wgpu::Device,
    create: impl Fn(&'static str) -> wgpu::ComputePipeline + Sync,
    bins: impl Fn() -> Shaders + Sync,
    mixed: Option<impl FnOnce() -> wgpu::ComputePipeline + Send + 'static>,
) -> Option<NavigationPipeline> {
    let pair = || {
        parallel(
            device,
            || create("trace_surface"),
            || Some(create("resolve_surface")),
        )
    };
    let (main, blocks, mut shaders, fused) = if let Some(compile) = mixed {
        let (clips, (mut shaders, (blocks, resolve))) = parallel(
            device,
            || create("trace_clips"),
            || parallel(device, bins, pair),
        )?;
        shaders.ordered = Some(resolve);
        // Keep both passes usable if the optional compiler fails.
        let fused = Arc::new(OnceLock::new());
        let ready = fused.clone();
        let gpu = device.clone();
        let _ = std::thread::Builder::new().spawn(move || {
            if let Some(pipeline) = CompileScope::new(&gpu).finish(compile()) {
                let _ = ready.set(pipeline);
            }
        });
        (clips, blocks, shaders, Some(fused))
    } else {
        let (shaders, (blocks, resolve)) = parallel(device, bins, pair)?;
        (resolve, blocks, shaders, None)
    };
    shaders.split = Some(Split {
        groups: if fused.is_some() { GROUPS / 3 } else { GROUPS },
        blocks,
        fused,
    });
    Some(NavigationPipeline::Compute(main, Some(shaders)))
}

impl Split {
    pub(super) fn encode(
        &self,
        pass: &mut wgpu::ComputePass<'_>,
        resolve: &wgpu::ComputePipeline,
        [width, height, _]: [u32; 3],
    ) {
        if let Some(fused) = self.fused.as_deref().and_then(OnceLock::get) {
            pass.set_pipeline(fused);
            pass.dispatch_workgroups(width, height, 1);
            return;
        }
        // Preserve the driver's 2D workgroup locality. Each band reuses
        // the same storage, with no CPU synchronization or output readback.
        let columns = width.min(self.groups);
        let rows = self.groups / columns;
        for y in (0..height).step_by(rows as usize) {
            for x in (0..width).step_by(columns as usize) {
                for pipeline in [&self.blocks, resolve] {
                    pass.set_pipeline(pipeline);
                    pass.set_immediates(0, bytemuck::bytes_of(&[x, y]));
                    pass.dispatch_workgroups(columns.min(width - x), rows.min(height - y), 1);
                }
            }
        }
    }
}
