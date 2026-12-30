use super::super::block_visibility;
use super::super::residency_encode::LayerRecords;
use super::super::{camera_uniform_for_bounds_with_origin, residency_wboit};
use super::super::{instance, residency_alloc::Allocation, residency_fallback::FallbackAllocation};
use super::*;

#[derive(Default)]
pub(super) struct LayerDraws {
    pub(super) compact: Vec<(usize, Vec<backend::CompactRange>)>,
    pub(super) fallback: Vec<residency_wboit::Range>,
    pub(super) shared: visibility::Draws,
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
        visible: &[bool; instance::FACE_GROUP_COUNT],
    ) -> bool {
        let before = self.quads;
        if let Some(allocation) = compact {
            let base = (allocation.offset / COMPACT_STRIDE) as u32;
            let mut ranges = Vec::with_capacity(COMPACT_FACE_GROUPS);
            for (group, &(first, count)) in records.compact_ranges.iter().enumerate() {
                if count == 0 || !visible[group] {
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
            let base = allocation.first;
            for (group, &(first, count)) in records.fallback_ranges.iter().enumerate() {
                if count == 0 || !visible[group] {
                    continue;
                }
                self.fallback.push(residency_wboit::Range {
                    first: base + first,
                    count,
                    bank: records.fallback.bank(),
                });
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

pub(super) struct DrawPlan {
    visible: [bool; instance::FACE_GROUP_COUNT],
    opaque: LayerDraws,
    translucent: LayerDraws,
    drawn_pages: u64,
    binds: u64,
    commands: Option<indirect::Commands>,
}

impl DrawPlan {
    fn build(
        session: &PageResidencySession<'_>,
        visible: [bool; instance::FACE_GROUP_COUNT],
        indirect: bool,
    ) -> Self {
        let mut opaque = LayerDraws::default();
        let mut translucent = LayerDraws::default();
        let mut drawn_pages = 0;
        let shared = session.store().is_some();
        for (&origin, page) in &session.pages {
            if page.last_wanted != session.selection.recomputes() {
                continue;
            }
            if shared {
                let solid =
                    opaque
                        .shared
                        .add(session, origin, &page.records.opaque, false, &visible);
                let glass = translucent.shared.add(
                    session,
                    origin,
                    &page.records.translucent,
                    true,
                    &visible,
                );
                drawn_pages += u64::from(solid || glass);
                continue;
            }
            let drew_opaque = opaque.add(
                page,
                page.compact,
                page.fallback,
                &page.records.opaque,
                &visible,
            );
            let drew_translucent = translucent.add(
                page,
                page.translucent.compact,
                page.translucent.fallback,
                &page.records.translucent,
                &visible,
            );
            drawn_pages += u64::from(drew_opaque || drew_translucent);
        }
        let binds = if shared {
            for layer in [&mut opaque, &mut translucent] {
                layer.quads = layer.shared.quads;
                layer.cutout = layer.shared.cutout;
            }
            u64::from(opaque.quads != 0) + u64::from(translucent.quads != 0)
        } else {
            opaque.binds() + translucent.binds()
        };
        let commands = if indirect {
            indirect::Commands::new(session, &opaque, &translucent)
        } else {
            None
        };
        if commands.is_some() {
            // The GPU now owns these ranges. Retain only the frame counters.
            for layer in [&mut opaque, &mut translucent] {
                layer.compact = Vec::new();
                layer.fallback = Vec::new();
            }
        }
        Self {
            visible,
            opaque,
            translucent,
            drawn_pages,
            binds,
            commands,
        }
    }
}

impl PageResidencySession<'_> {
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
        let result = self.draw_inner(options);
        // Ranges are reserved as the batch is assembled. On an interrupted
        // upload their data may not have reached the queue.
        if result.is_err() {
            self.retained = None;
        }
        result
    }

    pub(super) fn frame_camera(&mut self, options: &RenderOptions) -> Result<Camera, RenderError> {
        options.validate()?;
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
        Ok(camera)
    }

    fn draw_inner(&mut self, options: &RenderOptions) -> Result<RenderStatistics, RenderError> {
        let started = Instant::now();
        let camera = self.frame_camera(options)?;
        block_visibility::begin_frame();
        if let Some(diagnostics) = &mut self.upload_diagnostics {
            diagnostics.begin_frame();
        }
        // Per-frame attribution counters; they never change what is submitted.
        if let Some(stream) = &self.stream {
            stream.reset_diag();
            if let Some(segments) = stream.segments() {
                segments.reset();
            }
        }
        let previous_count = self.pages.len();
        let (desired_pages, mut missing_pages) = self.prepare_pages(&camera, options)?;
        let forward = camera.forward();
        let visible = std::array::from_fn(|group| instance::face_visible(group, forward));
        let shared = self.store().is_some();
        if missing_pages != 0 && !shared {
            self.prepare_reuse(previous_count)?;
        }
        let gpu_camera =
            camera_uniform_for_bounds_with_origin(&self.bounds, &camera, self.frame_origin)?;
        self.context
            .queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&gpu_camera));
        if let Some(timer) = &self.timer {
            backend::write_timestamp_marker(
                &self.context.device,
                &self.context.queue,
                &self.targets.color_view,
                timer.timestamp_writes(Some(backend::TIMESTAMP_OPAQUE_BEGIN), None),
            );
        }
        self.seed_visibility(&gpu_camera, forward, missing_pages);
        // The prepass reads immutable bounds and rectangles. Host writes and
        // retained range promotions can proceed while it runs.
        if !shared
            && self.ram.is_some()
            && self
                .draw_plan
                .as_ref()
                .is_none_or(|plan| plan.visible != visible)
        {
            self.populate_visible(&visible)?;
        }
        // A newly complete view can still promote the previous frame's
        // overflow. Release unused ranges only after those copies are queued.
        if missing_pages == 0 {
            self.retained = None;
        }
        // A non-overview view still expands the same records, but cannot
        // use the prepass or reuse a previous camera's coverage.
        let visibility = self
            .visibility
            .as_ref()
            .filter(|v| shared || v.submitted.is_some());
        let device = &self.context.device;
        let queue = &self.context.queue;
        backend::clear_targets(
            device,
            queue,
            &self.targets.color_view,
            &self.targets.depth_view,
            options.background,
        );

        let project_started = Instant::now();
        let reusable = missing_pages == 0 && self.draw_bundles_enabled;
        let indirect =
            visibility.is_none() && (reusable || (self.ram.is_some() && self.draw_bundles_enabled));
        // prepare_pages invalidates on a selection change, before any arena can
        // grow or a slot can be reused. Camera and atlas are bound live below.
        let mut plan = self
            .draw_plan
            .take()
            .filter(|plan| plan.visible == visible)
            // Partial selections still benefit from indexed multi-draw. Rebuild
            // their command buffer each frame: admission may have reused slots.
            .unwrap_or_else(|| DrawPlan::build(self, visible, indirect));
        let opaque = &mut plan.opaque;
        let translucent = &mut plan.translucent;
        let mut drawn_pages = plan.drawn_pages;
        self.vertex_buffer_binds = plan.binds;
        let mut timings = crate::GpuStageTimings {
            project_us: elapsed_us(project_started),
            ..Default::default()
        };
        let draw_started = Instant::now();
        let table = self
            .stream
            .as_ref()
            .and_then(|stream| stream.table.as_ref());
        if let Some(v) = visibility {
            v.resident(
                self,
                self.atlas.bind_group(options.texture_filter),
                opaque,
                false,
            );
        } else if let Some(commands) = &plan.commands {
            if opaque.quads > 0 {
                commands.draw(self, self.atlas.bind_group(options.texture_filter), false);
            }
        } else {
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
                    self.context.mesh().compact_pipelines.as_ref(),
                );
            }
            if !opaque.fallback.is_empty() {
                residency_wboit::draw(
                    &self.context,
                    &self.targets,
                    self.atlas.bind_group(options.texture_filter),
                    &self.camera_bind_group,
                    None,
                    self.fallback_arena.buffer(),
                    &opaque.fallback,
                    table,
                    false,
                );
            }
        }
        timings.draw_us = elapsed_us(draw_started);
        let overflow_started = Instant::now();
        let mut overflow = Vec::new();
        if let Some(v) = self.active_visibility() {
            missing_pages -= v.resolved;
        } else if let Some(ram) = &self.ram
            && missing_pages != 0
        {
            let visible = &self.page_cull.as_ref().expect("selected view").visible;
            for origin in visible.iter().copied().map(cull::page_origin) {
                if self.pages.contains_key(&origin) {
                    continue;
                }
                if let Some(records) = ram.get(&origin) {
                    missing_pages -= 1;
                    if depth::has_draws(records, forward) {
                        overflow.push((origin, records));
                    }
                }
            }
        }
        let mut streamed_bytes = 0;
        let mut stream_demand = 0;
        let mut stream_binds = 0;
        let mut cold = BTreeSet::new();
        if let Some(stream) = &self.stream
            && (self.active_visibility().is_some() || !overflow.is_empty())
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
            stream_demand += stats.demand;
            opaque.quads += stats.quads;
            opaque.cutout += stats.cutout;
            drawn_pages += overflow.len() as u64;
            stream_binds += stats.binds;
        }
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
                    timer.timestamp_writes(Some(slot), None),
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
                if let Some(v) = visibility {
                    v.resident(
                        self,
                        self.atlas.bind_group(options.texture_filter),
                        translucent,
                        true,
                    );
                } else if let Some(commands) = &plan.commands {
                    commands.draw(self, self.atlas.bind_group(options.texture_filter), true);
                } else {
                    let arenas = self
                        .translucent_arenas
                        .as_ref()
                        .expect("resident translucent arenas");
                    residency_wboit::draw(
                        &self.context,
                        &self.targets,
                        self.atlas.bind_group(options.texture_filter),
                        &self.camera_bind_group,
                        Some(residency_wboit::CompactDraws {
                            origins: &self.region_uniforms,
                            shades: &self.face_shade_bind_group,
                            buffer: arenas.compact.buffer(),
                            draws: &translucent.compact,
                        }),
                        arenas.fallback.buffer(),
                        &translucent.fallback,
                        table,
                        true,
                    );
                }
            }
            if let Some(stream) = &self.stream
                && !overflow.is_empty()
            {
                let stats = stream.draw_layer(
                    self,
                    &overflow,
                    forward,
                    options.texture_filter,
                    true,
                    None,
                )?;
                streamed_bytes += stats.bytes;
                stream_demand += stats.demand;
                translucent.quads += stats.quads;
                stream_binds += stats.binds;
            }
            backend::composite_wboit(
                device,
                queue,
                &self.targets.color_view,
                &self.context.mesh().wboit_composite_pipeline,
                &wboit.bind_group,
            );
        }
        self.stream_demand = stream_demand;
        self.vertex_buffer_binds += stream_binds;
        timings.translucent_us = elapsed_us(translucent_started);
        // Stream segment timings are read outside the frame.
        if let Some(stream) = &self.stream
            && let Some(segments) = stream.segments()
        {
            segments.resolve(device, queue);
        }
        if let Some(timer) = &self.timer {
            timer
                .finish_frame(
                    &self.context,
                    &self.targets.color_view,
                    backend::TIMESTAMP_OPAQUE_BEGIN,
                    timer.timestamp_writes(Some(backend::TIMESTAMP_TRANSLUCENT_END), None),
                )
                .map_err(RenderError::gpu)?;
            timer.read(&self.context).map_err(RenderError::gpu)?;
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
        if let Some(diagnostics) = &mut self.upload_diagnostics {
            diagnostics.end_frame();
        }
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
        let statistics = RenderStatistics {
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
        };
        if reusable {
            self.draw_plan = Some(plan);
        }
        Ok(statistics)
    }
}
