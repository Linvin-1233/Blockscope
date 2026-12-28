//! Keep individual streamed face ranges, not whole overflow pages. They never
//! participate in page selection, depth testing, draw order or cache admission.
use super::super::residency_fallback::FreeList;
use super::{PageResidencySession, RenderError};
use std::cell::RefCell;
use std::collections::HashMap;

// A RAM page is immutable for the session, including dictionary IDs. Each
// layer and format has exactly one contiguous range for each face group.
#[derive(Clone, Copy, Hash, Eq, PartialEq)]
pub(super) struct Key {
    pub(super) origin: [i32; 3],
    pub(super) translucent: bool,
    pub(super) compact: bool,
    pub(super) group: u8,
}

struct Span {
    start: u64,
    size: u64,
    last_frame: u64,
}

#[derive(Default)]
struct Slots {
    free: FreeList,
    entries: HashMap<Key, Span>,
    frame: u64,
    can_trim: bool,
}

impl Slots {
    fn begin_frame(&mut self) {
        self.frame += 1;
        self.can_trim = true;
    }

    fn locate(&mut self, key: Key, bytes: u64, stride: u64) -> Option<(u64, bool)> {
        self.place(key, bytes, stride, true)
    }

    fn place(&mut self, key: Key, bytes: u64, stride: u64, demand: bool) -> Option<(u64, bool)> {
        if let Some(span) = self.entries.get_mut(&key) {
            if demand {
                span.last_frame = self.frame;
            }
            let offset = span.start.next_multiple_of(stride);
            debug_assert!(offset + bytes <= span.start + span.size);
            return Some((offset, false));
        }
        let mut allocation = self.free.alloc(bytes, stride);
        // Keep ranges across camera reversals while there is space. On the
        // first miss under pressure, free only idle ranges. Current batches
        // can still reference their spans; protect last frame's hot set too.
        if demand && allocation.is_none() && self.can_trim {
            self.can_trim = false;
            self.entries.retain(|_, span| {
                let keep = span.last_frame + 1 >= self.frame;
                if !keep {
                    self.free.free(span.start, span.size);
                }
                keep
            });
            allocation = self.free.alloc(bytes, stride);
        }
        let (start, size) = allocation?;
        self.entries.insert(
            key,
            Span {
                start,
                size,
                last_frame: if demand {
                    self.frame
                } else {
                    self.frame.saturating_sub(1)
                },
            },
        );
        Some((start.next_multiple_of(stride), true))
    }
}

pub(super) struct Ranges {
    pub(super) buffer: wgpu::Buffer,
    slots: RefCell<Slots>,
}

impl Ranges {
    // Fill only unused space, at most one staging window per frame, as
    // an axis approaches edge-on. Never evict a range for speculative work.
    pub(super) fn anticipate(
        &self,
        session: &PageResidencySession<'_>,
        pages: &[super::stream::HostPage<'_>],
        group: usize,
    ) -> Result<u64, RenderError> {
        let stream = session.stream.as_ref().unwrap();
        let limit = stream.vertex_bytes().min(stream.unused_staging_bytes());
        let mut total = 0;
        let mut slots = self.slots.borrow_mut();
        'pages: for &(origin, page) in pages {
            for translucent in [false, true] {
                let layer = if translucent {
                    &page.translucent
                } else {
                    &page.opaque
                };
                for compact in [true, false] {
                    let (data, stride, (first, count)) = if compact {
                        (
                            bytemuck::cast_slice::<_, u8>(&layer.compact),
                            super::COMPACT_STRIDE,
                            layer.compact_ranges[group],
                        )
                    } else {
                        (
                            layer.fallback.data(),
                            layer.fallback.stride() as u64,
                            layer.fallback_ranges[group],
                        )
                    };
                    if count == 0 {
                        continue;
                    }
                    let bytes = u64::from(count) * stride;
                    if bytes > limit {
                        continue;
                    }
                    if bytes + total > limit {
                        break 'pages;
                    }
                    let key = Key {
                        origin,
                        compact,
                        translucent,
                        group: group as u8,
                    };
                    let Some((at, fresh)) = slots.place(key, bytes, stride, false) else {
                        break 'pages;
                    };
                    if !fresh {
                        continue;
                    }
                    let start = u64::from(first) * stride;
                    session.context.queue.write_buffer(
                        &self.buffer,
                        at,
                        &data[start as usize..(start + bytes) as usize],
                    );
                    if let Some(diag) = &session.upload_diagnostics {
                        diag.stream(
                            origin,
                            translucent,
                            compact,
                            group,
                            first..first + count,
                            bytes,
                        );
                    }
                    total += bytes;
                }
            }
        }
        if total > 0 {
            session.context.queue.submit([]);
            stream.account_upload(session, total)?;
        }
        Ok(total)
    }

    // The source is consumed before this frame's stream can recycle it.
    pub(super) fn source(&self, key: Key, stride: u64) -> Option<u64> {
        self.slots
            .borrow()
            .entries
            .get(&key)
            .map(|span| span.start.next_multiple_of(stride))
    }

    pub(super) fn locate(&self, key: Key, bytes: u64, stride: u64) -> Option<(u64, bool)> {
        self.slots.borrow_mut().locate(key, bytes, stride)
    }
}

pub(super) fn fit_working_set(
    visibility: &mut Option<super::visibility::Visibility>,
    retained: &mut Option<Ranges>,
    available: u64,
) {
    visibility.take_if(|v| v.bytes > available);
    let free = available - visibility.as_ref().map_or(0, |v| v.bytes);
    retained.take_if(|pool| pool.buffer.size() > free);
}

impl PageResidencySession<'_> {
    // Admissions still use logical charges. Only temporary, discardable
    // allocations can use the space saved by packed physical buffers.
    pub(super) fn spare_bytes(&self) -> u64 {
        let allocated = self.arena_bytes()
            + self.fallback_arena.buffer().size()
            + self
                .translucent_arenas
                .as_ref()
                .map_or(0, |a| a.fallback.buffer().size());
        // `self.bytes` includes full-width fallback slots even when the
        // GPU only needs indexed records. Base temporary storage on actual
        // capacity, never borrowing the opening arenas for other purposes.
        self.max_bytes
            .saturating_sub(allocated.saturating_sub(self.opening_capacity))
            .saturating_sub(self.visibility.as_ref().map_or(0, |v| v.bytes))
    }

    pub(super) fn prepare_reuse(&mut self, previous_count: usize) -> Result<(), RenderError> {
        if !self.direct_geometry_upload || self.stream.is_none() || self.reuse_unavailable {
            self.retained = None;
            return Ok(());
        }
        let slack = self.spare_bytes();
        if let Some(cache) = &mut self.retained {
            if cache.buffer.size() <= slack {
                cache.slots.get_mut().begin_frame();
            } else {
                self.retained = None;
            }
            return Ok(());
        }
        // Reserve room for the opposing faces as the camera turns.
        // Leave headroom for page admissions, and size from hits and misses
        // together even after replacing an arena.
        if self.pages.len() > previous_count || self.stream_demand == 0 || slack < 1 << 20 {
            return Ok(());
        }
        let device = &self.context.device;
        // The visibility working set is already reserved. A small allowance
        // for arena growth leaves more space for the reverse view after a turn.
        let reserve = if self.visibility.is_some() {
            slack / 12
        } else {
            slack / 4
        };
        let size = (slack - reserve)
            .min(self.stream_demand.saturating_mul(2).max(64 << 10))
            .min(device.limits().max_buffer_size)
            & !3;
        // A prior arena growth may still hold both buffers until its copy finishes.
        self.wait_for_gpu()?;
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("retained streamed faces"),
            size,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if pollster::block_on(memory.pop()).is_none() {
            let mut slots = Slots::default();
            slots.free.extend(0, size);
            if self.stream.as_ref().is_some_and(|s| s.trace()) {
                eprintln!(
                    "retained: bytes={size} free={slack} resident={}",
                    self.pages.len()
                );
            }
            self.retained = Some(Ranges {
                buffer,
                slots: RefCell::new(slots),
            });
        } else {
            // Don't drain and retry an optional allocation on every frame.
            self.reuse_unavailable = true;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prediction_neither_evicts_nor_extends_a_stale_span() {
        let mut slots = Slots::default();
        slots.free.extend(0, 32);
        let key = |group| Key {
            origin: [0; 3],
            translucent: false,
            compact: true,
            group,
        };
        assert_eq!(slots.locate(key(0), 32, 32), Some((0, true)));
        slots.begin_frame();
        slots.begin_frame();
        assert_eq!(slots.place(key(1), 32, 32, false), None);
        assert_eq!(slots.place(key(0), 32, 32, false), Some((0, false)));
        assert_eq!(slots.locate(key(2), 32, 32), Some((0, true)));
    }

    #[test]
    fn returning_view_keeps_idle_ranges_until_another_draw_needs_the_space() {
        let mut slots = Slots::default();
        slots.free.extend(0, 64);
        let front = Key {
            origin: [0; 3],
            compact: true,
            translucent: false,
            group: 0,
        };
        let back = Key { group: 1, ..front };
        let side = Key { group: 2, ..front };
        assert_eq!(slots.locate(front, 32, 32), Some((0, true)));
        slots.begin_frame();
        assert_eq!(slots.locate(back, 32, 32), Some((32, true)));
        slots.begin_frame();
        assert_eq!(slots.locate(front, 32, 32), Some((0, false)));
        slots.begin_frame();
        assert_eq!(slots.locate(side, 32, 32), Some((32, true)));
        assert_eq!(slots.locate(front, 32, 32), Some((0, false)));
    }

    #[test]
    fn busy_ranges_are_not_overwritten_and_disappearing_faces_release_space() {
        let mut slots = Slots::default();
        slots.free.extend(0, 96);
        let stone = Key {
            origin: [-16, 0, 0],
            translucent: false,
            compact: true,
            group: 3,
        };
        let water = Key {
            compact: false,
            translucent: true,
            ..stone
        };
        let reverse = Key { group: 2, ..stone };
        assert_eq!(slots.locate(stone, 32, 32), Some((0, true)));
        assert_eq!(slots.locate(water, 48, 24), Some((48, true)));
        slots.begin_frame();
        assert_eq!(slots.locate(reverse, 32, 32), None);
        assert_eq!(slots.locate(water, 48, 24), Some((48, false)));
        slots.begin_frame();
        assert_eq!(slots.locate(reverse, 32, 32), Some((0, true)));
        assert_eq!(slots.locate(stone, 32, 32), None);
        assert_eq!(slots.locate(water, 48, 24), Some((48, false)));
    }
}
