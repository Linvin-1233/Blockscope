//! This binary has one test so allocation windows are process-local.
use blockscope_item::{DEPTH_CLUSTER_VERSION, ItemRenderer, ItemStack};
use blockscope_material::AssetSource;
use blockscope_nbt::{NbtCompound, NbtValue};
use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct AllocationMeter;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static REQUESTED: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: AllocationMeter = AllocationMeter;

unsafe impl GlobalAlloc for AllocationMeter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: forward the allocator's contract unchanged to the system.
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            LIVE.fetch_add(layout.size(), Relaxed);
            REQUESTED.fetch_add(layout.size(), Relaxed);
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: this pointer was allocated by the system with this layout.
        unsafe { System.dealloc(pointer, layout) };
        LIVE.fetch_sub(layout.size(), Relaxed);
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: forward the live system allocation and new size unchanged.
        let pointer = unsafe { System.realloc(pointer, layout, size) };
        if !pointer.is_null() {
            LIVE.fetch_sub(layout.size(), Relaxed);
            LIVE.fetch_add(size, Relaxed);
            REQUESTED.fetch_add(size, Relaxed);
        }
        pointer
    }
}

fn named_stone(index: usize) -> ItemStack {
    let mut components = NbtCompound::default();
    components.insert(
        "minecraft:custom_name".into(),
        NbtValue::String(format!("{index}:{}", "x".repeat(4096))),
    );
    let mut stack = NbtCompound::default();
    stack.insert("id".into(), NbtValue::String("minecraft:stone".into()));
    stack.insert("count".into(), NbtValue::Int(2));
    stack.insert("components".into(), NbtValue::Compound(components));
    ItemStack::from_compound(&stack).unwrap()
}

#[test]
fn seed_lookups_and_snapshots_do_not_duplicate_large_component_keys() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("version.json"), r#"{"world_version":4903}"#).unwrap();
    fs::create_dir(dir.path().join("reports")).unwrap();
    fs::write(
        dir.path().join("reports/registries.json"),
        r#"{"minecraft:item":{"entries":{"minecraft:stone":{"protocol_id":1}}}}"#,
    )
    .unwrap();
    let stacks: Vec<_> = (0..101).map(named_stone).collect();
    let measure = |mut renderer: ItemRenderer, expected| {
        for stack in &stacks {
            renderer.prepare(stack, DEPTH_CLUSTER_VERSION);
        }
        let live_before = LIVE.load(Relaxed);
        let snapshot = renderer.snapshot();
        let retained = LIVE.load(Relaxed) - live_before;

        let requested_before = REQUESTED.load(Relaxed);
        for stack in stacks.iter().cycle().take(1000) {
            assert_eq!(
                black_box(snapshot.stack_cluster_seed(black_box(stack), DEPTH_CLUSTER_VERSION)),
                expected
            );
        }
        let requested = REQUESTED.load(Relaxed) - requested_before;
        (retained, requested)
    };
    let (retained_without, requested_without) =
        measure(ItemRenderer::open(AssetSource::new()).unwrap(), None);
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let (retained_with, requested_with) = measure(ItemRenderer::open(source).unwrap(), Some(1));

    eprintln!(
        "without registry: {retained_without} retained snapshot bytes, {requested_without} lookup bytes; \
         with registry: {retained_with} retained snapshot bytes, {requested_with} lookup bytes"
    );
    assert_eq!((requested_without, requested_with), (0, 0));
    assert!(
        retained_with <= retained_without + 16 * 1024,
        "retained snapshot growth must not track the 101 long names"
    );
}
