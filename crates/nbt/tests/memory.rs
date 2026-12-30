//! Allocation-peak regression tests for the NBT decoder's pre-allocation guards.
//!
//! The meter is process-global, so the measured scenarios share this one test
//! binary and run in a single test. Fixtures are built before the measured
//! window; the assertions cover allocations made by `decode` itself.

use blockscope_nbt::{DecodeLimits, NbtErrorCode, decode};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

const MB: usize = 1024 * 1024;

struct AllocationMeter;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn record_alloc(size: usize) {
    let live = LIVE.fetch_add(size, Ordering::Relaxed) + size;
    PEAK.fetch_max(live, Ordering::Relaxed);
}

fn record_dealloc(size: usize) {
    LIVE.fetch_sub(size, Ordering::Relaxed);
}

unsafe impl GlobalAlloc for AllocationMeter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: delegating to the system allocator with the same layout.
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            record_alloc(layout.size());
        }
        pointer
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: delegating to the system allocator with the same layout.
        let pointer = unsafe { System.alloc_zeroed(layout) };
        if !pointer.is_null() {
            record_alloc(layout.size());
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the pointer came from this allocator and is still live.
        unsafe { System.dealloc(pointer, layout) };
        record_dealloc(layout.size());
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the pointer and layout describe a live allocation from this
        // allocator, and `size` is the requested replacement size.
        let next = unsafe { System.realloc(pointer, layout, size) };
        if !next.is_null() {
            if size >= layout.size() {
                record_alloc(size - layout.size());
            } else {
                record_dealloc(layout.size() - size);
            }
        }
        next
    }
}

#[global_allocator]
static ALLOCATOR: AllocationMeter = AllocationMeter;

fn measure<T>(scenario: impl FnOnce() -> T) -> (T, usize) {
    let baseline = LIVE.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    let value = scenario();
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    (value, peak)
}

fn named(tag: u8, name: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&(name.len() as u16).to_be_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(payload);
    out
}

fn root(children: &[u8]) -> Vec<u8> {
    let mut out = vec![10, 0, 0];
    out.extend_from_slice(children);
    out.push(0);
    out
}

#[test]
fn truncated_and_skipped_payloads_stay_below_one_mib() {
    use flate2::write::GzEncoder;
    use std::io::Write;

    let mut list = vec![7, 0, 0, 0, 1];
    list.extend((4_i32 * 1024 * 1024).to_be_bytes());
    list.resize(list.len() + 4 * MB, 0);
    let mut encoder = GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder
        .write_all(&root(&named(9, "TileEntities", &list)))
        .unwrap();
    let input = encoder.finish().unwrap();
    let limits = DecodeLimits {
        ignore_block_entity_nbt: true,
        max_total_bytes: 1024,
        ..DecodeLimits::default()
    };
    let (result, peak) = measure(|| decode(&input, &limits));
    result.unwrap();
    assert!(peak < MB, "skipping 4 MiB allocated {peak} bytes");

    let mut int_array = Vec::new();
    int_array.extend_from_slice(&64_000_000i32.to_be_bytes());
    let array_input = root(&named(11, "ints", &int_array));

    let (result, peak) = measure(|| decode(&array_input, &DecodeLimits::default()));
    assert_eq!(result.unwrap_err().code, NbtErrorCode::TruncatedInput);
    assert!(
        peak < MB,
        "int array guard allocated {peak} bytes for a truncated input"
    );

    let mut list = vec![3u8];
    list.extend_from_slice(&1_000_000i32.to_be_bytes());
    let list_input = root(&named(9, "list", &list));

    let (result, peak) = measure(|| decode(&list_input, &DecodeLimits::default()));
    assert_eq!(result.unwrap_err().code, NbtErrorCode::TruncatedInput);
    assert!(
        peak < MB,
        "list guard allocated {peak} bytes for a truncated input"
    );

    let mut list = vec![9, 0, 0, 1];
    list.extend(4097_i32.to_be_bytes());
    list.resize(list.len() + 4097, 0);
    let limits = DecodeLimits {
        max_total_bytes: 4097 * size_of::<blockscope_nbt::NbtValue>(),
        ..Default::default()
    };
    let (result, peak) = measure(|| decode(&list, &limits));
    result.unwrap();
    assert!(
        peak <= limits.max_total_bytes,
        "list allocated {peak} bytes"
    );
}
