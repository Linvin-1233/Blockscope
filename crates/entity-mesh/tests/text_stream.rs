//! Keep the process-wide allocation measurement isolated in this test binary.
use blockscope_entity_mesh::{EntityQuad, prepare_scene_mesh, prepare_scene_stream};
use blockscope_material::{AssetSource, MaterialSet};
use blockscope_mesh::{BillboardMode, MeshLimits};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{
    BlockEntity, BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata,
};
use blockscope_text::TextQuad;
use std::alloc::{GlobalAlloc, Layout, System};
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const GLYPHS: usize = 16_384;
static LARGEST: AtomicUsize = AtomicUsize::new(0);

struct Meter;

#[global_allocator]
static ALLOCATOR: Meter = Meter;

// SAFETY: All allocations and frees are forwarded to System with unchanged arguments.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LARGEST.fetch_max(layout.size(), Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        LARGEST.fetch_max(size, Relaxed);
        unsafe { System.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn display() -> Scene {
    let mut data = NbtCompound::default();
    data.insert("text".into(), NbtValue::String("A".repeat(GLYPHS)));
    data.insert("billboard".into(), NbtValue::String("center".into()));
    Scene::new(
        SceneMetadata {
            minecraft_data_version: 3700,
            litematic_version: 7,
            ..Default::default()
        },
        vec![Region {
            name: "main".into(),
            origin: [0; 3],
            size: [1; 3],
            data_version: 3700,
            palette: vec![BlockStateKey::simple("minecraft:air")],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            block_entities: Vec::new(),
            entities: vec![Entity {
                id: "minecraft:text_display".into(),
                local_pos: [8.0; 3],
                rotation: [0.0; 2],
                motion: None,
                data,
            }],
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        Vec::new(),
    )
    .unwrap()
}

fn spawner() -> Scene {
    let mut scene = display();
    let region = &mut scene.regions[0];
    let entity = region.entities.pop().unwrap();
    let mut saved = entity.data;
    saved.insert("id".into(), NbtValue::String(entity.id));
    saved.insert("default_background".into(), NbtValue::Byte(1));
    let mut spawn = NbtCompound::default();
    spawn.insert("entity".into(), NbtValue::Compound(saved));
    let mut data = NbtCompound::default();
    data.insert("SpawnData".into(), NbtValue::Compound(spawn));
    region.palette[0] = BlockStateKey::simple("minecraft:spawner");
    region.block_entities.push(BlockEntity {
        id: "minecraft:mob_spawner".into(),
        local_pos: [0; 3],
        data,
    });
    scene
}

#[test]
fn one_display_respects_quota_and_cancellation_without_whole_quad_buffers() {
    // The generated missing glyph produces exactly one textured quad per character.
    let dir = tempfile::tempdir().unwrap();
    let font = dir.path().join("assets/minecraft/font");
    std::fs::create_dir_all(&font).unwrap();
    std::fs::write(font.join("default.json"), r#"{"providers":[]}"#).unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    check_display(&materials, display(), false);
    check_display(&materials, spawner(), true);
}

fn check_display(materials: &MaterialSet, scene: Scene, nested: bool) {
    let options = Default::default();
    let full =
        prepare_scene_mesh(&scene, Some(materials), &Default::default(), options, None).unwrap();
    if nested {
        assert_eq!(full.report.entities.rendered_block_entities, 1);
        assert_eq!(full.report.entities.quads, GLYPHS as u64 + 1);
    } else {
        assert_eq!(full.report.entities.rendered, 1);
        assert_eq!(full.report.entities.billboards, GLYPHS as u64);
        assert_eq!(full.mesh.pages.len(), 1);
    }
    let (reference, base) = full.mesh.pages.split_last().unwrap();
    let limits = MeshLimits {
        max_quads: 1,
        ..Default::default()
    };
    LARGEST.store(0, Relaxed);
    let error = prepare_scene_stream(&scene, Some(materials), &limits, options)
        .err()
        .expect("the second quad must exceed the limit");
    let limited = LARGEST.swap(0, Relaxed);
    assert_eq!(error.code, "ENTITY_MESH_LIMIT");
    if nested {
        assert_eq!(
            error.message,
            "block detail geometry exceeds cumulative quad/vertex budget"
        );
    } else {
        assert_eq!(error.message, "entity mesh exceeds 1 quads");
    }

    let stream =
        prepare_scene_stream(&scene, Some(materials), &Default::default(), options).unwrap();
    let prepared = LARGEST.swap(0, Relaxed);
    let mut calls = 0;
    let stopped = stream
        .try_stream_pages(None, |batch| {
            calls += 1;
            if calls <= base.len() {
                assert_eq!(batch, base);
                return ControlFlow::Continue(());
            }
            ControlFlow::Break(batch.iter().map(|page| page.quads.len()).sum::<usize>())
        })
        .unwrap();
    let cancelled = LARGEST.load(Relaxed);
    assert_eq!(calls, base.len() + 1);
    assert!(matches!(stopped, ControlFlow::Break(1..=4096)));
    assert!(stream.requires_cpu);
    assert!(!stream.uses_supplemental_portal);
    assert_eq!(stream.report.entities, full.report.entities);
    assert_eq!(stream.render_bounds, full.render_bounds);
    assert_eq!(stream.report.diagnostics, full.report.diagnostics);

    if nested {
        let background = &reference.quads[0];
        let glyph = &reference.quads[1];
        assert_eq!(background.color, [0, 0, 0, 64]);
        assert_eq!(glyph.billboard, BillboardMode::Center);
        assert_eq!(
            stream.textures.get(background.texture).unwrap().rgba,
            [255; 4]
        );
        assert_eq!(
            stream.textures.get(glyph.texture).unwrap().rgba,
            [255, 255, 255, 160]
        );
    }
    let mut base = base.iter();
    let mut expected = reference.quads.iter();
    let replay = stream
        .try_stream_pages(None, |batch| {
            for page in batch {
                if let Some(block) = base.next() {
                    assert_eq!(&page, block);
                    continue;
                }
                assert_eq!(page.origin, reference.origin);
                for quad in &page.quads {
                    let other = expected.next().unwrap();
                    assert_eq!(quad.positions(&page), other.positions(reference));
                    assert_eq!(quad.normal(&page), other.normal(reference));
                    assert_eq!(quad.uvs, other.uvs);
                    assert_eq!(quad.color, other.color);
                    assert_eq!(quad.texture, other.texture);
                    assert_eq!(quad.layer, other.layer);
                    assert_eq!(quad.billboard, other.billboard);
                }
            }
            ControlFlow::<()>::Continue(())
        })
        .unwrap();
    assert_eq!(expected.next(), None);
    assert_eq!(replay, ControlFlow::Continue(full.mesh.statistics));

    let text_bytes = GLYPHS * size_of::<TextQuad>();
    let entity_bytes = GLYPHS * size_of::<EntityQuad>();
    eprintln!(
        "nested={nested} largest allocations: limited={limited}, prepared={prepared}, cancelled={cancelled}; \
         TextQuad[{GLYPHS}]={text_bytes}, EntityQuad[{GLYPHS}]={entity_bytes}"
    );
    assert!(limited.max(prepared).max(cancelled) < text_bytes.min(entity_bytes));
}
