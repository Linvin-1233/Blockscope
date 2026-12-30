use super::*;

impl PageResidencySession<'_> {
    pub(super) fn prepare_pages(
        &mut self,
        camera: &Camera,
        options: &RenderOptions,
    ) -> Result<(usize, u64), RenderError> {
        let frame_started = Instant::now();
        self.cache_upload_bytes = 0;
        let auto_fit = options.camera_target.is_none() && options.camera_zoom.is_none();
        let previous = self.selection.recomputes();
        let selection = self.selection.select(
            camera,
            auto_fit,
            &SelectionInputs {
                page_graph: self
                    .page_graph
                    .get_or_init(|| PageGraph::from_drawable(self.scene, &self.drawable)),
                drawable: &self.drawable,
                bounds: &self.bounds,
                width: self.width,
                height: self.height,
            },
        );
        let last_cull = self.page_cull.replace(selection.cull.clone());
        let desired = &selection.desired;
        let desired_set = &selection.desired_set;
        let stamp = self.selection.recomputes();
        // Complete selections draw in page order, not admission order. Even
        // after a fresh frustum search, equal visible sets keep the same slots.
        if self.draw_plan.is_some()
            && (previous == stamp
                || last_cull.is_some_and(|last| last.visible == selection.cull.visible))
        {
            if previous != stamp {
                for page in self.pages.values_mut() {
                    if page.last_wanted == previous {
                        page.last_wanted = stamp;
                    }
                }
            }
            self.select_us = elapsed_us(frame_started);
            self.mesh_us = 0;
            self.upload_us = 0;
            return Ok((desired.len(), 0));
        }
        // Release cached origin bindings and command storage before eviction
        // or growth. A partial selection never retains a plan.
        self.draw_plan = None;
        let mut stale = Vec::new();
        let mut resident_desired = 0;
        for (origin, page) in &mut self.pages {
            if previous != stamp && desired_set.contains(origin) {
                page.last_wanted = stamp;
            }
            resident_desired += u64::from(page.last_wanted == stamp);
            if page.last_wanted != stamp
                || self
                    .ram
                    .as_ref()
                    .is_some_and(|ram| ram.cold.contains(origin))
            {
                stale.push((page.last_wanted, *origin));
            }
        }
        stale.sort_unstable_by(|a, b| b.cmp(a));
        let mut origins_dirty = false;
        self.select_us = elapsed_us(frame_started);
        let missing = desired.len() as u64 - resident_desired;
        if missing == 0 || self.blocked_at == Some(stamp) {
            self.mesh_us = 0;
            self.upload_us = 0;
            return Ok((desired.len(), missing));
        }
        let mut mesh_us = 0u64;
        let mut upload_us = 0u64;

        let mut loaded_this_frame = 0u64;
        let batch_started = Instant::now();
        'load: for origin in desired.iter() {
            if self.pages.contains_key(origin)
                || self
                    .ram
                    .as_ref()
                    .is_some_and(|ram| ram.cold.contains(origin))
            {
                continue;
            }
            if loaded_this_frame >= self.pages_per_frame as u64
                || (loaded_this_frame > 0
                    && self
                        .load_time
                        .is_some_and(|limit| batch_started.elapsed() >= limit))
            {
                break;
            }
            if stale.is_empty()
                && (self.bytes >= self.max_bytes || self.pages.len() >= self.max_pages)
            {
                break;
            }
            let mesh_started = Instant::now();
            let records = if let Some(ram) = &self.ram {
                let Some(records) = ram.get(origin) else {
                    continue;
                };
                Arc::clone(&records.records)
            } else if let Some(records) = self.host_cache.take(*origin) {
                records
            } else {
                let page = self.mesher.build_page(*origin)?;
                let records = Arc::new(encode_page(&page, options, self.frame_origin, SLOT_QUADS));
                mesh_us += elapsed_us(mesh_started);
                records
            };
            let upload_started = Instant::now();

            let has_translucent = records.translucent.record_bytes() > 0;
            if has_translucent && !self.context.wboit_supported {
                let adapter = super::super::adapter_info()
                    .map_or_else(|| "unknown adapter".to_string(), |info| info.name);
                require_wboit(has_translucent, self.context.wboit_supported, &adapter)?;
            }
            let Some(charge) = charged_bytes(&records.opaque)
                .zip(charged_bytes(&records.translucent))
                .map(|(opaque, translucent)| opaque + translucent)
            else {
                break;
            };
            if charge > self.max_bytes {
                break;
            }
            while self.pages.len() >= self.max_pages || charge > self.max_bytes - self.bytes {
                let Some((_, victim)) = stale.pop() else {
                    break;
                };
                self.evict_page(victim);
            }
            if self.pages.len() >= self.max_pages || charge > self.max_bytes - self.bytes {
                break;
            }
            if has_translucent && self.translucent_arenas.is_none() {
                let mut arenas = LayerArenas::new(&self.context)?;
                arenas.fallback.indexed_only = self.fallback_arena.indexed_only;
                self.opening_capacity += arenas.capacity();
                self.translucent_arenas = Some(arenas);
            }
            let (opaque, translucent) = loop {
                if let Some(layers) = self.try_allocate(&records)? {
                    break layers;
                }
                // A free byte count alone does not guarantee a contiguous
                // fallback range or an available compact size class.
                let Some((_, victim)) = stale.pop() else {
                    break 'load;
                };
                self.evict_page(victim);
            };
            self.bytes += opaque.bytes() + translucent.bytes();
            self.fallback_bytes += opaque.fallback.map_or(0, |a| a.len);
            let LayerAllocation { compact, fallback } = opaque;

            // Every resident page takes a uniform slot for its origin,
            // whatever its records took. Grow the slot list when empty.
            if self.free_uniforms.is_empty() {
                self.grow_uniforms()?;
            }
            let uniform = self.free_uniforms.pop().expect("free_uniforms non-empty");
            let [x, y, z] = super::super::instance::page_offset(*origin, self.frame_origin);
            self.region_origins[uniform] = [x, y, z, 0.0];
            origins_dirty = true;

            let mut page = CachedPage {
                last_wanted: stamp,
                ready_faces: 0,
                compact,
                uniform,
                fallback,
                translucent,
                records,
            };
            if self.retained.is_none() && self.store().is_none() {
                self.cache_upload_bytes +=
                    self.populate_page(*origin, &page, u8::MAX, &mut None)?;
                page.ready_faces = u8::MAX;
            }
            self.pages.insert(*origin, page);
            self.loaded_pages += 1;
            loaded_this_frame += 1;
            upload_us += elapsed_us(upload_started);
        }
        self.mesh_us = mesh_us;
        self.upload_us = upload_us;
        if loaded_this_frame == 0 {
            self.blocked_at = Some(stamp);
        }

        if origins_dirty && self.store().is_none() {
            if let Some(diagnostics) = &mut self.upload_diagnostics {
                diagnostics
                    .origins(self.region_origins.len() as u64 * self.region_uniforms.stride as u64);
            }
            self.region_uniforms = frame::build_region_uniforms(
                &self.context.device,
                &self.context,
                &self.region_origins,
                "blockscope page origins",
            );
        }

        // RAM-backed cache admissions can evict a wanted but hidden page.
        let missing = if self.ram.is_some() {
            desired.len() as u64
                - self
                    .pages
                    .values()
                    .filter(|page| page.last_wanted == stamp)
                    .count() as u64
        } else {
            (desired.len() as u64)
                .saturating_sub(resident_desired)
                .saturating_sub(loaded_this_frame)
        };
        Ok((desired.len(), missing))
    }

    fn evict_page(&mut self, origin: [i32; 3]) {
        if let Some(page) = self.pages.remove(&origin) {
            if let Some(diagnostics) = &mut self.upload_diagnostics {
                if page.record_bytes() != 0 {
                    diagnostics.evicted(origin, false);
                }
                if page.records.translucent.record_bytes() != 0 {
                    diagnostics.evicted(origin, true);
                }
            }
            self.bytes = self.bytes.saturating_sub(page.bytes());
            if let Some(allocation) = page.compact {
                self.compact_arena.free(allocation);
            }
            if let Some(allocation) = page.fallback {
                self.fallback_bytes = self.fallback_bytes.saturating_sub(allocation.len);
                self.fallback_arena.free(allocation);
            }
            if let Some(arenas) = &mut self.translucent_arenas {
                arenas.free(page.translucent);
            }
            // Keep the free list highest-first so `pop` hands out the lowest.
            let index = self
                .free_uniforms
                .partition_point(|free| *free > page.uniform);
            self.free_uniforms.insert(index, page.uniform);
            // The records outlive the eviction in host memory so a revisit
            // uploads them instead of meshing. The `Arc` moves; nothing is
            // copied. A zero-byte cache drops them here, as before.
            if self.ram.is_none() {
                self.host_cache.insert(origin, page.records);
            }
            self.evicted_pages += 1;
        }
    }

    /// Add `UNIFORM_INCREMENT` region uniform slots and rebuild the uniform
    /// buffer. Called when every slot is held by a resident page.
    fn grow_uniforms(&mut self) -> Result<(), RenderError> {
        let new_count = self.region_origins.len() + UNIFORM_INCREMENT;
        self.region_origins.resize(new_count, [0.0; 4]);
        self.free_uniforms
            .extend((new_count - UNIFORM_INCREMENT..new_count).rev());
        self.region_uniforms = frame::build_region_uniforms(
            &self.context.device,
            &self.context,
            &self.region_origins,
            "blockscope page origins",
        );
        Ok(())
    }

    fn try_allocate(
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
        // Allocation decisions use logical capacity. The transient copy peak
        // must count the other layer's physical buffer, not its logical slots.
        let glass_savings = self.translucent_arenas.as_ref().map_or(0, |arenas| {
            arenas.fallback.capacity() - arenas.fallback.buffer().size()
        });
        // Preserve the exact slot and victim choices, including the logical
        // growth ceiling. Both layers fetch from the same immutable storage.
        let backing = self.store().is_none().then_some(&*self.context);
        let Some(opaque) = allocate_layer(
            backing,
            &mut self.compact_arena,
            &mut self.fallback_arena,
            &records.opaque,
            remaining,
            ceiling.saturating_sub(translucent_capacity),
            self.ram.is_some().then_some(|slack| {
                reuse::fit_working_set(
                    &mut self.visibility,
                    &mut self.retained,
                    slack + glass_savings,
                );
            }),
        )?
        else {
            return Ok(None);
        };
        if records.translucent.record_bytes() == 0 {
            return Ok(Some((opaque, LayerAllocation::default())));
        }
        let other_capacity = self.compact_arena.capacity() + self.fallback_arena.capacity();
        let opaque_savings = self.fallback_arena.capacity() - self.fallback_arena.buffer().size();
        let arenas = self
            .translucent_arenas
            .as_mut()
            .expect("translucent arenas created");
        match allocate_layer(
            backing,
            &mut arenas.compact,
            &mut arenas.fallback,
            &records.translucent,
            remaining - opaque.bytes(),
            ceiling.saturating_sub(other_capacity),
            self.ram.is_some().then_some(|slack| {
                reuse::fit_working_set(
                    &mut self.visibility,
                    &mut self.retained,
                    slack + opaque_savings,
                );
            }),
        ) {
            Ok(Some(translucent)) => Ok(Some((opaque, translucent))),
            result => {
                free_layer(&mut self.compact_arena, &mut self.fallback_arena, opaque);
                result?;
                Ok(None)
            }
        }
    }
}
