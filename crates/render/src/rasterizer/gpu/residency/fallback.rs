//! Variable-size allocation over one GPU buffer for the fallback arena.
//!
//! Fallback records are the quads that did not qualify for the compact
//! record: off-grid model vertices, billboards, fluid surfaces. Their count
//! per page is whatever the page has, from a few to tens of thousands, and
//! the sizes do not cluster the way compact records do. Size classes waste
//! 40 percent on `000001`, whose fallback pages are 2.4 MB and land between
//! 2 and 4 MiB; the buffer this replaces was one contiguous packing with
//! no waste at all.
//!
//! So this arena is a first-fit free list over byte ranges. Allocation
//! takes the lowest free range that fits and splits it; free inserts the
//! range in order and merges it with its neighbours. Every range offset is
//! a multiple of the record stride, so a record range starts on a record.
//! A scene of equal pages, which is every stress fixture, allocates and
//! frees the same sizes and never fragments; a mixed scene can, and the
//! `largest_free` diagnostic says when.

use super::indexed::IndexedQuad;
use super::residency_storage::FALLBACK_STRIDE;
use crate::RenderError;

/// Round `value` up to a multiple of `stride`.
pub(super) fn align_to(value: u64, stride: u64) -> u64 {
    value.div_ceil(stride) * stride
}

/// Free ranges in a buffer, ordered by offset, never adjacent.
#[derive(Debug, Default)]
pub(super) struct FreeList {
    free: Vec<(u64, u64)>,
}

impl FreeList {
    /// Return the whole span to free, including any leading alignment bytes
    /// when a shared buffer mixes vertex layouts. Single-stride arenas never
    /// need prefix padding, and adjacent groups stay contiguous.
    pub(super) fn alloc(&mut self, bytes: u64, stride: u64) -> Option<(u64, u64)> {
        let payload = align_to(bytes, stride);
        let (index, needed) = self
            .free
            .iter()
            .enumerate()
            .find_map(|(i, &(start, len))| {
                if len < payload {
                    return None;
                }
                let needed = align_to(start, stride) - start + payload;
                (needed <= len).then_some((i, needed))
            })?;
        let (offset, len) = self.free[index];
        if len == needed {
            self.free.remove(index);
        } else {
            self.free[index] = (offset + needed, len - needed);
        }
        Some((offset, needed))
    }

    /// Return `[offset, offset + len)` and merge with neighbours.
    pub(super) fn free(&mut self, offset: u64, len: u64) {
        let index = self.free.partition_point(|(start, _)| *start < offset);
        self.free.insert(index, (offset, len));
        // Merge with the next range, then the previous.
        if index + 1 < self.free.len() {
            let (next_start, next_len) = self.free[index + 1];
            if offset + len == next_start {
                self.free[index] = (offset, len + next_len);
                self.free.remove(index + 1);
            }
        }
        if index > 0 {
            let (prev_start, prev_len) = self.free[index - 1];
            let (cur_start, cur_len) = self.free[index];
            if prev_start + prev_len == cur_start {
                self.free[index - 1] = (prev_start, prev_len + cur_len);
                self.free.remove(index);
            }
        }
    }

    /// Add a fresh range at the end of the layout.
    pub(super) fn extend(&mut self, offset: u64, len: u64) {
        debug_assert!(
            self.free
                .last()
                .is_none_or(|(start, l)| start + l <= offset)
        );
        self.free(offset, len);
    }

    /// Bytes in free ranges.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn free_bytes(&self) -> u64 {
        self.free.iter().map(|(_, len)| len).sum()
    }

    /// Largest free range; zero when full. A page larger than this cannot
    /// be allocated even though `free_bytes` would cover it.
    pub(super) fn largest_free(&self) -> u64 {
        self.free.iter().map(|(_, len)| *len).max().unwrap_or(0)
    }
}

/// The fallback arena: a GPU buffer, the free list over it, the record
/// stride, and how much of it pages hold.
pub(super) struct FallbackArena {
    buffer: wgpu::Buffer,
    free: FreeList,
    label: &'static str,
    max_buffer_size: u64,
    capacity: u64,
    // Keep allocation, eviction and depth order in the original logical
    // address space. A fully indexed session needs fewer physical bytes.
    pub(super) indexed_only: bool,
    /// Bytes pages hold, aligned per allocation.
    allocated: u64,
    pub(super) growths: u64,
}

impl FallbackArena {
    pub(super) fn new(
        device: &wgpu::Device,
        label: &'static str,
        initial: u64,
        max_buffer_size: u64,
    ) -> Result<Self, RenderError> {
        if initial > max_buffer_size {
            return Err(RenderError::unavailable(format!(
                "{label} arena needs {initial} bytes, GPU buffer limit is {max_buffer_size}"
            )));
        }
        let buffer = create_buffer(device, initial, label);
        let mut free = FreeList::default();
        free.extend(0, initial);
        Ok(Self {
            buffer,
            free,
            label,
            max_buffer_size,
            capacity: initial,
            indexed_only: false,
            allocated: 0,
            growths: 0,
        })
    }

    pub(super) fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    pub(super) fn capacity(&self) -> u64 {
        self.capacity
    }

    /// Bytes pages hold.
    pub(super) fn allocated_bytes(&self) -> u64 {
        self.allocated
    }

    /// Largest range a page can take without growing.
    pub(super) fn largest_free(&self) -> u64 {
        self.free.largest_free()
    }

    pub(super) fn alloc(&mut self, bytes: u64, stride: u64) -> Option<FallbackAllocation> {
        let (offset, len) = self.free.alloc(bytes, FALLBACK_STRIDE)?;
        self.allocated += len;
        // A mixed arena aligns the payload inside its full-width slot.
        // A packed arena maps logical record number N to physical record N.
        let first = if self.indexed_only {
            debug_assert_eq!(stride, size_of::<IndexedQuad>() as u64);
            offset / FALLBACK_STRIDE
        } else {
            offset.div_ceil(stride)
        };
        Some(FallbackAllocation {
            offset,
            len,
            first: first as u32,
        })
    }

    pub(super) fn free(&mut self, allocation: FallbackAllocation) {
        self.free.free(allocation.offset, allocation.len);
        self.allocated -= allocation.len;
    }

    /// The opening buffer may already fit several logical increments.
    pub(super) fn buffer_size_after(&self, increment: u64) -> u64 {
        let capacity = self.capacity + increment;
        if self.indexed_only {
            packed_size(capacity).max(self.buffer.size())
        } else {
            capacity
        }
    }

    pub(super) fn grow(
        &mut self,
        increment: u64,
        backing: Option<&super::backend::GpuContext>,
    ) -> bool {
        if self.capacity + increment > self.max_buffer_size {
            return false;
        }
        let size = self.buffer_size_after(increment);
        if let Some(context) = backing
            && size > self.buffer.size()
            && !self.resize(size, &context.device, &context.queue)
        {
            return false;
        }
        self.free.extend(self.capacity, increment);
        self.capacity += increment;
        self.growths += 1;
        true
    }

    fn resize(&mut self, size: u64, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let new_buffer = create_buffer(device, size, self.label);
        if pollster::block_on(memory.pop()).is_some() {
            return false;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("blockscope fallback arena grow"),
        });
        encoder.copy_buffer_to_buffer(&self.buffer, 0, &new_buffer, 0, self.buffer.size());
        queue.submit(Some(encoder.finish()));
        self.buffer = new_buffer;
        true
    }
}

fn packed_size(capacity: u64) -> u64 {
    capacity / FALLBACK_STRIDE * size_of::<IndexedQuad>() as u64
}

/// One allocation in the fallback arena: a byte offset and its aligned
/// length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FallbackAllocation {
    offset: u64,
    pub(super) len: u64,
    pub(super) first: u32,
}

fn create_buffer(device: &wgpu::Device, capacity: u64, label: &str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: capacity,
        usage: wgpu::BufferUsages::VERTEX
            | wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[cfg(test)]
mod tests {
    use super::{FreeList, align_to};

    const MB: u64 = 1024 * 1024;
    /// 1 MiB rounded down to a multiple of 92, so allocations are exact.
    const BLOCK: u64 = (1024 * 1024 / 92) * 92;

    #[test]
    fn alloc_takes_the_lowest_range_that_fits() {
        let mut free = FreeList::default();
        free.extend(0, 64 * MB);
        let (a, len_a) = free.alloc(2 * MB + 1, 92).unwrap();
        assert_eq!(a, 0);
        assert_eq!(len_a, align_to(2 * MB + 1, 92));
        let (b, _) = free.alloc(MB, 92).unwrap();
        assert_eq!(b, len_a, "the next allocation starts where the first ended");
    }

    #[test]
    fn every_offset_is_a_multiple_of_the_stride() {
        let mut free = FreeList::default();
        free.extend(0, 64 * MB);
        for bytes in [1u64, 92, 93, 4096, 2 * MB + 1] {
            let (offset, _) = free.alloc(bytes, 92).unwrap();
            assert_eq!(offset % 92, 0, "bytes {bytes}");
        }
    }

    #[test]
    fn changing_strides_charges_only_the_required_prefix() {
        let mut spans = FreeList::default();
        spans.extend(0, 96);
        assert_eq!(spans.alloc(32, 32), Some((0, 32)));
        // Instance 2 starts at 48. The allocation includes the gap 32..48.
        assert_eq!(spans.alloc(24, 24), Some((32, 40)));
        assert_eq!(spans.alloc(24, 24), Some((72, 24)));
        spans.free(32, 40);
        assert!(spans.alloc(32, 24).is_none());
        assert_eq!(spans.alloc(32, 32), Some((32, 32)));
    }

    #[test]
    fn free_merges_with_the_next_and_previous_ranges() {
        let mut free = FreeList::default();
        free.extend(0, 3 * BLOCK);
        let a = free.alloc(BLOCK, 92).unwrap();
        let b = free.alloc(BLOCK, 92).unwrap();
        let c = free.alloc(BLOCK, 92).unwrap();
        assert_eq!((a.0, a.1), (0, BLOCK));
        assert_eq!((b.0, b.1), (BLOCK, BLOCK));
        assert_eq!((c.0, c.1), (2 * BLOCK, BLOCK));
        assert_eq!(free.free_bytes(), 0);
        // Free b, then a: a merges with b. Then c: everything merges.
        free.free(b.0, b.1);
        free.free(a.0, a.1);
        assert_eq!(free.largest_free(), 2 * BLOCK);
        free.free(c.0, c.1);
        assert_eq!(free.free_bytes(), 3 * BLOCK);
        assert_eq!(free.largest_free(), 3 * BLOCK, "one range after full merge");
        let (d, d_len) = free.alloc(3 * BLOCK, 92).unwrap();
        assert_eq!(d, 0);
        assert_eq!(d_len, 3 * BLOCK);
    }

    #[test]
    fn first_fit_reuses_an_early_hole_before_the_tail() {
        let mut free = FreeList::default();
        free.extend(0, 10 * BLOCK);
        let a = free.alloc(2 * BLOCK, 92).unwrap();
        let _b = free.alloc(2 * BLOCK, 92).unwrap();
        free.free(a.0, a.1);
        // The 2-block hole at 0 is taken before the 6-block tail.
        let (c, _) = free.alloc(2 * BLOCK, 92).unwrap();
        assert_eq!(c, 0);
    }

    #[test]
    fn a_request_larger_than_any_range_is_refused_even_when_bytes_would_cover_it() {
        // Two separated 1-block holes with a live page between them: 2
        // blocks free in total, but no range holds 2 blocks.
        let mut free = FreeList::default();
        free.extend(0, 3 * BLOCK);
        let a = free.alloc(BLOCK, 92).unwrap();
        let middle = free.alloc(BLOCK, 92).unwrap();
        let c = free.alloc(BLOCK, 92).unwrap();
        free.free(a.0, a.1);
        free.free(c.0, c.1);
        assert_eq!(free.free_bytes(), 2 * BLOCK);
        assert_eq!(free.largest_free(), BLOCK);
        assert!(free.alloc(2 * BLOCK, 92).is_none());
        assert_eq!(
            free.free_bytes(),
            2 * BLOCK,
            "a refused alloc takes nothing"
        );
        let _ = middle;
    }

    #[test]
    fn equal_sized_pages_alloc_and_free_without_fragmentation() {
        // Every stress fixture: pages of the same size, evicted and
        // reloaded in any order. First-fit must hand back the same
        // offsets and never split a range into unusable pieces.
        let mut free = FreeList::default();
        free.extend(0, 64 * MB);
        let page = 2 * MB + 400_000;
        let mut offsets: Vec<(u64, u64)> = (0..20).map(|_| free.alloc(page, 92).unwrap()).collect();
        assert!(offsets.iter().all(|(offset, _)| offset % 92 == 0));
        // Free every other page, then take three pages: they fill the holes.
        for index in (0..20).step_by(2) {
            let (offset, len) = offsets[index];
            free.free(offset, len);
        }
        for _ in 0..3 {
            let (offset, _) = free.alloc(page, 92).unwrap();
            assert!(offset < offsets[6].0, "must reuse an early hole");
        }
        offsets.clear();
        assert!(free.largest_free() >= page);
    }
}
