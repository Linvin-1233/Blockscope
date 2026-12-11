//! One test in its own process, following the parser's allocation-peak test.
use blockscope_render::{
    RenderOptions,
    band::{BandLayout, png_rows},
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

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

#[test]
fn compressed_output_and_queue_do_not_grow_with_image_height() {
    let mut seed = 0x42f31984u32;
    let data: Vec<u8> = (0..1024 * 64 * 4)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        })
        .collect();
    let mut initial = None;
    for height in [257, 1024, 2048] {
        let opts = RenderOptions {
            width: 1024,
            height,
            supersample: 2,
            ..Default::default()
        };
        let layout = BandLayout::new(&opts, 64).unwrap();
        let mut file = tempfile::tempfile().unwrap();
        let (_, peak) = measure(|| {
            let mut rows = png_rows(&mut file, layout).unwrap();
            for band in layout.bands() {
                rows.push(
                    band.start,
                    band.end - band.start,
                    &data[..band.len() * 4096],
                )
                .unwrap();
            }
            rows.finish().unwrap();
        });
        let first = *initial.get_or_insert(peak);
        println!(
            "H={height} encoder peak={peak} file={}",
            file.metadata().unwrap().len()
        );
        assert!(
            peak <= first + 4096,
            "additional rows retained in the encoder"
        );
        assert!(peak < 1024 * 1024, "unexpected full-frame scratch space");
    }
}
