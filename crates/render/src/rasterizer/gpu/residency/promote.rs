//! A page can move from the overflow stream to a permanent arena while its
//! visible face groups are still on the device. Copy those groups in place;
//! never upload hidden orientations speculatively on this path.
use super::super::instance;
use super::*;

struct Transfer<'a> {
    buffer: &'a wgpu::Buffer,
    offset: u64,
    records: &'a [u8],
    groups: &'a [(u32, u32)],
    stride: u64,
}

impl Transfer<'_> {
    // All groups in a transfer share a stride and arena allocation. The
    // return value counts host writes, not copies between GPU buffers.
    fn stage(
        &self,
        session: &PageResidencySession<'_>,
        mut key: reuse::Key,
        mask: u8,
        encoder: &mut Option<wgpu::CommandEncoder>,
    ) -> u64 {
        let context = &session.context;
        if mask == u8::MAX {
            context
                .queue
                .write_buffer(self.buffer, self.offset, self.records);
            return self.records.len() as u64;
        }
        let mut uploaded = 0;
        for (group, &(first, count)) in self.groups.iter().enumerate() {
            if count == 0 || mask & (1 << group) == 0 {
                continue;
            }
            key.group = group as u8;
            let start = u64::from(first) * self.stride;
            let size = u64::from(count) * self.stride;
            let dest = self.offset + start;
            if let Some(cache) = &session.retained
                && let Some(src) = cache.source(key, self.stride)
            {
                let encoder = encoder.get_or_insert_with(|| {
                    context
                        .device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("promote streamed faces"),
                        })
                });
                encoder.copy_buffer_to_buffer(&cache.buffer, src, self.buffer, dest, size);
            } else {
                let data = &self.records[start as usize..(start + size) as usize];
                context.queue.write_buffer(self.buffer, dest, data);
                uploaded += size;
            }
        }
        uploaded
    }
}

impl PageResidencySession<'_> {
    pub(super) fn populate_visible(
        &mut self,
        visible: &[bool; instance::FACE_GROUP_COUNT],
    ) -> Result<(), RenderError> {
        let mask = visible
            .iter()
            .enumerate()
            .fold(0u8, |mask, (i, &v)| mask | (u8::from(v) << i));
        let started = Instant::now();
        let stamp = self.selection.recomputes();
        let mut encoder = None;
        let mut changed = Vec::new();
        for (&origin, page) in &self.pages {
            let needed = mask & !page.ready_faces;
            if needed == 0 || page.last_wanted != stamp {
                continue;
            }
            self.cache_upload_bytes += self.populate_page(origin, page, needed, &mut encoder)?;
            changed.push(origin);
        }
        // Finish all reads before any retained slot can be reused. Commit
        // readiness only after the copies are enqueued, including on errors.
        if let Some(encoder) = encoder {
            self.context.queue.submit(Some(encoder.finish()));
        }
        for origin in changed {
            self.pages
                .get_mut(&origin)
                .expect("selected page")
                .ready_faces |= mask;
        }
        self.upload_us += elapsed_us(started);
        Ok(())
    }

    pub(super) fn populate_page(
        &self,
        origin: [i32; 3],
        page: &CachedPage,
        mask: u8,
        encoder: &mut Option<wgpu::CommandEncoder>,
    ) -> Result<u64, RenderError> {
        let mut total = 0;
        for translucent in [false, true] {
            let (layer, compact, fallback, compact_arena, fallback_arena) = if translucent {
                if page.records.translucent.record_bytes() == 0 {
                    continue;
                }
                let a = self
                    .translucent_arenas
                    .as_ref()
                    .expect("translucent allocation");
                (
                    &page.records.translucent,
                    page.translucent.compact,
                    page.translucent.fallback,
                    &a.compact,
                    &a.fallback,
                )
            } else {
                (
                    &page.records.opaque,
                    page.compact,
                    page.fallback,
                    &self.compact_arena,
                    &self.fallback_arena,
                )
            };
            let key = |compact| reuse::Key {
                origin,
                translucent,
                compact,
                group: 0,
            };
            let compact = compact.map_or(0, |a| {
                Transfer {
                    buffer: compact_arena.buffer(),
                    offset: a.offset,
                    records: bytemuck::cast_slice(&layer.compact),
                    groups: &layer.compact_ranges,
                    stride: COMPACT_STRIDE,
                }
                .stage(self, key(true), mask, encoder)
            });
            let fallback = fallback.map_or(0, |a| {
                let stride = layer.fallback.stride() as u64;
                Transfer {
                    buffer: fallback_arena.buffer(),
                    offset: u64::from(a.first) * stride,
                    records: layer.fallback.data(),
                    groups: &layer.fallback_ranges,
                    stride,
                }
                .stage(self, key(false), mask, encoder)
            });
            if let Some(diagnostics) = &self.upload_diagnostics {
                diagnostics.cache(origin, translucent, compact, fallback);
            }
            if let Some(stream) = &self.stream {
                stream.account_upload(self, compact + fallback)?;
            }
            total += compact + fallback;
        }
        Ok(total)
    }
}
