use super::super::block_visibility;
use super::super::residency_encode::LayerRecords;
use super::super::residency_storage::FALLBACK_STRIDE;
use super::super::{camera_uniform_for_bounds_with_origin, residency_wboit};
use super::super::{instance, residency_alloc::Allocation, residency_fallback::FallbackAllocation};
use super::*;

#[derive(Default)]
struct LayerDraws {
    compact: Vec<(usize, Vec<backend::CompactRange>)>,
    fallback: Vec<(u32, u32)>,
    quads: u64,
    cutout: u64,
}

impl LayerDraws {
    fn add(
        &mut self,
        page: &CachedPage,
        compact: Option<Allocation>,
        fallback: Option<FallbackAllocation>,
        records: &LayerRecords,
        forward: [f64; 3],
    ) -> bool {
        let before = self.quads;
        if let Some(allocation) = compact {
            let base = (allocation.offset / COMPACT_STRIDE) as u32;
            let mut ranges = Vec::with_capacity(COMPACT_FACE_GROUPS);
            for (group, &(first, count)) in records.compact_ranges.iter().enumerate() {
                if count == 0 || !instance::face_visible(group, forward) {
                    continue;
                }
                ranges.push(backend::CompactRange {
                    first: base + first,
                    count,
                    group,
                });
                self.quads += u64::from(count);
                self.cutout += u64::from(records.compact_cutout[group]);
            }
            if !ranges.is_empty() {
                self.compact.push((page.uniform, ranges));
            }
        }
        if let Some(allocation) = fallback {
            let base = (allocation.offset / FALLBACK_STRIDE) as u32;
            for (group, &(first, count)) in records.fallback_ranges.iter().enumerate() {
                if count == 0 || !instance::face_visible(group, forward) {
                    continue;
                }
                self.fallback.push((base + first, count));
                self.quads += u64::from(count);
                self.cutout += u64::from(records.fallback_cutout[group]);
            }
        }
        before != self.quads
    }

    fn binds(&self) -> u64 {
        u64::from(!self.compact.is_empty()) + u64::from(!self.fallback.is_empty())
    }
}

impl PageResidencySession<'_> {
    pub(super) fn try_upload(
        &mut self,
        records: &PageRecords,
    ) -> Result<Option<(LayerAllocation, LayerAllocation)>, RenderError> {
        // Release old GPU resource references before arena growth allocates.
        self.opaque_bundle.clear();
        let ceiling = self.max_bytes.saturating_add(self.opening_capacity);
        let remaining = self.max_bytes - self.bytes;
        let translucent_capacity = self
            .translucent_arenas
            .as_ref()
            .map_or(0, LayerArenas::capacity);
        let Some(opaque) = upload_layer(
            &self.context,
            &mut self.compact_arena,
            &mut self.fallback_arena,
            &records.opaque,
            remaining,
            ceiling.saturating_sub(translucent_capacity),
            self.ram.is_some(),
        )?
        else {
            return Ok(None);
        };
        self.cache_upload_bytes += records.opaque.record_bytes();
        if let Some(stream) = &self.stream {
            stream.account_upload(self, records.opaque.record_bytes())?;
        }
        if records.translucent.record_bytes() == 0 {
            return Ok(Some((opaque, LayerAllocation::default())));
        }
        let other_capacity = self.compact_arena.capacity() + self.fallback_arena.capacity();
        let arenas = self
            .translucent_arenas
            .as_mut()
            .expect("translucent arenas created");
        match upload_layer(
            &self.context,
            &mut arenas.compact,
            &mut arenas.fallback,
            &records.translucent,
            remaining - opaque.bytes(),
            ceiling.saturating_sub(other_capacity),
            self.ram.is_some(),
        ) {
            Ok(Some(translucent)) => {
                self.cache_upload_bytes += records.translucent.record_bytes();
                if let Some(stream) = &self.stream {
                    stream.account_upload(self, records.translucent.record_bytes())?;
                }
                Ok(Some((opaque, translucent)))
            }
            result => {
                free_layer(&mut self.compact_arena, &mut self.fallback_arena, opaque);
                result?;
                Ok(None)
            }
        }
    }

    pub(super) fn readback_inner(
        &self,
        options: &RenderOptions,
    ) -> Result<(Vec<u8>, u64, u64), RenderError> {
        let readback_started = Instant::now();
        let mut resolve_us = 0;
        let rgba = backend::read_back(
            &self.context.device,
            &self.context.queue,
            &self.targets.color,
            &self.readback_buffer,
            self.width,
            self.height,
            self.row_stride,
            |readback| {
                let resolve_started = Instant::now();
                let rgba = resolve::resolve(
                    readback,
                    self.row_stride as usize,
                    self.width,
                    options.width,
                    options.height,
                    options.supersample,
                    worker_count(options.threads, options.height as usize),
                );
                resolve_us = elapsed_us(resolve_started);
                rgba
            },
        )
        .map_err(GpuFailure::into_error)?;
        let readback_us = elapsed_us(readback_started).saturating_sub(resolve_us);
        Ok((rgba, readback_us, resolve_us))
    }

    pub(super) fn draw_frame(
        &mut self,
        options: &RenderOptions,
    ) -> Result<RenderStatistics, RenderError> {
        let started = Instant::now();
        options.validate()?;
        block_visibility::begin_frame();
        // Per-frame attribution counters; they never change what is submitted.
        if let Some(stream) = &self.stream {
            stream.reset_diag();
            if let Some(segments) = stream.segments() {
                segments.reset();
            }
        }
        if options.internal_width() != self.width || options.internal_height() != self.height {
            return Err(RenderError::invalid(
                "frame size must match the page session",
            ));
        }
        if options.supersample != self.base_options.supersample {
            return Err(RenderError::invalid(
                "frame supersample must match the page session",
            ));
        }
        // The host cache is keyed by origin; its encoded AO must keep the same profile.
        if options.lighting != self.base_options.lighting {
            return Err(RenderError::invalid(
                "frame lighting must match the page session",
            ));
        }
        let camera = Camera::new(&self.bounds, options)?;
        self.refinement = None;
        let (desired_pages, mut missing_pages) = self.prepare_pages(&camera, options)?;
        let gpu_camera =
            camera_uniform_for_bounds_with_origin(&self.bounds, &camera, self.frame_origin)?;
        let device = &self.context.device;
        let queue = &self.context.queue;
        queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&gpu_camera));
        backend::clear_targets(
            device,
            queue,
            &self.targets.color_view,
            &self.targets.depth_view,
            options.background,
        );

        let forward = camera.forward();
        let project_started = Instant::now();
        let mut opaque = LayerDraws::default();
        let mut translucent = LayerDraws::default();
        let mut drawn_pages = 0;
        for page in self.pages.values() {
            if page.last_wanted != self.selection.recomputes() {
                continue;
            }
            let drew_opaque = opaque.add(
                page,
                page.compact,
                page.fallback,
                &page.records.opaque,
                forward,
            );
            let drew_translucent = translucent.add(
                page,
                page.translucent.compact,
                page.translucent.fallback,
                &page.records.translucent,
                forward,
            );
            drawn_pages += u64::from(drew_opaque || drew_translucent);
        }
        self.vertex_buffer_binds = opaque.binds() + translucent.binds();
        let mut timings = crate::GpuStageTimings {
            project_us: elapsed_us(project_started),
            ..Default::default()
        };
        if let Some(timer) = &self.timer {
            backend::write_timestamp_marker(
                device,
                queue,
                &self.targets.color_view,
                timer,
                backend::TIMESTAMP_OPAQUE_BEGIN,
            );
        }
        let draw_started = Instant::now();
        let bundled = !opaque.compact.is_empty()
            && self.draw_bundles_enabled
            && self.opaque_bundle.draw(
                &self.context,
                &self.targets.color_view,
                &self.targets.depth_view,
                self.atlas.bind_group(options.texture_filter),
                &self.camera_bind_group,
                &self.region_uniforms,
                &self.face_shade_bind_group,
                self.compact_arena.buffer(),
                &opaque.compact,
            );
        if !opaque.compact.is_empty() && !bundled {
            backend::draw_compact_pages(
                device,
                queue,
                &self.targets.color_view,
                &self.targets.depth_view,
                self.atlas.bind_group(options.texture_filter),
                &self.camera_bind_group,
                &self.region_uniforms,
                &self.face_shade_bind_group,
                self.compact_arena.buffer(),
                &opaque.compact,
                self.context.compact_pipelines.as_ref(),
            );
        }
        if !opaque.fallback.is_empty() {
            backend::draw_instance_batches(
                device,
                queue,
                &self.targets.color_view,
                &self.targets.depth_view,
                &self.context.instance_pipeline,
                self.atlas.bind_group(options.texture_filter),
                &self.camera_bind_group,
                &[backend::InstanceBatch {
                    buffer: self.fallback_arena.buffer(),
                    ranges: &opaque.fallback,
                }],
            );
        }
        timings.draw_us = elapsed_us(draw_started);
        let overflow_started = Instant::now();
        let mut overflow = Vec::new();
        if let Some(ram) = &self.ram
            && missing_pages != 0
        {
            let visible = &self.page_cull.as_ref().expect("selected view").visible;
            for origin in visible.iter().copied().map(cull::page_origin) {
                if self.pages.contains_key(&origin) {
                    continue;
                }
                if let Some(records) = ram.get(&origin) {
                    missing_pages -= 1;
                    let draws = [&records.opaque, &records.translucent].iter().any(|l| {
                        l.compact_ranges
                            .iter()
                            .enumerate()
                            .chain(l.fallback_ranges.iter().enumerate())
                            .any(|(group, &(_, count))| {
                                count != 0 && instance::face_visible(group, forward)
                            })
                    });
                    if draws {
                        overflow.push((origin, records));
                    }
                }
            }
        }
        let mut streamed_bytes = 0;
        let mut cold = BTreeSet::new();
        if let Some(stream) = &self.stream
            && !overflow.is_empty()
        {
            let stats = depth::draw_opaque(
                self,
                stream,
                &mut overflow,
                &gpu_camera,
                forward,
                options.texture_filter,
                &mut cold,
            )?;
            streamed_bytes += stats.bytes;
            opaque.quads += stats.quads;
            opaque.cutout += stats.cutout;
            self.vertex_buffer_binds += stats.binds;
        }
        drawn_pages += overflow.len() as u64;
        timings.upload_us = elapsed_us(overflow_started);
        if let Some(timer) = &self.timer {
            for slot in [
                backend::TIMESTAMP_OPAQUE_END,
                backend::TIMESTAMP_TRANSLUCENT_BEGIN,
            ] {
                backend::write_timestamp_marker(
                    device,
                    queue,
                    &self.targets.color_view,
                    timer,
                    slot,
                );
            }
        }
        let translucent_started = Instant::now();
        if translucent.quads > 0
            || overflow
                .iter()
                .any(|(_, p)| p.translucent.record_bytes() > 0)
        {
            timings.wboit_used = true;
            require_wboit(true, self.context.wboit_supported, "GPU adapter")?;
            let wboit = self.targets.wboit.as_ref().expect("WBOIT supported");
            backend::clear_wboit_targets(device, queue, &wboit.accum_view, &wboit.reveal_view);
            if translucent.quads > 0 {
                let arenas = self
                    .translucent_arenas
                    .as_ref()
                    .expect("resident translucent arenas");
                residency_wboit::accumulate(
                    &self.context,
                    &self.targets,
                    self.atlas.bind_group(options.texture_filter),
                    &self.camera_bind_group,
                    &self.region_uniforms,
                    &self.face_shade_bind_group,
                    arenas.compact.buffer(),
                    arenas.fallback.buffer(),
                    &translucent.compact,
                    &translucent.fallback,
                );
            }
            if let Some(stream) = &self.stream
                && !overflow.is_empty()
            {
                let stats =
                    stream.draw_layer(self, &overflow, forward, options.texture_filter, true)?;
                streamed_bytes += stats.bytes;
                translucent.quads += stats.quads;
                self.vertex_buffer_binds += stats.binds;
            }
            backend::composite_wboit(
                device,
                queue,
                &self.targets.color_view,
                &self.context.wboit_composite_pipeline,
                &wboit.bind_group,
            );
        }
        timings.translucent_us = elapsed_us(translucent_started);
        // One extra submission, no wait: the resolve is read outside the frame.
        if let Some(stream) = &self.stream
            && let Some(segments) = stream.segments()
        {
            segments.resolve(device, queue);
        }
        if let Some(timer) = &self.timer {
            backend::write_timestamp_marker(
                device,
                queue,
                &self.targets.color_view,
                timer,
                backend::TIMESTAMP_TRANSLUCENT_END,
            );
            backend::resolve_timestamps(device, queue, timer);
            timer.read(device).map_err(RenderError::gpu)?;
            timings.gpu_time_source = "timestamp".to_string();
            timings.gpu_opaque_us = timer.elapsed_us(
                backend::TIMESTAMP_OPAQUE_BEGIN,
                backend::TIMESTAMP_OPAQUE_END,
            );
            timings.gpu_translucent_us = timer.elapsed_us(
                backend::TIMESTAMP_TRANSLUCENT_BEGIN,
                backend::TIMESTAMP_TRANSLUCENT_END,
            );
            timings.gpu_frame_us = timer.elapsed_us(
                backend::TIMESTAMP_OPAQUE_BEGIN,
                backend::TIMESTAMP_TRANSLUCENT_END,
            );
        }
        timings.total_us = elapsed_us(started);
        block_visibility::end_frame();
        if let Some(message) = backend::take_error(&self.context.errors) {
            atlas::clear_cache();
            return Err(RenderError::gpu(format!("GPU page draw failed: {message}")));
        }
        if let Some(ram) = &mut self.ram
            && ram.cold != cold
        {
            ram.cold = cold;
            self.blocked_at = None;
        }
        Ok(RenderStatistics {
            width: options.width,
            height: options.height,
            supersample: options.supersample,
            internal_width: self.width,
            internal_height: self.height,
            triangles: (opaque.quads + translucent.quads) * 2,
            opaque_triangles: (opaque.quads - opaque.cutout) * 2,
            cutout_triangles: opaque.cutout * 2,
            translucent_triangles: translucent.quads * 2,
            visible_quads: opaque.quads + translucent.quads,
            drawn_regions: drawn_pages,
            total_regions: desired_pages as u64,
            resident_pages: self.pages.len() as u64,
            loaded_pages: self.loaded_pages,
            evicted_pages: self.evicted_pages,
            missing_pages,
            host_cache_hits: self.host_cache.hits(),
            host_cache_misses: self.host_cache.misses(),
            host_cache_bytes: self.host_cache.bytes(),
            ram_geometry_bytes: self.ram.as_ref().map_or(0, |r| r.total_bytes()),
            ram_geometry_pages: self.ram.as_ref().map_or(0, |r| r.len() as u64),
            streamed_geometry_bytes: streamed_bytes,
            cache_upload_bytes: self.cache_upload_bytes,
            residency_select_us: self.select_us,
            residency_mesh_us: self.mesh_us,
            residency_upload_us: self.upload_us,
            selection_recomputes: self.selection.recomputes(),
            pages_total: self.page_cull.as_ref().map_or(0, |cull| cull.total),
            pages_frustum: self
                .page_cull
                .as_ref()
                .map_or(0, |cull| cull.frustum.len() as u64),
            pages_occluded: self
                .page_cull
                .as_ref()
                .map_or(0, |cull| (cull.frustum.len() - cull.visible.len()) as u64),
            pages_drawn: drawn_pages,
            backend_used: crate::RenderBackend::Gpu,
            gpu: timings,
            ..Default::default()
        })
    }
}
