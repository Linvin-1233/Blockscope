use super::super::{instance, residency_wboit};
use super::*;

pub(super) type HostPage<'a> = ([i32; 3], &'a ram::HostGeometry);

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

pub(super) struct StreamBuffer {
    vertex: wgpu::Buffer,
    origins: frame::RegionUniforms,
    slots: usize,
    // Conservative across passes and no-readback frames until an explicit wait.
    outstanding: std::cell::Cell<u64>,
    /// Bytes charged against the page budget, independent of the window count.
    budget_bytes: u64,
    /// Outstanding bytes that trigger a blocking wait.
    backlog_bytes: u64,
    /// Hard cap on outstanding bytes; staging waits before exceeding it.
    max_inflight_bytes: u64,
    /// Highest outstanding value observed since the last reset.
    max_outstanding: std::cell::Cell<u64>,
    // Opt-in attribution only. Nothing here changes what is submitted.
    trace: bool,
    diag: StreamDiag,
    segments: Option<Segments>,
}

/// CPU-side attribution of streamed geometry. Every field is a wall-clock or
/// count; none of them feeds a decision, so the counters are inert unless
/// `BLOCKSCOPE_RESIDENCY_TRACE` is set.
#[derive(Default)]
pub(super) struct StreamDiag {
    pub(super) flushes: std::cell::Cell<u64>,
    /// Time inside `write_buffer_with` and the record copies into staging.
    pub(super) staging_us: std::cell::Cell<u64>,
    /// Time encoding and submitting the draws that consume the staged batch.
    pub(super) encode_us: std::cell::Cell<u64>,
    /// Blocking `submit([])` + `wait_for_gpu()` backlog waits, and their cost.
    pub(super) upload_waits: std::cell::Cell<u64>,
    pub(super) upload_wait_us: std::cell::Cell<u64>,
}

#[derive(Default)]
pub(super) struct StreamStats {
    pub(super) bytes: u64,
    pub(super) quads: u64,
    pub(super) cutout: u64,
    pub(super) binds: u64,
}

impl StreamBuffer {
    pub(super) fn new(context: &backend::GpuContext, budget: u64) -> Self {
        // Reserve these buffers out of the page budget. The same vertex buffer
        // is reused for both record formats and both depth/blending passes.
        let reserve = (budget / 8).min(8 << 20);
        let stride = u64::from(
            context
                .device
                .limits()
                .min_uniform_buffer_offset_alignment
                .max(16),
        );
        let slots = (reserve / 8 / stride).clamp(1, 512) as usize;
        let origins = frame::build_region_uniforms(
            &context.device,
            context,
            &vec![[0.0; 4]; slots],
            "streamed page origins",
        );
        // The window count is an experiment knob. The page budget keeps paying
        // for one window, so a larger batch costs extra device memory without
        // changing residency, upload bytes or the rendered image.
        let window = (reserve - slots as u64 * stride) & !3;
        let windows = env_u64("BLOCKSCOPE_STREAM_WINDOWS", 1).max(1);
        let vertex = context.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("RAM geometry streaming window"),
            size: window * windows,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let segments = (context.timestamp_supported
            && std::env::var_os("BLOCKSCOPE_RESIDENCY_SEGMENTS").is_some())
        .then(|| {
            let every = std::env::var("BLOCKSCOPE_RESIDENCY_SEGMENT_EVERY")
                .ok()
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(8);
            Segments::new(&context.device, context.timestamp_period_ns, every)
        });
        Self {
            vertex,
            origins,
            slots,
            outstanding: std::cell::Cell::new(0),
            budget_bytes: reserve,
            // 128 MiB of outstanding staging before a blocking wait. The
            // threshold sweep in `docs/residency-framerate-results.md`
            // measured 32 MiB (four windows) costing 22 waits and 15.4 ms per
            // frame against 6 waits and 3.4 ms here.
            backlog_bytes: env_u64("BLOCKSCOPE_STREAM_BACKLOG_MB", 0)
                .checked_mul(1 << 20)
                .filter(|bytes| *bytes != 0)
                .unwrap_or(128 << 20),
            max_inflight_bytes: env_u64("BLOCKSCOPE_STREAM_MAX_INFLIGHT_MB", 128) << 20,
            max_outstanding: std::cell::Cell::new(0),
            trace: std::env::var_os("BLOCKSCOPE_RESIDENCY_TRACE").is_some(),
            diag: StreamDiag::default(),
            segments,
        }
    }

    pub(super) fn trace(&self) -> bool {
        self.trace
    }

    pub(super) fn segments(&self) -> Option<&Segments> {
        self.segments.as_ref()
    }

    pub(super) fn diag(&self) -> &StreamDiag {
        &self.diag
    }

    pub(super) fn reset_diag(&self) {
        self.diag.flushes.set(0);
        self.diag.staging_us.set(0);
        self.diag.encode_us.set(0);
        self.diag.upload_waits.set(0);
        self.diag.upload_wait_us.set(0);
        self.max_outstanding.set(0);
    }

    pub(super) fn reserved_bytes(&self) -> u64 {
        self.vertex.size() + self.origins._buffer.size()
    }

    /// What the page budget is charged for, independent of the window count.
    pub(super) fn budget_bytes(&self) -> u64 {
        self.budget_bytes
    }

    pub(super) fn vertex_bytes(&self) -> u64 {
        self.vertex.size()
    }

    pub(super) fn backlog_bytes(&self) -> u64 {
        self.backlog_bytes
    }

    pub(super) fn max_inflight_bytes(&self) -> u64 {
        self.max_inflight_bytes
    }

    pub(super) fn max_outstanding_bytes(&self) -> u64 {
        self.max_outstanding.get()
    }

    fn wait(&self, session: &PageResidencySession<'_>) -> Result<(), RenderError> {
        // Persistent-cache promotion can upload hundreds of pages before the
        // first draw. Submit pending writes before waiting on them.
        let started = self.trace.then(Instant::now);
        session.context.queue.submit([]);
        session.wait_for_gpu()?;
        if let Some(started) = started {
            self.diag.upload_waits.set(self.diag.upload_waits.get() + 1);
            self.diag
                .upload_wait_us
                .set(self.diag.upload_wait_us.get() + elapsed_us(started));
        }
        self.outstanding.set(0);
        Ok(())
    }

    /// Wait when staging `bytes` more would exceed the in-flight budget. This
    /// is the fixed cap; `account_upload` is the tunable backlog trigger.
    pub(super) fn reserve_inflight(
        &self,
        session: &PageResidencySession<'_>,
        bytes: u64,
    ) -> Result<(), RenderError> {
        if self.outstanding.get() + bytes > self.max_inflight_bytes {
            self.wait(session)?;
        }
        Ok(())
    }

    pub(super) fn account_upload(
        &self,
        session: &PageResidencySession<'_>,
        bytes: u64,
    ) -> Result<(), RenderError> {
        let outstanding = self.outstanding.get() + bytes;
        self.outstanding.set(outstanding);
        self.max_outstanding
            .set(self.max_outstanding.get().max(outstanding));
        if outstanding >= self.backlog_bytes {
            self.wait(session)?;
        }
        Ok(())
    }

    pub(super) fn draw_layer<'records>(
        &self,
        session: &PageResidencySession<'_>,
        pages: &[HostPage<'records>],
        forward: [f64; 3],
        filter: blockscope_material::TextureFilter,
        translucent: bool,
    ) -> Result<StreamStats, RenderError> {
        let mut batch = Batch {
            stream: self,
            session,
            translucent,
            atlas: session.atlas.bind_group(filter),
            bytes: Vec::new(),
            segments: Vec::new(),
            byte_len: 0,
            origin_bytes: Vec::new(),
            draws: Vec::new(),
            last_origin: None,
            stats: StreamStats::default(),
        };
        for compact in [true, false] {
            for &(origin, records) in pages {
                let layer = if translucent {
                    &records.translucent
                } else {
                    &records.opaque
                };
                let (data, ranges, cutout, stride) = if compact {
                    (
                        bytemuck::cast_slice::<_, u8>(&layer.compact),
                        layer.compact_ranges.as_slice(),
                        layer.compact_cutout.as_slice(),
                        COMPACT_STRIDE as usize,
                    )
                } else {
                    (
                        bytemuck::cast_slice(&layer.fallback),
                        layer.fallback_ranges.as_slice(),
                        layer.fallback_cutout.as_slice(),
                        size_of::<instance::GpuQuad>(),
                    )
                };
                for (group, &(first, count)) in ranges.iter().enumerate() {
                    if count == 0 || !instance::face_visible(group, forward) {
                        continue;
                    }
                    batch.stats.quads += u64::from(count);
                    batch.stats.cutout += u64::from(cutout[group]);
                    let range = first as usize * stride..(first as usize + count as usize) * stride;
                    batch.push(origin, group, &data[range], stride, compact)?;
                }
            }
            batch.flush(compact)?;
        }
        Ok(batch.stats)
    }
}

struct Batch<'a, 'scene, 'records> {
    stream: &'a StreamBuffer,
    session: &'a PageResidencySession<'scene>,
    translucent: bool,
    atlas: &'a wgpu::BindGroup,
    bytes: Vec<u8>,
    segments: Vec<&'records [u8]>,
    byte_len: usize,
    origin_bytes: Vec<u8>,
    draws: Vec<(usize, Vec<backend::CompactRange>)>,
    last_origin: Option<[i32; 3]>,
    stats: StreamStats,
}

impl<'records> Batch<'_, '_, 'records> {
    fn push(
        &mut self,
        origin: [i32; 3],
        group: usize,
        mut data: &'records [u8],
        stride: usize,
        compact: bool,
    ) -> Result<(), RenderError> {
        while !data.is_empty() {
            let capacity = self.stream.vertex.size() as usize;
            if capacity - self.byte_len < stride
                || (compact
                    && self.last_origin != Some(origin)
                    && self.draws.len() == self.stream.slots)
            {
                self.flush(compact)?;
            }
            let count = (data.len().min(capacity - self.byte_len)) / stride;
            if compact {
                if self.last_origin != Some(origin) {
                    self.last_origin = Some(origin);
                    let [x, y, z] = instance::page_offset(origin, self.session.frame_origin);
                    self.origin_bytes
                        .extend_from_slice(bytemuck::bytes_of(&[x, y, z, 0.0]));
                    self.draws.push((self.draws.len(), Vec::new()));
                    self.origin_bytes
                        .resize(self.draws.len() * self.stream.origins.stride as usize, 0);
                }
                self.draws
                    .last_mut()
                    .unwrap()
                    .1
                    .push(backend::CompactRange {
                        first: (self.byte_len / stride) as u32,
                        count: count as u32,
                        group,
                    });
            }
            let (part, rest) = data.split_at(count * stride);
            if self.session.direct_geometry_upload {
                self.segments.push(part);
            } else {
                self.bytes.extend_from_slice(part);
            }
            self.byte_len += part.len();
            data = rest;
        }
        Ok(())
    }

    fn flush(&mut self, compact: bool) -> Result<(), RenderError> {
        if self.byte_len == 0 {
            return Ok(());
        }
        let session = self.session;
        let context = &session.context;
        let device = &context.device;
        let queue = &context.queue;
        let vertex = &self.stream.vertex;
        let segments = self.stream.segments.as_ref();
        let slots = segments.and_then(|segments| segments.begin_sample());
        if let (Some(segments), Some((begin, _, _))) = (segments, slots) {
            segments.mark(device, queue, &session.targets.color_view, begin);
        }
        // The fixed in-flight cap: never let a batch push the queue past it.
        self.stream
            .reserve_inflight(session, self.byte_len as u64)?;
        let staging_started = Instant::now();
        if session.direct_geometry_upload {
            // The view is write-only staging memory. Drop it before submitting
            // the draw so wgpu schedules the transfer ahead of that draw.
            let mut staging = queue
                .write_buffer_with(
                    vertex,
                    0,
                    wgpu::BufferSize::new(self.byte_len as u64).expect("nonempty batch"),
                )
                .ok_or_else(|| RenderError::gpu("geometry staging allocation failed"))?;
            let mut offset = 0;
            for segment in &self.segments {
                staging
                    .slice(offset..offset + segment.len())
                    .copy_from_slice(segment);
                offset += segment.len();
            }
        } else {
            queue.write_buffer(vertex, 0, &self.bytes);
        }
        if compact {
            queue.write_buffer(&self.stream.origins._buffer, 0, &self.origin_bytes);
        }
        let staging_us = elapsed_us(staging_started);
        // This submission carries the pending writes, so the marker executes
        // after the copy.
        if let (Some(segments), Some((_, mid, _))) = (segments, slots) {
            segments.mark(device, queue, &session.targets.color_view, mid);
        }
        let count = self.byte_len / size_of::<instance::GpuQuad>();
        let encode_started = Instant::now();
        if self.translucent {
            let fallback = [(0, count as u32)];
            residency_wboit::accumulate(
                context,
                &session.targets,
                self.atlas,
                &session.camera_bind_group,
                &self.stream.origins,
                &session.face_shade_bind_group,
                vertex,
                vertex,
                &self.draws,
                if compact { &[] } else { &fallback },
            );
        } else if compact {
            backend::draw_compact_pages(
                device,
                queue,
                &session.targets.color_view,
                &session.targets.depth_view,
                self.atlas,
                &session.camera_bind_group,
                &self.stream.origins,
                &session.face_shade_bind_group,
                vertex,
                &self.draws,
                &context.compact_pipelines,
            );
        } else {
            backend::draw_instances(
                device,
                queue,
                &session.targets.color_view,
                &session.targets.depth_view,
                &context.instance_pipeline,
                self.atlas,
                &session.camera_bind_group,
                vertex,
                count,
            );
        }
        self.stats.bytes += self.byte_len as u64;
        self.stats.binds += 1;
        let encode_us = elapsed_us(encode_started);
        if let (Some(segments), Some(slots)) = (segments, slots) {
            segments.mark(device, queue, &session.targets.color_view, slots.2);
            segments.record(
                self.translucent,
                slots,
                self.byte_len as u64,
                staging_us,
                encode_us,
            );
        }
        if self.stream.trace {
            let diag = &self.stream.diag;
            diag.flushes.set(diag.flushes.get() + 1);
            diag.staging_us.set(diag.staging_us.get() + staging_us);
            diag.encode_us.set(diag.encode_us.get() + encode_us);
        }
        // write_buffer uses temporary staging memory until the GPU consumes
        // the submission. Bound the backlog on multi-gigabyte frames.
        self.stream
            .account_upload(session, (self.byte_len + self.origin_bytes.len()) as u64)?;
        self.bytes.clear();
        self.segments.clear();
        self.byte_len = 0;
        self.origin_bytes.clear();
        self.draws.clear();
        self.last_origin = None;
        Ok(())
    }
}
