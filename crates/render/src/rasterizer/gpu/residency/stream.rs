use super::super::{indexed, instance, residency_wboit};
use super::*;
use wgpu::util::DrawIndexedIndirectArgs;

const ARG_BYTES: u64 = size_of::<DrawIndexedIndirectArgs>() as u64;

pub(super) type HostPage<'a> = ([i32; 3], &'a ram::HostGeometry);

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

pub(super) struct StreamBuffer {
    pub(super) table: Option<indexed::Table>,
    pub(super) vertex: wgpu::Buffer,
    origins: frame::RegionUniforms,
    origin_group: Option<wgpu::BindGroup>,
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
    // Include hits when sizing a replacement after arena growth.
    pub(super) demand: u64,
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
        let mut window = (reserve - slots as u64 * stride) & !3;
        let table = indexed::Table::new(context, window);
        window -= table.as_ref().map_or(0, indexed::Table::bytes);
        let windows = env_u64("BLOCKSCOPE_STREAM_WINDOWS", 1).max(1);
        let mut usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
        if context
            .device
            .features()
            .contains(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT)
        {
            usage |= wgpu::BufferUsages::INDIRECT;
        }
        if context
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
        {
            usage |= wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
        }
        let vertex = context.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("RAM geometry streaming window"),
            size: window * windows,
            usage,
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
            table,
            vertex,
            origin_group: ResidentPipelines::origin_group(context, &origins._buffer),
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

    pub(super) fn rows(&self) -> &[[u32; 4]] {
        self.table.as_ref().map_or(&[], indexed::Table::rows)
    }

    pub(super) fn reserved_bytes(&self) -> u64 {
        self.vertex.size()
            + self.origins._buffer.size()
            + self.table.as_ref().map_or(0, indexed::Table::bytes)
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

    pub(super) fn unused_staging_bytes(&self) -> u64 {
        self.max_inflight_bytes
            .saturating_sub(self.outstanding.get())
    }

    pub(super) fn max_outstanding_bytes(&self) -> u64 {
        self.max_outstanding.get()
    }

    pub(super) fn retire_uploads(&self) {
        self.outstanding.set(0);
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
        self.retire_uploads();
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
        // Without per-band waits a fast turn can leave all the staging
        // allocations alive together. Bound that spike on the batched path.
        let backlog = if session.active_visibility().is_some() {
            self.backlog_bytes.min(32 << 20)
        } else {
            self.backlog_bytes
        };
        if outstanding >= backlog {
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
        probe: Option<(&tiles::Reducer, u64)>,
    ) -> Result<StreamStats, RenderError> {
        let atlas = session.atlas.bind_group(filter);
        let band_limit = if translucent {
            1.0
        } else {
            session
                .active_visibility()
                .and_then(|v| pages.first().map(|p| v.limit(p.0)))
                .unwrap_or(0.)
        };
        if session.store().is_some() {
            let visible = std::array::from_fn(|group| instance::face_visible(group, forward));
            let mut draws = visibility::Draws::default();
            for &(origin, page) in pages {
                let layer = if translucent {
                    &page.translucent
                } else {
                    &page.opaque
                };
                draws.add(session, origin, layer, translucent, &visible);
            }
            draws.submit(session, atlas, translucent, band_limit, probe);
            return Ok(StreamStats {
                quads: draws.quads,
                cutout: draws.cutout,
                binds: u64::from(draws.quads != 0),
                ..Default::default()
            });
        }
        let mut batch = Batch {
            stream: self,
            session,
            translucent,
            atlas,
            band_limit,
            bytes: Vec::new(),
            segments: Vec::new(),
            retained_writes: Vec::new(),
            retained_bytes: 0,
            byte_len: 0,
            stride: 0,
            bank: None,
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
                        layer.fallback.data(),
                        layer.fallback_ranges.as_slice(),
                        layer.fallback_cutout.as_slice(),
                        layer.fallback.stride(),
                    )
                };
                if !compact {
                    batch.bank = layer.fallback.bank();
                }
                for (group, &(first, count)) in ranges.iter().enumerate() {
                    if count == 0 || !instance::face_visible(group, forward) {
                        continue;
                    }
                    batch.stats.quads += u64::from(count);
                    batch.stats.cutout += u64::from(cutout[group]);
                    let range = first as usize * stride..(first as usize + count as usize) * stride;
                    let key = reuse::Key {
                        origin,
                        translucent,
                        compact,
                        group: group as u8,
                    };
                    if batch.push(key, &data[range], stride)?
                        && let Some(diagnostics) = &session.upload_diagnostics
                    {
                        diagnostics.stream(
                            origin,
                            translucent,
                            compact,
                            group,
                            first..first + count,
                            u64::from(count) * stride as u64,
                        );
                    }
                }
            }
        }
        batch.flush(probe)?;
        Ok(batch.stats)
    }
}

struct Draw {
    first: u32,
    count: u32,
    retained: bool,
    compact: bool,
    bank: Option<u8>,
    origin_offset: u32,
    group: usize,
}

impl Draw {
    fn base_vertex(&self) -> i32 {
        if self.compact {
            ResidentPipelines::base_vertex(self.origin_offset)
        } else {
            0
        }
    }

    fn same_bindings(&self, next: &Self) -> bool {
        self.retained == next.retained && self.bank == next.bank && self.compact == next.compact
    }

    fn args(&self) -> DrawIndexedIndirectArgs {
        DrawIndexedIndirectArgs {
            index_count: 6,
            instance_count: self.count,
            first_index: 0,
            base_vertex: self.base_vertex(),
            first_instance: self.first,
        }
    }
}

struct Batch<'a, 'scene, 'records> {
    stream: &'a StreamBuffer,
    session: &'a PageResidencySession<'scene>,
    translucent: bool,
    atlas: &'a wgpu::BindGroup,
    band_limit: f32,
    bytes: Vec<u8>,
    segments: Vec<&'records [u8]>,
    retained_writes: Vec<(u64, &'records [u8])>,
    retained_bytes: usize,
    byte_len: usize,
    stride: usize,
    bank: Option<u8>,
    origin_bytes: Vec<u8>,
    draws: Vec<Draw>,
    last_origin: Option<[i32; 3]>,
    stats: StreamStats,
}

impl<'records> Batch<'_, '_, 'records> {
    // Return true only for a host transfer. A retained hit still contributes
    // the same primitive counts, in the same position in the depth band.
    fn push(
        &mut self,
        key: reuse::Key,
        mut data: &'records [u8],
        stride: usize,
    ) -> Result<bool, RenderError> {
        let compact = key.compact;
        let capacity = self.stream.vertex.size() as usize;
        if (self.stride != stride && self.byte_len != 0)
            || (compact
                && self.last_origin != Some(key.origin)
                && self.origin_bytes.len()
                    == self.stream.slots * self.stream.origins.stride as usize)
        {
            self.flush(None)?;
        }
        self.stride = stride;
        let bytes = data.len() as u64;
        self.stats.demand += bytes;
        if data.len() <= capacity
            && bytes <= self.stream.max_inflight_bytes
            && let Some(cache) = &self.session.retained
            && let Some((offset, fresh)) = cache.locate(key, bytes, stride as u64)
        {
            if fresh {
                if self.retained_bytes + self.byte_len + data.len() > capacity {
                    self.flush(None)?;
                }
                self.retained_writes.push((offset, data));
                self.retained_bytes += data.len();
            }
            self.draw(key, offset as usize / stride, data.len() / stride, true);
            return Ok(fresh);
        }
        while !data.is_empty() {
            if capacity - self.byte_len - self.retained_bytes < stride {
                self.flush(None)?;
            }
            let count = data
                .len()
                .min(capacity - self.byte_len - self.retained_bytes)
                / stride;
            self.draw(key, self.byte_len / stride, count, false);
            let (part, rest) = data.split_at(count * stride);
            if self.session.direct_geometry_upload {
                self.segments.push(part);
            } else {
                self.bytes.extend_from_slice(part);
            }
            self.byte_len += part.len();
            data = rest;
        }
        Ok(true)
    }

    fn draw(&mut self, key: reuse::Key, first: usize, count: usize, retained: bool) {
        let stride = self.stream.origins.stride as usize;
        if key.compact && self.last_origin != Some(key.origin) {
            self.last_origin = Some(key.origin);
            let [x, y, z] = instance::page_offset(key.origin, self.session.frame_origin);
            let end = self.origin_bytes.len() + stride;
            self.origin_bytes
                .extend_from_slice(bytemuck::bytes_of(&[x, y, z, 0.0]));
            self.origin_bytes.resize(end, 0);
        }
        // Fallback records carry an origin. Compact draws may also span face
        // groups when their pipeline reads the group directly from the record.
        let origin_offset = self.origin_bytes.len().saturating_sub(stride) as u32;
        if let Some(last) = self.draws.last_mut()
            && last.retained == retained
            && last.compact == key.compact
            && last.bank == self.bank
            && last.first + last.count == first as u32
            && (!key.compact
                || (self.stream.origin_group.is_some() && last.origin_offset == origin_offset))
        {
            last.count += count as u32;
        } else {
            self.draws.push(Draw {
                first: first as u32,
                count: count as u32,
                retained,
                compact: key.compact,
                bank: self.bank,
                origin_offset,
                group: key.group as usize,
            });
        }
    }

    fn flush(&mut self, probe: Option<(&tiles::Reducer, u64)>) -> Result<(), RenderError> {
        if self.draws.is_empty() {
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
        let transferred = (self.byte_len + self.retained_bytes) as u64;
        // When every vertex range is retained, reuse the idle transfer
        // window for ordered native multi-draw commands.
        let arg_bytes = self.draws.len() as u64 * ARG_BYTES;
        let mut outstanding = transferred + self.origin_bytes.len() as u64;
        let indirect = self.byte_len == 0
            && self.draws.len() >= 8
            && self.stream.origin_group.is_some()
            && session.draw_bundles_enabled
            && arg_bytes <= vertex.size()
            && outstanding + arg_bytes <= self.stream.max_inflight_bytes;
        let filtered = self.byte_len == 0 && session.active_visibility().is_some();
        let indirect = indirect && !filtered;
        if indirect {
            outstanding += arg_bytes;
        }
        self.stream.reserve_inflight(session, outstanding)?;
        let staging_started = Instant::now();
        if !self.retained_writes.is_empty() {
            let buffer = &session.retained.as_ref().expect("retained range").buffer;
            for (offset, records) in self.retained_writes.drain(..) {
                queue.write_buffer(buffer, offset, records);
            }
        }
        if self.byte_len != 0 && session.direct_geometry_upload {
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
        } else if self.byte_len != 0 {
            queue.write_buffer(vertex, 0, &self.bytes);
        }
        if indirect {
            let mut view = queue
                .write_buffer_with(vertex, 0, wgpu::BufferSize::new(arg_bytes).expect("draws"))
                .ok_or_else(|| RenderError::gpu("draw command staging allocation failed"))?;
            let mut at = 0;
            for draw in &self.draws {
                let args = draw.args();
                let bytes = args.as_bytes();
                view.slice(at..at + bytes.len()).copy_from_slice(bytes);
                at += bytes.len();
            }
        }
        if !self.origin_bytes.is_empty() {
            queue.write_buffer(&self.stream.origins._buffer, 0, &self.origin_bytes);
            if let Some(diagnostics) = &session.upload_diagnostics {
                diagnostics.origins(self.origin_bytes.len() as u64);
            }
        }
        let staging_us = elapsed_us(staging_started);
        // This submission carries the pending writes, so the marker executes
        // after the copy.
        if let (Some(segments), Some((_, mid, _))) = (segments, slots) {
            segments.mark(device, queue, &session.targets.color_view, mid);
        }
        let encode_started = Instant::now();
        let mut encoder = if filtered {
            let origins = self.stream.origin_group.as_ref().unwrap();
            let batch = visibility::Batch {
                session,
                atlas: self.atlas,
                origins,
                translucent: self.translucent,
                limit: self.band_limit,
            };
            let commands = batch.draw(
                &session.retained.as_ref().unwrap().buffer,
                self.draws.iter().map(|d| {
                    let offset = d.origin_offset as usize;
                    let origin = if d.compact {
                        bytemuck::pod_read_unaligned(&self.origin_bytes[offset..offset + 12])
                    } else {
                        [0.; 3]
                    };
                    visibility::Input {
                        first: d.first,
                        count: d.count,
                        compact: d.compact,
                        bank: d.bank,
                        origin_offset: d.origin_offset,
                        origin,
                    }
                }),
            );
            self.stats.binds += 1;
            commands
        } else {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("streamed page band"),
            });
            residency_wboit::encode_pass(
                &mut encoder,
                &session.targets,
                self.atlas,
                &session.camera_bind_group,
                self.translucent,
                |pass| {
                    pass.set_index_buffer(
                        session.quad_indices.slice(..),
                        wgpu::IndexFormat::Uint16,
                    );
                    let mut bound = None;
                    let mut origin = None;
                    if !self.origin_bytes.is_empty() {
                        if let Some(origins) = &self.stream.origin_group {
                            ResidentPipelines::bind(pass, context, origins, self.translucent);
                        }
                        pass.set_bind_group(3, &session.face_shade_bind_group, &[]);
                    }
                    let mut active_bank = None;
                    let mut offset = 0;
                    for run in self.draws.chunk_by(Draw::same_bindings) {
                        let draw = &run[0];
                        if !draw.compact && active_bank != Some(draw.bank) {
                            residency_wboit::set_fallback(
                                pass,
                                context,
                                self.stream.table.as_ref(),
                                draw.bank,
                                self.translucent,
                            );
                            active_bank = Some(draw.bank);
                        }
                        if bound != Some(draw.retained) {
                            let buffer = if draw.retained {
                                &session.retained.as_ref().expect("retained range").buffer
                            } else {
                                vertex
                            };
                            pass.set_vertex_buffer(0, buffer.slice(..));
                            self.stats.binds += 1;
                            bound = Some(draw.retained);
                        }
                        if indirect {
                            pass.multi_draw_indexed_indirect(vertex, offset, run.len() as u32);
                            offset += run.len() as u64 * ARG_BYTES;
                            continue;
                        }
                        for draw in run {
                            let mut base = draw.base_vertex();
                            if draw.compact && self.stream.origin_group.is_none() {
                                base = 0;
                                if origin != Some(draw.origin_offset) {
                                    pass.set_bind_group(
                                        2,
                                        &self.stream.origins.bind_group,
                                        &[draw.origin_offset],
                                    );
                                    origin = Some(draw.origin_offset);
                                }
                                let pipelines = if self.translucent {
                                    context
                                        .mesh()
                                        .compact_wboit_pipelines
                                        .as_ref()
                                        .expect("WBOIT supported")
                                } else {
                                    &context.mesh().compact_pipelines
                                };
                                pass.set_pipeline(&pipelines[draw.group]);
                            }
                            pass.draw_indexed(0..6, base, draw.first..draw.first + draw.count);
                        }
                    }
                },
            );
            encoder
        };
        if let Some((probe, offset)) = probe {
            probe.encode(session, &mut encoder, offset);
        }
        queue.submit(Some(encoder.finish()));
        self.stats.bytes += transferred;
        let encode_us = elapsed_us(encode_started);
        if let (Some(segments), Some(slots)) = (segments, slots) {
            segments.mark(device, queue, &session.targets.color_view, slots.2);
            segments.record(self.translucent, slots, transferred, staging_us, encode_us);
        }
        if self.stream.trace {
            let diag = &self.stream.diag;
            diag.flushes.set(diag.flushes.get() + 1);
            diag.staging_us.set(diag.staging_us.get() + staging_us);
            diag.encode_us.set(diag.encode_us.get() + encode_us);
        }
        // write_buffer uses temporary staging memory until the GPU consumes
        // the submission. Bound the backlog on multi-gigabyte frames.
        self.stream.account_upload(session, outstanding)?;
        self.retained_bytes = 0;
        self.bytes.clear();
        self.segments.clear();
        self.byte_len = 0;
        self.origin_bytes.clear();
        self.draws.clear();
        self.last_origin = None;
        Ok(())
    }
}
