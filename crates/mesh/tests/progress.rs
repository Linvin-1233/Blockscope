mod support;

use blockscope_mesh::{
    ColorBlockCatalog, ColorSnapshot, MeshBuildOptions, MeshLimits, MeshStream,
    build_mesh_parallel_with_options_and_progress, build_mesh_streaming_with_options_and_progress,
};
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicU64, Ordering};
use support::{region as make_region, scene as make_scene};

fn page_scene() -> blockscope_scene::Scene {
    let values = vec![1u32; 16 * 16];
    let region = make_region(
        "main",
        [0, 0, 0],
        [16, 1, 16],
        &["minecraft:air", "minecraft:stone"],
        &values,
    );
    make_scene(vec![region])
}

fn snapshot(scene: &blockscope_scene::Scene) -> (ColorBlockCatalog, ColorSnapshot) {
    let catalog = ColorBlockCatalog::default();
    let states = scene
        .regions
        .iter()
        .flat_map(|region| region.palette.iter().cloned());
    let snapshot = catalog.snapshot(states);
    (catalog, snapshot)
}

fn repeated_batch_scene() -> blockscope_scene::Scene {
    make_scene(vec![make_region(
        "wide",
        [0; 3],
        [16 * 70, 1, 1],
        &["minecraft:stone"],
        &vec![0; 16 * 70],
    )])
}

#[test]
fn sparse_queries_only_project_the_surface_of_a_solid_page() {
    let scene = make_scene(vec![make_region(
        "solid",
        [0; 3],
        [16; 3],
        &["minecraft:stone"],
        &[0; 4096],
    )]);
    let (_, catalog) = snapshot(&scene);
    let queries = AtomicU64::new(0);
    let visible = |_: [i64; 3]| {
        queries.fetch_add(1, Ordering::Relaxed);
        true
    };
    let stats = MeshStream {
        scene: &scene,
        limits: &MeshLimits::default(),
        threads: 1,
        options: MeshBuildOptions::default(),
        progress: None,
    }
    .try_stream_visible_to(&catalog, None, &visible, &mut |_| {
        ControlFlow::<()>::Continue(())
    })
    .unwrap()
    .continue_value()
    .unwrap();
    assert_eq!(stats.quads, 6 * 16 * 16);
    assert_eq!(queries.load(Ordering::Relaxed), 4096 - 14 * 14 * 14);
}

fn dense_model_scene(
    pages: usize,
    faces: usize,
) -> (
    blockscope_scene::Scene,
    impl blockscope_mesh::BlockCatalog + Sync,
) {
    use blockscope_mesh::{BlockCatalog, BlockModel, ResolvedBlock};
    use blockscope_scene::BlockStateKey;
    use std::sync::Arc;

    struct RepeatedFace(ResolvedBlock);
    impl BlockCatalog for RepeatedFace {
        fn resolve(&self, _: &BlockStateKey) -> ResolvedBlock {
            self.0.clone()
        }
    }

    let mut block = ColorBlockCatalog::default().resolve(&BlockStateKey::simple("minecraft:stone"));
    let mut cube = block.model.quads.clone();
    for face in &mut cube {
        face.cullface = None;
    }
    block.model = Arc::new(BlockModel {
        quads: cube.into_iter().cycle().take(faces).collect(),
        is_full_cube: false,
        ambient_occlusion: false,
    });
    let scene = make_scene(vec![make_region(
        "dense",
        [0; 3],
        [(16 * pages) as u32, 16, 16],
        &["minecraft:stone"],
        &vec![0; pages * 4096],
    )]);
    (scene, RepeatedFace(block))
}

#[test]
fn oversized_filtered_pages_stream_alone_and_charge_all_faces() {
    let (scene, catalog) = dense_model_scene(2, 13 * 6);
    let quads = 4096 * 13 * 6;
    let mut limits = MeshLimits {
        max_pages: 2,
        max_quads: 2 * quads,
        max_vertices: 8 * quads,
    };
    let stream = |limits: &MeshLimits, origins: &mut Vec<_>| {
        MeshStream {
            scene: &scene,
            limits,
            threads: 4,
            options: MeshBuildOptions::default(),
            progress: None,
        }
        .try_for_each(
            &catalog,
            Some(&|q| q.normal.iter().sum::<f32>() > 0.),
            |pages| {
                assert_eq!(pages.len(), 1);
                assert_eq!(pages[0].quads.len(), quads / 2);
                origins.push(pages[0].origin);
                ControlFlow::<()>::Continue(())
            },
        )
    };
    let mut origins = Vec::new();
    let stats = stream(&limits, &mut origins)
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(origins, [[0; 3], [16, 0, 0]]);
    assert_eq!(stats.quads, limits.max_quads as u64);
    assert_eq!(stats.vertices, limits.max_vertices as u64);

    origins.clear();
    limits.max_vertices -= 1;
    let err = stream(&limits, &mut origins).unwrap_err();
    assert_eq!(
        err,
        blockscope_mesh::MeshError::limit(format!("mesh exceeds {} vertices", limits.max_vertices))
    );
    assert_eq!(origins, [[0; 3]]);
}

#[test]
fn dense_greedy_page_matches_full_mesh_at_its_merged_limit() {
    let scene = make_scene(vec![make_region(
        "books",
        [0; 3],
        [16; 3],
        &["minecraft:enchanting_table"],
        &vec![0; 4096],
    )]);
    let (_, catalog) = snapshot(&scene);
    let options = MeshBuildOptions::GREEDY;
    let mut limits = MeshLimits::default();
    let full =
        blockscope_mesh::build_mesh_with_options(&scene, &catalog, &limits, options).unwrap();
    limits.max_quads = full.statistics.quads as usize;
    let mut actual = Vec::new();
    let stats = blockscope_mesh::build_mesh_streaming_owned_with_options(
        &scene,
        &catalog,
        &limits,
        4,
        options,
        |pages| actual.extend(pages),
    )
    .unwrap();
    assert_eq!(actual, full.pages);
    assert_eq!(stats, full.statistics);
}

#[test]
fn one_detailed_cell_keeps_stone_pages_in_parallel_batches() {
    let batches = |first| {
        let mut cells = vec![0; 256 * 16 * 16];
        cells[0] = first;
        let scene = make_scene(vec![make_region(
            "wide",
            [0; 3],
            [256, 16, 16],
            &["minecraft:stone", "minecraft:enchanting_table"],
            &cells,
        )]);
        let (_, catalog) = snapshot(&scene);
        let mut sizes = Vec::new();
        MeshStream {
            scene: &scene,
            limits: &MeshLimits::default(),
            threads: 12,
            options: MeshBuildOptions::default(),
            progress: None,
        }
        .try_for_each(
            &catalog,
            Some(&|q| q.normal.iter().sum::<f32>() > 0.),
            |pages| {
                sizes.push(pages.len());
                ControlFlow::<()>::Continue(())
            },
        )
        .unwrap()
        .continue_value()
        .unwrap();
        sizes
    };
    let stone = batches(0);
    assert_eq!(batches(1), stone);
    assert_eq!(stone.iter().sum::<usize>(), 16);
    assert!(stone[0] >= 12, "{stone:?}");
}

#[test]
fn dense_pages_are_split_into_bounded_ordered_batches() {
    let (scene, catalog) = dense_model_scene(5, 9);
    let mut origins = Vec::new();
    let stats = build_mesh_streaming_with_options_and_progress(
        &scene,
        &catalog,
        &MeshLimits::default(),
        4,
        MeshBuildOptions::default(),
        None,
        |pages| {
            let quads: usize = pages.iter().map(|page| page.quads.len()).sum();
            assert!(quads <= 150_000, "{quads} quads in one batch");
            origins.extend(pages.iter().map(|page| page.origin));
        },
    )
    .unwrap();
    assert_eq!(origins, (0..5).map(|i| [16 * i, 0, 0]).collect::<Vec<_>>());
    assert_eq!(stats.quads, 5 * 4096 * 9);
}

fn assert_stream_recovers(scene: &blockscope_scene::Scene, snapshot: &ColorSnapshot) {
    let limits = MeshLimits::default();
    let expected = blockscope_mesh::build_mesh(scene, snapshot, &limits).unwrap();
    let mut pages = Vec::new();
    let statistics = blockscope_mesh::build_mesh_streaming(scene, snapshot, &limits, 4, |chunk| {
        pages.extend_from_slice(chunk)
    })
    .unwrap();
    assert_eq!(pages, expected.pages);
    assert_eq!(statistics, expected.statistics);
}

#[test]
fn filtered_pages_keep_model_order_and_charge_the_complete_mesh() {
    use blockscope_mesh::{MeshErrorCode, MeshStream};
    use std::ops::ControlFlow;

    let scene = page_scene();
    let (_, snapshot) = snapshot(&scene);
    let limits = MeshLimits::default();
    let full = blockscope_mesh::build_mesh(&scene, &snapshot, &limits).unwrap();
    let stream = |limits| MeshStream {
        scene: &scene,
        limits,
        threads: 2,
        options: MeshBuildOptions::default(),
        progress: None,
    };
    let mut actual = Vec::new();
    let stats = stream(&limits)
        .try_for_each(&snapshot, Some(&|q| q.normal[1] > 0.), |pages| {
            actual.extend(pages);
            ControlFlow::<()>::Continue(())
        })
        .unwrap();
    assert_eq!(stats, ControlFlow::Continue(full.statistics.clone()));
    let page = &full.pages[0];
    let expected: Vec<_> = page
        .quads
        .iter()
        .filter(|q| page.quad_normal(q)[1] > 0.)
        .collect();
    assert_eq!(actual[0].quads.iter().collect::<Vec<_>>(), expected);

    let hidden = |_: Vec<blockscope_mesh::MeshPage>| -> ControlFlow<()> {
        panic!("no model face was requested")
    };
    assert_eq!(
        stream(&limits)
            .try_for_each(&snapshot, Some(&|_| false), hidden)
            .unwrap(),
        ControlFlow::Continue(full.statistics)
    );
    let zero_pages = MeshLimits {
        max_pages: 0,
        ..Default::default()
    };
    assert_eq!(
        stream(&zero_pages)
            .try_for_each(&snapshot, Some(&|_| false), hidden)
            .unwrap_err()
            .code,
        MeshErrorCode::PageLimitExceeded
    );
}

#[test]
fn stopped_second_batch_has_no_later_sink_or_progress_callbacks() {
    use std::cell::RefCell;
    use std::ops::ControlFlow;
    use std::rc::Rc;

    let scene = repeated_batch_scene();
    let (_catalog, snapshot) = snapshot(&scene);
    let batches = Rc::new(RefCell::new(Vec::new()));
    let progress = std::sync::Mutex::new(Vec::new());
    let result = blockscope_mesh::try_stream_mesh(
        &scene,
        &snapshot,
        &MeshLimits::default(),
        4,
        MeshBuildOptions::default(),
        Some(&|done, total| progress.lock().unwrap().push((done, total))),
        |pages| {
            let mut batches = batches.borrow_mut();
            batches.push(pages.len());
            if batches.len() == 2 {
                ControlFlow::Break("cancelled")
            } else {
                ControlFlow::Continue(())
            }
        },
    )
    .unwrap();

    assert_eq!(result, ControlFlow::Break("cancelled"));
    assert_eq!(*batches.borrow(), vec![32, 32]);
    assert_eq!(progress.into_inner().unwrap(), vec![(0, 70), (32, 70)]);
    assert_stream_recovers(&scene, &snapshot);
}

#[test]
fn second_batch_limit_error_stops_callbacks_and_allows_another_mesh() {
    let scene = repeated_batch_scene();
    let (_catalog, snapshot) = snapshot(&scene);
    let limits = MeshLimits {
        max_quads: 2100,
        ..Default::default()
    };
    let mut batches = Vec::new();
    let progress = std::sync::Mutex::new(Vec::new());
    let error = build_mesh_streaming_with_options_and_progress(
        &scene,
        &snapshot,
        &limits,
        4,
        MeshBuildOptions::default(),
        Some(&|done, total| progress.lock().unwrap().push((done, total))),
        |pages| batches.push(pages.len()),
    )
    .unwrap_err();

    assert_eq!(
        error.code,
        blockscope_mesh::MeshErrorCode::MeshLimitExceeded
    );
    assert_eq!(batches, vec![32]);
    assert_eq!(progress.into_inner().unwrap(), vec![(0, 70), (32, 70)]);
    assert_stream_recovers(&scene, &snapshot);
}

#[test]
fn second_batch_sink_panic_stops_callbacks_and_allows_another_mesh() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let scene = repeated_batch_scene();
    let (_catalog, snapshot) = snapshot(&scene);
    let mut batches = Vec::new();
    let progress = std::sync::Mutex::new(Vec::new());
    let result = catch_unwind(AssertUnwindSafe(|| {
        build_mesh_streaming_with_options_and_progress(
            &scene,
            &snapshot,
            &MeshLimits::default(),
            4,
            MeshBuildOptions::default(),
            Some(&|done, total| progress.lock().unwrap().push((done, total))),
            |pages| {
                batches.push(pages.len());
                if batches.len() == 2 {
                    panic!("sink failed");
                }
            },
        )
    }));

    let panic = result.expect_err("the sink panic must propagate");
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"sink failed"));
    assert_eq!(batches, vec![32, 32]);
    assert_eq!(progress.into_inner().unwrap(), vec![(0, 70), (32, 70)]);
    assert_stream_recovers(&scene, &snapshot);
}

#[test]
fn parallel_builder_reports_page_progress() {
    let scene = page_scene();
    let (_catalog, snapshot) = snapshot(&scene);
    let limits = MeshLimits::default();
    let calls = AtomicU64::new(0);
    let highest = AtomicU64::new(0);
    let total_seen = AtomicU64::new(0);

    let mesh = build_mesh_parallel_with_options_and_progress(
        &scene,
        &snapshot,
        &limits,
        4,
        MeshBuildOptions::default(),
        Some(&|done, total| {
            calls.fetch_add(1, Ordering::Relaxed);
            highest.fetch_max(done, Ordering::Relaxed);
            total_seen.store(total, Ordering::Relaxed);
        }),
    )
    .unwrap();

    assert_eq!(mesh.statistics.pages, 1);
    assert_eq!(total_seen.load(Ordering::Relaxed), 1);
    assert_eq!(highest.load(Ordering::Relaxed), 1);
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}

#[test]
fn streaming_builder_reports_page_progress() {
    let scene = page_scene();
    let (_catalog, snapshot) = snapshot(&scene);
    let limits = MeshLimits::default();
    let calls = AtomicU64::new(0);
    let highest = AtomicU64::new(0);
    let total_seen = AtomicU64::new(0);
    let mut pages = 0;

    let statistics = build_mesh_streaming_with_options_and_progress(
        &scene,
        &snapshot,
        &limits,
        4,
        MeshBuildOptions::default(),
        Some(&|done, total| {
            calls.fetch_add(1, Ordering::Relaxed);
            highest.fetch_max(done, Ordering::Relaxed);
            total_seen.store(total, Ordering::Relaxed);
        }),
        |chunk| pages += chunk.len(),
    )
    .unwrap();

    assert_eq!(statistics.pages, 1);
    assert_eq!(pages, 1);
    assert_eq!(total_seen.load(Ordering::Relaxed), 1);
    assert_eq!(highest.load(Ordering::Relaxed), 1);
    assert!(calls.load(Ordering::Relaxed) >= 2);
}
