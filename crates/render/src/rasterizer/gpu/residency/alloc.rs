//! Size-class allocation over one GPU buffer for the residency session.
//!
//! A resident page used to own a fixed 1.125 MB slot whatever its record
//! count. A page of 256 compact quads is 8 KB, so most real builds paid
//! two orders of magnitude more budget than they used. This module charges
//! a page the power-of-two class its records round up to, from 8 KB to
//! 2 MiB, and keeps a free list per class so allocation and free are O(1)
//! and never fragment across classes.
//!
//! One arena holds one record kind, because a buffer is bound with one
//! stride: `CompactQuad` is 32 bytes and `GpuQuad` is 92, and 92 has a
//! factor of 23, so no power-of-two boundary is ever a multiple of it.
//! The session owns one arena per kind, and each arena lays its classes
//! out at offsets that are multiples of its own stride, so every record
//! range starts on a record boundary.
//!
//! [`ClassTable`] is pure CPU logic and is unit tested without a device.
//! [`ByteArena`] adds the `wgpu::Buffer`, growth by GPU copy, and the
//! charged byte count.

use crate::RenderError;

/// Smallest class. Holds `000003`'s 256 compact quads (8 KB) exactly.
pub(super) const MIN_CLASS_BYTES: u64 = 8 * 1024;
/// Largest class. A page over this takes several allocations of it.
pub(super) const MAX_CLASS_BYTES: u64 = 2 * 1024 * 1024;
/// Bytes of layout the arena grows by. One growth mints one allocation of
/// every class per increment, so every class has stock.
pub(super) const ARENA_INCREMENT_BYTES: u64 = 64 * 1024 * 1024;
/// Classes, inclusive: 8 KB, 16 KB, ..., 2 MiB.
pub(super) const CLASS_COUNT: usize = 9;

/// Round a byte count up to its class size, or `None` over the largest.
pub(super) fn class_bytes(bytes: u64) -> Option<u64> {
    if bytes == 0 || bytes > MAX_CLASS_BYTES {
        return None;
    }
    let mut class = MIN_CLASS_BYTES;
    while class < bytes {
        class <<= 1;
    }
    Some(class)
}

/// Index of a class in the table, `0` for the smallest.
pub(super) fn class_index(class: u64) -> usize {
    (class / MIN_CLASS_BYTES).trailing_zeros() as usize
}

/// Round `value` up to a multiple of `stride`.
pub(super) fn align_to(value: u64, stride: u64) -> u64 {
    value.div_ceil(stride) * stride
}

/// One allocation in an arena: a byte offset and the class charged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Allocation {
    pub(super) offset: u64,
    pub(super) class: u64,
}

/// Free class offsets, highest first so `pop` hands out the lowest, plus
/// the charged byte count. This is the part that needs no device.
///
/// Offsets are minted in rounds of layout. Each class's offsets are spaced
/// by the class rounded up to the record stride, so a fallback arena
/// (stride 92) never places a record range off a record boundary. The
/// charged size is the class, not the spaced size; the padding is arena
/// overhead, not page cost.
#[derive(Debug)]
pub(super) struct ClassTable {
    free: Vec<Vec<u64>>,
    allocated: u64,
    /// Layout bytes handed out so far; the next mint starts here.
    pub(super) minted_until: u64,
    pub(super) stride: u64,
}

impl ClassTable {
    pub(super) fn new(stride: u64) -> Self {
        Self {
            free: vec![Vec::new(); CLASS_COUNT],
            allocated: 0,
            minted_until: 0,
            stride,
        }
    }

    /// Bytes pages are charged right now.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn allocated_bytes(&self) -> u64 {
        self.allocated
    }

    /// Take the smallest class that holds `bytes`. `None` when the request
    /// is over the largest class or that class has no free offset; the
    /// caller grows the arena or splits the page.
    pub(super) fn alloc(&mut self, bytes: u64) -> Option<Allocation> {
        let class = class_bytes(bytes)?;
        let offset = self.free[class_index(class)].pop()?;
        self.allocated += class;
        Some(Allocation { offset, class })
    }

    /// Return an allocation to its class.
    pub(super) fn free(&mut self, allocation: Allocation) {
        let index = class_index(allocation.class);
        self.insert_free(index, allocation.offset);
        self.allocated -= allocation.class;
    }

    /// Mint `bytes` worth of one class: as many allocations of `class` as
    /// fit. Growth asks for the class that ran out, so an arena of 8 KB
    /// pages fills one 64 MB increment with 8,192 of them and never grows
    /// again, and no class is reserved that no page wants.
    pub(super) fn mint_class(&mut self, class: u64, bytes: u64) -> u64 {
        let spaced = align_to(class, self.stride);
        let count = (bytes / spaced).max(1);
        let mut cursor = self.minted_until;
        for _ in 0..count {
            self.insert_free(class_index(class), cursor);
            cursor += spaced;
        }
        self.minted_until = cursor;
        cursor
    }

    /// Mint the opening layout: every class gets an equal share of one
    /// increment, so a scene of any one page size holds dozens of pages
    /// before the first growth, and a scene of mixed sizes has stock of
    /// each. Returns the layout bytes the buffer must hold.
    pub(super) fn mint_opening(&mut self) -> u64 {
        let share = ARENA_INCREMENT_BYTES / CLASS_COUNT as u64;
        let mut class = MAX_CLASS_BYTES;
        while class >= MIN_CLASS_BYTES {
            self.mint_class(class, share);
            class >>= 1;
        }
        self.minted_until
    }

    /// Insert `offset` into class `index`'s list, highest first.
    fn insert_free(&mut self, index: usize, offset: u64) {
        let list = &mut self.free[index];
        let at = list.partition_point(|free| *free > offset);
        list.insert(at, offset);
    }

    /// Free offsets of one class, for tests and diagnostics.
    pub(super) fn free_count(&self, class: u64) -> usize {
        self.free[class_index(class)].len()
    }

    /// Whether the class that holds `bytes` has stock.
    pub(super) fn can_alloc(&self, bytes: u64) -> bool {
        class_bytes(bytes).is_some_and(|class| self.free_count(class) > 0)
    }
}

/// One record-kind arena: a GPU buffer sized to the minted layout, a class
/// table over it, and the record stride.
pub(super) struct ByteArena {
    buffer: wgpu::Buffer,
    table: ClassTable,
    label: &'static str,
    /// The device's single-buffer limit; growth stops here.
    max_buffer_size: u64,
    /// Bytes the buffer holds right now: the minted layout rounded up to
    /// one increment.
    capacity: u64,
    /// Growths so far, for the bench.
    pub(super) growths: u64,
}

impl ByteArena {
    /// Open with one allocation of every class minted and a buffer of one
    /// increment. Fails when the increment exceeds the device's buffer
    /// limit.
    pub(super) fn new(
        device: &wgpu::Device,
        stride: u64,
        label: &'static str,
        max_buffer_size: u64,
    ) -> Result<Self, RenderError> {
        let mut table = ClassTable::new(stride);
        table.mint_opening();
        let capacity = ARENA_INCREMENT_BYTES;
        if capacity > max_buffer_size {
            return Err(RenderError::unavailable(format!(
                "{label} arena needs {capacity} bytes, GPU buffer limit is {max_buffer_size}"
            )));
        }
        let buffer = create_arena_buffer(device, capacity, label);
        Ok(Self {
            buffer,
            table,
            label,
            max_buffer_size,
            capacity,
            growths: 0,
        })
    }

    pub(super) fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    pub(super) fn capacity(&self) -> u64 {
        self.capacity
    }

    pub(super) fn alloc(&mut self, bytes: u64) -> Option<Allocation> {
        self.table.alloc(bytes)
    }

    pub(super) fn free(&mut self, allocation: Allocation) {
        self.table.free(allocation);
    }

    /// Whether the class that holds `bytes` has stock.
    pub(super) fn can_alloc(&self, bytes: u64) -> bool {
        self.table.can_alloc(bytes)
    }

    /// Grow for the class that holds `bytes`: mint one increment's worth
    /// of that class, create a buffer large enough for the new layout (at
    /// least one increment larger than before), copy the old one into it
    /// on the GPU. Returns `Ok(false)` when the device's buffer limit
    /// stops growth, in which case the table is untouched.
    pub(super) fn grow(
        &mut self,
        bytes: u64,
        backing: Option<&super::backend::GpuContext>,
    ) -> Result<bool, RenderError> {
        let Some(class) = class_bytes(bytes) else {
            return Ok(false);
        };
        let spaced = align_to(class, self.table.stride);
        let added = (ARENA_INCREMENT_BYTES / spaced).max(1) * spaced;
        let new_capacity =
            (self.table.minted_until + added).max(self.capacity + ARENA_INCREMENT_BYTES);
        if new_capacity > self.max_buffer_size {
            return Ok(false);
        }
        // With an immutable scene store only the admission layout grows.
        if let Some(context) = backing {
            let device = &context.device;
            let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let new_buffer = create_arena_buffer(device, new_capacity, self.label);
            if pollster::block_on(memory.pop()).is_some() {
                // Keep every old allocation valid when the driver declines growth.
                return Ok(false);
            }
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("blockscope residency arena grow"),
            });
            encoder.copy_buffer_to_buffer(&self.buffer, 0, &new_buffer, 0, self.capacity);
            context.queue.submit(Some(encoder.finish()));
            self.buffer = new_buffer;
        }
        self.capacity = new_capacity;
        self.table.mint_class(class, ARENA_INCREMENT_BYTES);
        self.growths += 1;
        Ok(true)
    }
}

fn create_arena_buffer(device: &wgpu::Device, capacity: u64, label: &str) -> wgpu::Buffer {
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

/// Charged classes of a set of allocations, for the bench.
pub(super) fn class_histogram(
    allocations: impl IntoIterator<Item = Allocation>,
) -> std::collections::BTreeMap<u64, usize> {
    let mut histogram = std::collections::BTreeMap::new();
    for allocation in allocations {
        *histogram.entry(allocation.class).or_default() += 1;
    }
    histogram
}

#[cfg(test)]
mod tests {
    use super::{
        ARENA_INCREMENT_BYTES, CLASS_COUNT, ClassTable, MAX_CLASS_BYTES, MIN_CLASS_BYTES, align_to,
        class_bytes, class_index,
    };

    const KB: u64 = 1024;

    #[test]
    fn class_rounding_picks_the_smallest_power_of_two_that_fits() {
        assert_eq!(class_bytes(1), Some(8 * KB));
        assert_eq!(class_bytes(8 * KB), Some(8 * KB));
        assert_eq!(class_bytes(8 * KB + 1), Some(16 * KB));
        assert_eq!(class_bytes(MAX_CLASS_BYTES / 2 + 1), Some(MAX_CLASS_BYTES));
        assert_eq!(class_bytes(MAX_CLASS_BYTES), Some(MAX_CLASS_BYTES));
    }

    #[test]
    fn class_rounding_refuses_zero_and_over_the_largest() {
        assert_eq!(class_bytes(0), None);
        assert_eq!(class_bytes(MAX_CLASS_BYTES + 1), None);
        assert_eq!(class_bytes(u64::MAX), None);
    }

    #[test]
    fn there_are_nine_classes_from_8k_to_2m() {
        let mut class = MIN_CLASS_BYTES;
        let mut count = 1;
        while class < MAX_CLASS_BYTES {
            class <<= 1;
            count += 1;
        }
        assert_eq!(count, CLASS_COUNT);
        assert_eq!(class_index(MIN_CLASS_BYTES), 0);
        assert_eq!(class_index(MAX_CLASS_BYTES), CLASS_COUNT - 1);
    }

    #[test]
    fn align_to_rounds_up_to_the_stride() {
        assert_eq!(align_to(8192, 92), 8280);
        assert_eq!(align_to(8280, 92), 8280);
        assert_eq!(align_to(0, 92), 0);
    }

    #[test]
    fn mint_gives_every_class_an_equal_share_of_one_increment() {
        let mut table = ClassTable::new(32);
        let layout = table.mint_opening();
        // 64 MB / 9 classes = 7,111,392 B per class. 8 KB fits 868 of
        // them, 2 MiB fits 3. Every class has stock for a scene of its
        // page size to hold several pages before the first growth.
        let share = ARENA_INCREMENT_BYTES / CLASS_COUNT as u64;
        for index in 0..CLASS_COUNT {
            let class = MIN_CLASS_BYTES << index;
            let expected = (share / class) as usize;
            assert!(
                expected >= 3,
                "class {class} must hold at least three pages: {expected}"
            );
            assert_eq!(table.free_count(class), expected, "class {class}");
        }
        assert!(layout <= ARENA_INCREMENT_BYTES, "layout {layout}");
    }

    #[test]
    fn mint_class_fills_an_increment_with_that_class_only() {
        // Growth mints for the class that ran out, and only that class:
        // one more of every class would make an arena of small pages grow
        // once per page and run out of memory.
        let mut table = ClassTable::new(32);
        table.mint_opening();
        let before_small = table.free_count(8 * KB);
        let before_large = table.free_count(MAX_CLASS_BYTES);
        table.mint_class(8 * KB, ARENA_INCREMENT_BYTES);
        assert_eq!(table.free_count(8 * KB), before_small + 8192);
        assert_eq!(table.free_count(16 * KB), before_small / 2);
        assert_eq!(table.free_count(MAX_CLASS_BYTES), before_large);
        // Every 8 KB offset is still 8 KB aligned and inside the layout.
        let mut taken = Vec::new();
        while let Some(allocation) = table.alloc(8 * KB) {
            assert_eq!(allocation.offset % (8 * KB), 0);
            taken.push(allocation.offset);
        }
        assert_eq!(taken.len(), before_small + 8192);
        assert!(taken.iter().all(|offset| *offset < table.minted_until));
    }

    #[test]
    fn mint_class_for_the_largest_class_mints_at_least_one() {
        // 64 MB / 2 MiB = 32, but a smaller increment must still mint one
        // so the caller can make progress.
        let mut table = ClassTable::new(32);
        table.mint_class(MAX_CLASS_BYTES, MAX_CLASS_BYTES / 2);
        assert_eq!(table.free_count(MAX_CLASS_BYTES), 1);
    }

    #[test]
    fn every_minted_offset_is_a_multiple_of_the_stride() {
        // The point of two arenas: compact records are 32 B, fallback
        // records 92 B, and every record range must start on a boundary.
        for stride in [32u64, 92] {
            let mut table = ClassTable::new(stride);
            table.mint_opening();
            table.mint_opening();
            for index in 0..CLASS_COUNT {
                let class = MIN_CLASS_BYTES << index;
                for _ in 0..2 {
                    let allocation = table.alloc(class).unwrap();
                    assert_eq!(
                        allocation.offset % stride,
                        0,
                        "stride {stride} class {class} offset {}",
                        allocation.offset
                    );
                }
            }
        }
    }

    #[test]
    fn minted_ranges_do_not_overlap_and_fit_the_increment() {
        let mut table = ClassTable::new(92);
        let layout = table.mint_opening();
        assert!(layout <= ARENA_INCREMENT_BYTES, "layout {layout}");
        let mut ranges: Vec<(u64, u64)> = Vec::new();
        for index in 0..CLASS_COUNT {
            let class = MIN_CLASS_BYTES << index;
            while let Some(allocation) = table.alloc(class) {
                ranges.push((allocation.offset, allocation.offset + class));
            }
        }
        ranges.sort_unstable();
        for pair in ranges.windows(2) {
            assert!(pair[0].1 <= pair[1].0, "overlap: {pair:?}");
        }
    }

    #[test]
    fn alloc_then_free_returns_the_same_offset() {
        let mut table = ClassTable::new(32);
        table.mint_opening();
        let first = table.alloc(100).unwrap();
        assert_eq!(first.class, 8 * KB);
        assert_eq!(table.allocated_bytes(), 8 * KB);
        table.free(first);
        assert_eq!(table.allocated_bytes(), 0);
        assert_eq!(table.alloc(100).unwrap(), first);
    }

    #[test]
    fn two_allocs_of_one_class_do_not_overlap() {
        let mut table = ClassTable::new(32);
        table.mint_opening();
        table.mint_opening();
        let a = table.alloc(8 * KB).unwrap();
        let b = table.alloc(8 * KB).unwrap();
        assert_ne!(a.offset, b.offset);
        assert!(a.offset + a.class <= b.offset || b.offset + b.class <= a.offset);
    }

    #[test]
    fn a_class_with_no_stock_refuses_and_leaves_the_count_unchanged() {
        // A table with exactly one 8 KB and one 16 KB offset.
        let mut table = ClassTable::new(32);
        table.mint_class(8 * KB, 8 * KB);
        table.mint_class(16 * KB, 16 * KB);
        let only = table.alloc(8 * KB).unwrap();
        assert!(table.alloc(8 * KB).is_none());
        assert!(!table.can_alloc(8 * KB));
        assert_eq!(table.allocated_bytes(), 8 * KB);
        assert!(table.alloc(16 * KB).is_some());
        table.free(only);
        assert!(table.can_alloc(8 * KB));
    }

    #[test]
    fn a_request_over_the_largest_class_is_refused() {
        let mut table = ClassTable::new(32);
        table.mint_opening();
        assert!(table.alloc(MAX_CLASS_BYTES + 1).is_none());
        assert!(!table.can_alloc(u64::MAX));
        assert_eq!(table.allocated_bytes(), 0);
    }

    #[test]
    fn allocated_bytes_counts_class_sizes_not_requests() {
        let mut table = ClassTable::new(32);
        table.mint_opening();
        table.alloc(1).unwrap();
        table.alloc(8 * KB + 1).unwrap();
        table.alloc(MAX_CLASS_BYTES).unwrap();
        assert_eq!(table.allocated_bytes(), 8 * KB + 16 * KB + MAX_CLASS_BYTES);
    }

    #[test]
    fn free_keeps_each_class_list_sorted() {
        let mut table = ClassTable::new(32);
        for _ in 0..3 {
            table.mint_opening();
        }
        let a = table.alloc(8 * KB).unwrap();
        let b = table.alloc(8 * KB).unwrap();
        let c = table.alloc(8 * KB).unwrap();
        table.free(b);
        table.free(a);
        table.free(c);
        let offsets: Vec<u64> = (0..3)
            .map(|_| table.alloc(8 * KB).unwrap().offset)
            .collect();
        let mut sorted = offsets.clone();
        sorted.sort_unstable();
        assert_eq!(offsets, sorted, "free list must hand out lowest first");
    }

    #[test]
    fn a_fallback_page_of_256_records_fits_the_smallest_class() {
        // 256 records x 92 B = 23,552 B, two classes up; the offset is a
        // multiple of 92 so the range starts on a record.
        let mut table = ClassTable::new(92);
        table.mint_opening();
        let allocation = table.alloc(256 * 92).unwrap();
        assert_eq!(allocation.class, 32 * KB);
        assert_eq!(allocation.offset % 92, 0);
    }
}
