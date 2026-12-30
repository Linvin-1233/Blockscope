//! Draw and read back frames from a resident session.
use super::*;

impl GpuFrameSession<'_> {
    /// Draw one frame without reading it back. The result stays in
    /// [`Self::frame_texture`] until the next frame.
    pub fn render_frame_no_readback(
        &mut self,
        options: &RenderOptions,
    ) -> Result<RenderStatistics, RenderError> {
        self.draw_frame_inner(options)
            .map_err(GpuFailure::into_error)
    }

    /// Wait for submitted GPU work to finish. This is the conservative timing
    /// hook for callers that do not have timestamp queries enabled yet. When
    /// timestamps are active, this also reads the most recent frame's resolve.
    pub fn wait_for_gpu(&self) -> Result<(), RenderError> {
        self.context
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(|_| ())
            .map_err(|error| RenderError::gpu(format!("GPU wait failed: {error}")))?;
        self.read_timestamps()
    }

    /// Collect the previous frame's timestamps if a frame is pending.
    fn read_timestamps(&self) -> Result<(), RenderError> {
        let Some(timer) = &self.timer else {
            return Ok(());
        };
        timer.read(&self.context).map_err(RenderError::gpu)
    }

    /// Read back the most recent frame using the session's base options.
    pub fn readback_frame(&self) -> Result<RenderOutput, RenderError> {
        self.readback_inner(&self.base_options)
            .map(|(rgba, _, _)| RenderOutput {
                width: self.base_options.width,
                height: self.base_options.height,
                rgba,
                statistics: self.base_statistics.clone(),
            })
            .map_err(GpuFailure::into_error)
    }

    /// Render one camera frame from the resident mesh.
    pub fn render_frame(&mut self, options: &RenderOptions) -> Result<RenderOutput, RenderError> {
        self.render_frame_inner(options)
            .map_err(GpuFailure::into_error)
    }

    fn render_frame_inner(&mut self, options: &RenderOptions) -> Result<RenderOutput, GpuFailure> {
        let mut statistics = self.draw_frame_inner(options)?;
        let (rgba, readback_us, resolve_us) = self.readback_inner(options)?;
        statistics.gpu.readback_us = readback_us;
        statistics.gpu.resolve_us = resolve_us;
        statistics.gpu.total_us = statistics
            .gpu
            .total_us
            .saturating_add(readback_us)
            .saturating_add(resolve_us);
        Ok(RenderOutput {
            width: options.width,
            height: options.height,
            rgba,
            statistics,
        })
    }

    fn draw_frame_inner(
        &mut self,
        options: &RenderOptions,
    ) -> Result<RenderStatistics, GpuFailure> {
        options.validate().map_err(GpuFailure::Unavailable)?;
        if options.internal_width() != self.width || options.internal_height() != self.height {
            return Err(GpuFailure::Unavailable(RenderError::invalid(
                "frame size must match the resident session",
            )));
        }
        if options.supersample != self.base_options.supersample {
            return Err(GpuFailure::Unavailable(RenderError::invalid(
                "frame supersample must match the resident session",
            )));
        }
        if options.lighting != self.base_options.lighting {
            return Err(GpuFailure::Unavailable(RenderError::invalid(
                "frame lighting must match the resident session",
            )));
        }
        // Collect the previous frame's GPU timestamps before this frame
        // overwrites the query set.
        self.read_timestamps().map_err(GpuFailure::Failed)?;

        let frame_started = Instant::now();
        let camera = Camera::new(&self.bounds, options).map_err(GpuFailure::Unavailable)?;
        let gpu_camera = super::super::camera_uniform_for_bounds_with_origin(
            &self.bounds,
            &camera,
            self.frame_origin,
        )
        .map_err(GpuFailure::Unavailable)?;
        self.context
            .queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&gpu_camera));

        let device = &self.context.device;
        let queue = &self.context.queue;
        backend::clear_targets(
            device,
            queue,
            &self.targets.color_view,
            &self.targets.depth_view,
            options.background,
        );
        if let Some(wboit) = self.targets.wboit.as_ref() {
            backend::clear_wboit_targets(device, queue, &wboit.accum_view, &wboit.reveal_view);
        }

        let (depth_min, depth_max) = super::super::depth_range_bounds(&self.bounds, &camera);
        let viewport = Viewport::new(self.width, self.height, depth_min, depth_max);

        let draw_started = Instant::now();
        let page_cull = self.cull_pages(&camera, options);
        let (visible_quads, drawn_regions) = if self.state_regions.is_some() {
            self.draw_state_regions(&camera, options.texture_filter, page_cull.as_ref())
        } else if self.regions.is_some() {
            self.draw_regions(&camera, options.texture_filter, page_cull.as_ref())
        } else {
            for batch in &self.batches {
                backend::draw_instances(
                    device,
                    queue,
                    &self.targets.color_view,
                    &self.targets.depth_view,
                    &self.context.mesh().instance_pipeline,
                    self.atlas.bind_group(options.texture_filter),
                    &self.camera_bind_group,
                    &batch.buffer,
                    batch.count as usize,
                );
            }
            (self.resident_quads, self.batches.len() as u64)
        };
        let draw_us = elapsed_us(draw_started);
        if let Some(message) = backend::take_error(&self.context.errors) {
            atlas::clear_cache();
            return Err(GpuFailure::Failed(RenderError::gpu(format!(
                "GPU resident draw failed: {message}"
            ))));
        }

        let mut statistics = self.base_statistics.clone();
        let region_count = self
            .state_regions
            .as_ref()
            .map_or_else(|| self.regions.as_ref().map_or(0, Vec::len), Vec::len);
        if region_count > 0 {
            statistics.visible_quads = visible_quads;
            statistics.drawn_regions = drawn_regions;
            statistics.total_regions = region_count as u64;
        }
        if let Some(cull) = &page_cull {
            statistics.pages_total = cull.total;
            statistics.pages_frustum = cull.frustum.len() as u64;
            statistics.pages_drawn = cull.visible.len() as u64;
            statistics.pages_occluded = statistics
                .pages_frustum
                .saturating_sub(statistics.pages_drawn);
        }
        let project_started = Instant::now();
        let project_us;
        let translucent_us;
        // Bracket the translucent work with timestamp markers so the
        // frame span covers both passes. The markers are no-ops offline.
        if let Some(timer) = &self.timer {
            backend::write_timestamp_marker(
                &self.context.device,
                &self.context.queue,
                &self.targets.color_view,
                timer.interactive_translucent_marker(backend::TIMESTAMP_TRANSLUCENT_BEGIN),
            );
        }
        if let Some(gpu) = &self.gpu_translucent {
            project_us = elapsed_us(project_started);
            let translucent_started = Instant::now();
            let Some(wboit) = self.targets.wboit.as_ref() else {
                return Err(GpuFailure::Failed(RenderError::gpu(
                    "instanced WBOIT is unavailable for this adapter",
                )));
            };
            let (Some(pipelines), Some(fallback_pipeline), Some(face_shade_bind_group)) = (
                self.context.mesh().compact_wboit_pipelines.as_ref(),
                self.context.mesh().instance_wboit_pipeline.as_ref(),
                self.face_shade_bind_group.as_ref(),
            ) else {
                return Err(GpuFailure::Failed(RenderError::gpu(
                    "compact WBOIT pipelines are unavailable",
                )));
            };
            let forward = camera.forward();
            let mut draws: Vec<(usize, Vec<backend::CompactRange>)> = Vec::new();
            let mut visible_translucent = 0u64;
            for (index, region) in gpu.regions.iter().enumerate() {
                if !region_visible(&region.bounds, &camera, self.width, self.height) {
                    continue;
                }
                let mut ranges = Vec::with_capacity(compact::COMPACT_FACE_GROUPS);
                for (group, &(first, count)) in region.ranges.iter().enumerate() {
                    if count == 0 || !instance::face_visible(group, forward) {
                        continue;
                    }
                    ranges.push(backend::CompactRange {
                        first,
                        count,
                        group,
                    });
                    visible_translucent = visible_translucent.saturating_add(u64::from(count));
                }
                if ranges.is_empty() {
                    continue;
                }
                draws.push((index, ranges));
            }
            let fallback_visible = gpu.fallback.as_ref().map_or(0u64, |fallback| {
                fallback
                    .ranges
                    .iter()
                    .enumerate()
                    .filter(|(group, (_, count))| {
                        *count != 0 && instance::face_visible(*group, forward)
                    })
                    .map(|(_, (_, count))| u64::from(*count))
                    .sum()
            });
            visible_translucent = visible_translucent.saturating_add(fallback_visible);
            // Translucent regions are counted alongside the opaque ones in
            // `visible_quads` and `drawn_regions` so the culling statistics
            // describe the whole frame, as the sorted path's do.
            statistics.visible_quads = statistics.visible_quads.saturating_add(visible_translucent);
            statistics.drawn_regions = statistics.drawn_regions.saturating_add(draws.len() as u64);
            statistics.total_regions = statistics
                .total_regions
                .saturating_add(gpu.regions.len() as u64);
            backend::draw_compact_regions_wboit(
                device,
                queue,
                &wboit.accum_view,
                &wboit.reveal_view,
                &self.targets.depth_view,
                self.atlas.bind_group(options.texture_filter),
                &self.camera_bind_group,
                &gpu.region_uniforms,
                face_shade_bind_group,
                &gpu.regions,
                &draws,
                pipelines,
                fallback_pipeline,
                gpu.fallback.as_ref(),
                forward,
            );
            backend::composite_wboit(
                device,
                queue,
                &self.targets.color_view,
                &self.context.mesh().wboit_composite_pipeline,
                &wboit.bind_group,
            );
            statistics.translucent_triangles = statistics
                .translucent_triangles
                .saturating_add(visible_translucent.saturating_mul(2));
            statistics.triangles = statistics
                .triangles
                .saturating_add(visible_translucent.saturating_mul(2));
            translucent_us = elapsed_us(translucent_started);
        } else if let Some(translucent) = &self.translucent {
            let mut triangles = Vec::new();
            let mut store = TranslucentStore::new(depth_min, depth_max);
            translucent.project(
                &camera,
                &mut statistics,
                &mut triangles,
                &mut store.parallel,
            );
            if let Err(error) = store.push_many(triangles) {
                return Err(draw::temp_storage_failure(error));
            }
            let parts = match store.finish() {
                Ok(parts) => parts,
                Err(error) => return Err(draw::temp_storage_failure(error)),
            };
            project_us = elapsed_us(project_started);

            let translucent_started = Instant::now();
            draw::draw_parts(
                &self.context,
                &self.atlas,
                &self.targets.color_view,
                &self.targets.depth_view,
                self.targets.wboit.as_ref(),
                &viewport,
                options.texture_filter,
                parts,
            )?;
            if let Some(wboit) = self.targets.wboit.as_ref() {
                backend::composite_wboit(
                    device,
                    queue,
                    &self.targets.color_view,
                    &self.context.mesh().wboit_composite_pipeline,
                    &wboit.bind_group,
                );
            }
            translucent_us = elapsed_us(translucent_started);
        } else {
            project_us = 0;
            translucent_us = 0;
        }
        if let Some(timer) = &self.timer {
            // The opaque pass records no timestamps when all its draws are culled.
            let first_slot = if visible_quads == 0 {
                backend::TIMESTAMP_TRANSLUCENT_BEGIN
            } else {
                backend::TIMESTAMP_OPAQUE_BEGIN
            };
            timer
                .finish_frame(
                    &self.context,
                    &self.targets.color_view,
                    first_slot,
                    timer.interactive_translucent_marker(backend::TIMESTAMP_TRANSLUCENT_END),
                )
                .map_err(|error| GpuFailure::Failed(RenderError::gpu(error)))?;
        }
        if let Some(message) = backend::take_error(&self.context.errors) {
            atlas::clear_cache();
            return Err(GpuFailure::Failed(RenderError::gpu(format!(
                "GPU translucent draw failed: {message}"
            ))));
        }

        let mut timings = if self.frames_rendered == 0 {
            self.setup_timings.clone()
        } else {
            GpuStageTimings {
                wboit_used: self.setup_timings.wboit_used,
                ..Default::default()
            }
        };
        timings.project_us = project_us;
        timings.draw_us = draw_us;
        timings.translucent_us = translucent_us;
        timings.total_us = elapsed_us(frame_started);
        // GPU time comes from the previous frame's resolve, which was read at
        // the start of this frame. The first frame has no measurement yet.
        if let Some(timer) = &self.timer {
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
        self.frames_rendered += 1;
        statistics.gpu = timings;
        Ok(statistics)
    }

    /// Page culling for one frame over the pages the mesh drew geometry for.
    /// `None` without a page graph.
    ///
    /// The frustum test is the same projected-box test regions use, applied
    /// to each 16^3 page, so it is an intersects-viewport test as the search
    /// requires. A camera with neither target nor zoom frames the whole
    /// scene and skips occlusion: every frustum page is drawn.
    fn cull_pages(&self, camera: &Camera, options: &RenderOptions) -> Option<cull::PageCull> {
        let graph = self.page_graph.as_ref()?;
        // An intersects-viewport test on the page box, evaluated for any
        // page including air: the search travels through air outside the
        // mesh pages, so this must stay geometric.
        let intersects_viewport = |page: [i32; 3]| {
            region_visible(&cull::page_bounds(page), camera, self.width, self.height)
        };
        let auto_fit = options.camera_target.is_none() && options.camera_zoom.is_none();
        let target = options.camera_target.unwrap_or_else(|| {
            std::array::from_fn(|axis| {
                (self.bounds.min[axis] as f64 + self.bounds.max_exclusive[axis] as f64) * 0.5
            })
        });
        Some(cull::page_cull(
            graph,
            camera,
            target,
            &self.bounds,
            auto_fit,
            &self.mesh_pages,
            &intersects_viewport,
        ))
    }

    /// Whether every page of resident region `index` is occluded. A region
    /// with no known pages, or any page the graph does not know, is drawn.
    fn region_occluded(&self, index: usize, cull: Option<&cull::PageCull>) -> bool {
        let Some(cull) = cull else {
            return false;
        };
        let Some(pages) = self.region_pages.get(index) else {
            return false;
        };
        !pages.is_empty() && pages.iter().all(|page| cull.is_occluded(*page))
    }

    /// Draw only regions inside the orthographic viewport, only face groups
    /// that can be front-facing, and skip regions whose every page the
    /// occlusion search rejected. Compact regions use one vertex buffer and
    /// one dynamic uniform offset per region, then one draw per visible face
    /// group. The fallback buffer is drawn once after the regions with the
    /// full-record pipeline. Returns `(visible_quads, drawn_regions)`.
    fn draw_regions(
        &self,
        camera: &Camera,
        texture_filter: blockscope_material::TextureFilter,
        cull: Option<&cull::PageCull>,
    ) -> (u64, u64) {
        let Some(regions) = &self.regions else {
            return (0, 0);
        };
        let Some(region_uniforms) = &self.region_uniforms else {
            return (0, 0);
        };
        let Some(face_shade_bind_group) = &self.face_shade_bind_group else {
            return (0, 0);
        };
        let forward = camera.forward();
        let mut visible_quads = 0u64;
        let mut drawn_regions = 0u64;

        // Collect visible ranges first so the pass records every draw into
        // one encoder. Each range carries its face group so the loop can
        // select the matching compact pipeline.
        type RegionDraw = (usize, Vec<backend::CompactRange>);
        let mut draws: Vec<RegionDraw> = Vec::new();
        for (index, region) in regions.iter().enumerate() {
            if !region_visible(&region.bounds, camera, self.width, self.height) {
                continue;
            }
            if self.region_occluded(index, cull) {
                continue;
            }
            let mut ranges = Vec::with_capacity(compact::COMPACT_FACE_GROUPS);
            for (group, &(first, count)) in region.compact_ranges.iter().enumerate() {
                if count == 0 || !instance::face_visible(group, forward) {
                    continue;
                }
                ranges.push(backend::CompactRange {
                    first,
                    count,
                    group,
                });
                visible_quads = visible_quads.saturating_add(u64::from(count));
            }
            if ranges.is_empty() {
                continue;
            }
            draws.push((index, ranges));
            drawn_regions += 1;
        }

        let fallback_visible = self.fallback.as_ref().map_or(0u64, |fallback| {
            fallback
                .ranges
                .iter()
                .enumerate()
                .filter(|(group, (_, count))| {
                    *count != 0 && instance::face_visible(*group, forward)
                })
                .map(|(_, (_, count))| u64::from(*count))
                .sum()
        });
        visible_quads = visible_quads.saturating_add(fallback_visible);
        if draws.is_empty() && fallback_visible == 0 {
            return (visible_quads, drawn_regions);
        }

        backend::draw_compact_regions(
            &self.context.device,
            &self.context.queue,
            &self.targets.color_view,
            &self.targets.depth_view,
            self.atlas.bind_group(texture_filter),
            &self.camera_bind_group,
            region_uniforms,
            face_shade_bind_group,
            regions,
            &draws,
            self.context.mesh().compact_pipelines.as_ref(),
            &self.context.mesh().instance_pipeline,
            self.fallback.as_ref(),
            forward,
            self.timer.as_ref(),
        );
        (visible_quads, drawn_regions)
    }

    /// Draw the block-state layout: frustum-visible regions only, skipping
    /// regions whose every page the occlusion search rejected; one draw per
    /// (region, state run, face group), then the fallback arena. Returns
    /// `(visible_quads, drawn_regions)` where visible quads counts every
    /// quad the runs could emit before the shader's per-quad rejection.
    fn draw_state_regions(
        &self,
        camera: &Camera,
        texture_filter: blockscope_material::TextureFilter,
        cull: Option<&cull::PageCull>,
    ) -> (u64, u64) {
        let Some(regions) = &self.state_regions else {
            return (0, 0);
        };
        let (Some(region_uniforms), Some(face_shade_bind_group), Some(state_buffers)) = (
            &self.region_uniforms,
            &self.face_shade_bind_group,
            &self.state_buffers,
        ) else {
            return (0, 0);
        };
        let forward = camera.forward();
        let mut visible_quads = 0u64;
        let mut drawn_regions = 0u64;
        let mut draws: Vec<(usize, Vec<backend::StateRun>)> = Vec::new();
        for (index, region) in regions.iter().enumerate() {
            if !region_visible(&region.bounds, camera, self.width, self.height) {
                continue;
            }
            if self.region_occluded(index, cull) {
                continue;
            }
            // Every run contributes all its quads; the shader rejects the
            // ones outside the pipeline's face group.
            for run in &region.runs {
                visible_quads = visible_quads.saturating_add(u64::from(run.count * run.quads));
            }
            draws.push((index, region.runs.clone()));
            drawn_regions += 1;
        }
        let fallback_visible = self.fallback.as_ref().map_or(0u64, |fallback| {
            fallback
                .ranges
                .iter()
                .enumerate()
                .filter(|(group, (_, count))| {
                    *count != 0 && instance::face_visible(*group, forward)
                })
                .map(|(_, (_, count))| u64::from(*count))
                .sum()
        });
        visible_quads = visible_quads.saturating_add(fallback_visible);
        if draws.is_empty() && fallback_visible == 0 {
            return (visible_quads, drawn_regions);
        }

        backend::draw_instanced_regions(
            &self.context.device,
            &self.context.queue,
            &self.targets.color_view,
            &self.targets.depth_view,
            self.atlas.bind_group(texture_filter),
            &self.camera_bind_group,
            &region_uniforms.bind_group,
            region_uniforms.stride,
            face_shade_bind_group,
            &state_buffers.bind_group,
            regions,
            &draws,
            self.context.mesh().instanced_pipelines.as_ref(),
            &self.context.mesh().instance_pipeline,
            self.fallback.as_ref(),
            forward,
            self.timer.as_ref(),
        );
        (visible_quads, drawn_regions)
    }

    fn readback_inner(&self, options: &RenderOptions) -> Result<(Vec<u8>, u64, u64), GpuFailure> {
        let device = &self.context.device;
        let queue = &self.context.queue;
        let readback_started = Instant::now();
        let mut resolve_us = 0;
        let rgba = backend::read_back(
            device,
            queue,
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
        )?;
        let readback_us = elapsed_us(readback_started).saturating_sub(resolve_us);
        Ok((rgba, readback_us, resolve_us))
    }

    /// Render a sequence of cameras in order. This is the frame loop the video
    /// encoder consumes; each frame reuses the resident opaque/cutout buffers.
    pub fn render_frames<F>(
        &mut self,
        frames: &[RenderOptions],
        mut sink: F,
    ) -> Result<(), RenderError>
    where
        F: FnMut(usize, RenderOutput) -> Result<(), RenderError>,
    {
        for (index, frame) in frames.iter().enumerate() {
            let output = self.render_frame(frame)?;
            sink(index, output)?;
        }
        Ok(())
    }
}
