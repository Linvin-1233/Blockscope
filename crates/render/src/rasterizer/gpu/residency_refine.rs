use super::super::{instance, residency_wboit};
use super::*;
use blockscope_mesh::RenderLayer;
use std::time::Duration;

// The complete still uses the same depth and accumulation textures across
// batches. Only one upload buffer is needed, independent of scene size.
const CHUNK_QUADS: usize = 8192;

pub(super) struct Refinement {
    options: RenderOptions,
    camera: Camera,
    pending: Vec<[i32; 3]>,
    glass: Vec<[i32; 3]>,
    translucent: bool,
    phase_pages: usize,
    buffer: wgpu::Buffer,
    stats: RenderStatistics,
}

impl PageResidencySession<'_> {
    /// Fraction of the complete still processed, with equal weight for the
    /// opaque and translucent passes. Available between refinement batches.
    pub fn refinement_progress(&self) -> Option<f64> {
        if self.ram.is_some() {
            let (ready, total) = self.prepared_ram_pages();
            return if ready < total {
                Some(ready as f64 / total as f64)
            } else {
                None
            };
        }
        self.refinement.as_ref().map(|work| {
            let done = work.phase_pages - work.pending.len();
            let phase = done as f64 / work.phase_pages.max(1) as f64;
            (f64::from(u8::from(work.translucent)) + phase) * 0.5
        })
    }

    /// Finish a budget-limited still at full detail in bounded batches. Call
    /// again on `None`. A resident render or a change of options restarts it.
    /// The caller can continue displaying its last image between batches.
    pub fn refine_preview_frame(
        &mut self,
        options: &RenderOptions,
    ) -> Result<Option<RenderOutput>, RenderError> {
        if self.ram.is_some() {
            if !self.prepare_ram_geometry(self.load_time.unwrap_or(Duration::from_millis(12)))? {
                return Ok(None);
            }
            return self.render_frame(options).map(Some);
        }
        let mut work = match self.refinement.take() {
            Some(work) if work.options == *options => work,
            _ => {
                // Set up the current selection and camera uniform, including
                // validation, even if the caller starts with a new camera.
                let mut stats = self.draw_frame(options)?;
                let context = &self.context;
                backend::clear_targets(
                    &context.device,
                    &context.queue,
                    &self.targets.color_view,
                    &self.targets.depth_view,
                    options.background,
                );
                if let Some(wboit) = &self.targets.wboit {
                    backend::clear_wboit_targets(
                        &context.device,
                        &context.queue,
                        &wboit.accum_view,
                        &wboit.reveal_view,
                    );
                }
                stats.triangles = 0;
                stats.opaque_triangles = 0;
                stats.cutout_triangles = 0;
                stats.translucent_triangles = 0;
                stats.visible_quads = 0;
                stats.pages_drawn = 0;
                let pending: Vec<_> = self
                    .page_cull
                    .as_ref()
                    .expect("selected view")
                    .visible
                    .iter()
                    .rev()
                    .copied()
                    .map(cull::page_origin)
                    .collect();
                Refinement {
                    options: options.clone(),
                    camera: Camera::new(&self.bounds, options)?,
                    phase_pages: pending.len(),
                    pending,
                    glass: Vec::new(),
                    translucent: false,
                    buffer: context.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("still preview page upload"),
                        size: (CHUNK_QUADS * std::mem::size_of::<instance::GpuQuad>()) as u64,
                        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::VERTEX,
                        mapped_at_creation: false,
                    }),
                    stats,
                }
            }
        };
        let start = Instant::now();
        let mut records = Vec::new();
        for _ in 0..self.pages_per_frame {
            if work.pending.is_empty() {
                if work.glass.is_empty() {
                    break;
                }
                work.translucent = true;
                work.glass.reverse();
                work.pending = std::mem::take(&mut work.glass);
                work.phase_pages = work.pending.len();
            }
            let origin = work.pending.pop().expect("pending page");
            let page = self
                .mesher
                .build_page(origin)
                .map_err(|e| RenderError::invalid(format!("page mesh failed: {e}")))?;
            let offset = instance::page_offset(origin, self.frame_origin);
            let mut has_glass = false;
            records.clear();
            for quad in &page.quads {
                let glass = quad.layer == RenderLayer::Translucent;
                has_glass |= glass;
                if glass != work.translucent {
                    continue;
                }
                let normal = page.quad_normal(quad);
                if instance::is_backface(normal, work.camera.forward()) {
                    continue;
                }
                records.push(instance::encode_quad(quad, &page, normal, offset, options));
                match quad.layer {
                    RenderLayer::Opaque => work.stats.opaque_triangles += 2,
                    RenderLayer::Cutout => work.stats.cutout_triangles += 2,
                    RenderLayer::Translucent => work.stats.translucent_triangles += 2,
                }
            }
            if !work.translucent {
                work.stats.pages_drawn += u64::from(!records.is_empty() || has_glass);
                if has_glass {
                    require_wboit(true, self.context.wboit_supported, "GPU adapter")?;
                    work.glass.push(origin);
                }
            }
            let context = &self.context;
            let atlas = self.atlas.bind_group(options.texture_filter);
            for chunk in records.chunks(CHUNK_QUADS) {
                context
                    .queue
                    .write_buffer(&work.buffer, 0, bytemuck::cast_slice(chunk));
                if work.translucent {
                    residency_wboit::accumulate(
                        context,
                        &self.targets,
                        atlas,
                        &self.camera_bind_group,
                        &self.region_uniforms,
                        &self.face_shade_bind_group,
                        self.compact_arena.buffer(),
                        &work.buffer,
                        &[],
                        &[(0, chunk.len() as u32)],
                    );
                } else {
                    backend::draw_instances(
                        &context.device,
                        &context.queue,
                        &self.targets.color_view,
                        &self.targets.depth_view,
                        &context.instance_pipeline,
                        atlas,
                        &self.camera_bind_group,
                        &work.buffer,
                        chunk.len(),
                    );
                }
            }
            if start.elapsed() >= self.load_time.unwrap_or(Duration::from_millis(12)) {
                break;
            }
        }
        if let Some(message) = backend::take_error(&self.context.errors) {
            return Err(RenderError::gpu(message));
        }
        if !work.pending.is_empty() || !work.glass.is_empty() {
            self.refinement = Some(work);
            return Ok(None);
        }
        if work.translucent {
            let wboit = self.targets.wboit.as_ref().expect("supported WBOIT");
            backend::composite_wboit(
                &self.context.device,
                &self.context.queue,
                &self.targets.color_view,
                &self.context.wboit_composite_pipeline,
                &wboit.bind_group,
            );
        }
        let mut frame = self.readback_frame()?;
        work.stats.triangles = work.stats.opaque_triangles
            + work.stats.cutout_triangles
            + work.stats.translucent_triangles;
        work.stats.visible_quads = work.stats.triangles / 2;
        work.stats.drawn_regions = work.stats.pages_drawn;
        work.stats.missing_pages = 0;
        frame.statistics = work.stats;
        Ok(Some(frame))
    }
}
