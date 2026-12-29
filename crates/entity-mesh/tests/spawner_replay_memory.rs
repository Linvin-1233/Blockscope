//! One test per binary keeps the allocation meter process-local.
use blockscope_entity_mesh::{prepare_scene_mesh, prepare_scene_stream};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockEntity, BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
use std::alloc::{GlobalAlloc, Layout, System};
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const EXTRA_BYTES: usize = 65_524;
static PAYLOAD_ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

struct AllocationMeter;

#[global_allocator]
static ALLOCATOR: AllocationMeter = AllocationMeter;

unsafe impl GlobalAlloc for AllocationMeter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: Forward the allocator contract unchanged to the system.
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() && layout.size() == EXTRA_BYTES {
            PAYLOAD_ALLOCATIONS.fetch_add(1, Relaxed);
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: The pointer was allocated through the system with this layout.
        unsafe { System.dealloc(pointer, layout) };
    }
}

fn spawner(include_extra: bool) -> Scene {
    let mut entity = NbtCompound::default();
    entity.insert("id".into(), NbtValue::String("minecraft:zombie".into()));
    if include_extra {
        entity.insert("extra".into(), NbtValue::ByteArray(vec![7; EXTRA_BYTES]));
    }
    let mut spawn = NbtCompound::default();
    spawn.insert("entity".into(), NbtValue::Compound(entity));
    let mut data = NbtCompound::default();
    data.insert("SpawnData".into(), NbtValue::Compound(spawn));
    Scene::new(
        SceneMetadata {
            minecraft_data_version: 4903,
            litematic_version: 7,
            ..Default::default()
        },
        vec![Region {
            name: "main".into(),
            origin: [0; 3],
            size: [1; 3],
            data_version: 4903,
            palette: vec![BlockStateKey::simple("minecraft:spawner")],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            block_entities: vec![BlockEntity {
                id: "minecraft:mob_spawner".into(),
                local_pos: [0; 3],
                data,
            }],
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        Vec::new(),
    )
    .unwrap()
}

#[test]
fn spawner_views_emit_the_same_pages_without_copying_saved_entity_nbt() {
    let scene = spawner(true);
    let reference = prepare_scene_mesh(
        &spawner(false),
        None,
        &Default::default(),
        Default::default(),
        None,
    )
    .unwrap();
    assert_eq!(reference.report.entities.rendered_block_entities, 1);

    let before = PAYLOAD_ALLOCATIONS.load(Relaxed);
    let stream =
        prepare_scene_stream(&scene, None, &Default::default(), Default::default()).unwrap();
    let preparation_copies = PAYLOAD_ALLOCATIONS.load(Relaxed) - before;
    let replay_copies = [(); 3].map(|()| {
        let before = PAYLOAD_ALLOCATIONS.load(Relaxed);
        let mut pages = Vec::new();
        let stats = stream
            .try_stream_pages(None, |batch| {
                pages.extend(batch);
                ControlFlow::<()>::Continue(())
            })
            .unwrap();
        let copies = PAYLOAD_ALLOCATIONS.load(Relaxed) - before;
        assert_eq!(pages, reference.mesh.pages);
        assert_eq!(
            stats,
            ControlFlow::Continue(reference.mesh.statistics.clone())
        );
        copies
    });
    eprintln!("payload allocations: preparation={preparation_copies}, replays={replay_copies:?}");
    assert_eq!(replay_copies, [0; 3], "every view must reuse prepared NBT");
    assert!(
        preparation_copies <= 2,
        "mesh preparation must reuse decoded NBT"
    );
}
