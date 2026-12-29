mod support;

use blockscope_mesh::{
    BlockCatalog, ColorBlockCatalog, ColorSnapshot, MeshBuildOptions, MeshErrorCode, MeshLimits,
    PageMesher, ResolvedBlock, SurfaceCatalog, block_render_bounds, build_mesh,
    build_mesh_parallel_with_options, build_mesh_streaming_owned_with_options,
    build_mesh_streaming_with_options, build_mesh_with_options, count_mesh_quads,
    estimate_mesh_quads, region_palette_id,
};
use blockscope_scene::{BlockStateKey, Scene};
use std::collections::BTreeSet;
use support::{region, region_states, scene};

struct SuppressedCatalog {
    base: ColorSnapshot,
    positions: BTreeSet<[i64; 3]>,
}

impl SuppressedCatalog {
    fn new(scene: &Scene, positions: impl IntoIterator<Item = [i64; 3]>) -> Self {
        let base = ColorBlockCatalog::default()
            .snapshot(scene.regions.iter().flat_map(|r| r.palette.iter().cloned()));
        Self {
            base,
            positions: positions.into_iter().collect(),
        }
    }
}

impl BlockCatalog for SuppressedCatalog {
    fn resolve(&self, state: &BlockStateKey) -> ResolvedBlock {
        self.base.resolve(state)
    }

    fn has_model_suppression(&self) -> bool {
        !self.positions.is_empty()
    }

    fn suppress_model_at(&self, position: [i64; 3]) -> bool {
        self.positions.contains(&position)
    }
}

#[test]
fn one_equal_state_is_suppressed_without_exposing_its_neighbors() {
    for x in [-17, -16, -1, 0, 15, 16] {
        // Separate regions and a later overlapping region exercise ownership as
        // well as positive/negative page seams. The original owner is hidden.
        let scene = scene(vec![
            region("hidden", [x, 0, 0], [1; 3], &["minecraft:dirt"], &[0]),
            region("replacement", [x, 0, 0], [1; 3], &["minecraft:stone"], &[0]),
            region(
                "retained",
                [x + 1, 0, 0],
                [1; 3],
                &["minecraft:stone"],
                &[0],
            ),
        ]);
        let catalog = SuppressedCatalog::new(&scene, [[x, 0, 0]]);
        let limits = MeshLimits {
            max_quads: 5,
            max_vertices: 20,
            ..Default::default()
        };
        let plain = build_mesh(&scene, &catalog, &limits).unwrap();
        assert_eq!(
            plain.statistics.quads, 5,
            "x={x}: the shared face remains culled"
        );
        assert_eq!(plain.statistics.blocks_visited, 2);
        assert_eq!(plain.statistics.blocks_rendered, 2);
        assert_eq!(plain.statistics.unknown_blocks, 0);
        for page in &plain.pages {
            for quad in &page.quads {
                for position in quad.positions(page) {
                    let world_x = f64::from(page.origin[0]) + f64::from(position[0]);
                    assert!(world_x >= (x + 1) as f64 && world_x <= (x + 2) as f64);
                }
            }
        }

        for options in [
            MeshBuildOptions::default(),
            MeshBuildOptions {
                structured: true,
                ..Default::default()
            },
            MeshBuildOptions::GREEDY,
        ] {
            let serial = build_mesh_with_options(&scene, &catalog, &limits, options).unwrap();
            assert_eq!(serial.statistics, plain.statistics);
            let parallel =
                build_mesh_parallel_with_options(&scene, &catalog, &limits, 4, options).unwrap();
            assert_eq!(parallel.pages, serial.pages);
            assert_eq!(parallel.statistics, serial.statistics);

            let mut borrowed_pages = Vec::new();
            let borrowed_stats =
                build_mesh_streaming_with_options(&scene, &catalog, &limits, 4, options, |pages| {
                    borrowed_pages.extend_from_slice(pages)
                })
                .unwrap();
            assert_eq!(borrowed_pages, serial.pages);
            assert_eq!(borrowed_stats, serial.statistics);
            let mut owned_pages = Vec::new();
            let owned_stats = build_mesh_streaming_owned_with_options(
                &scene,
                &catalog,
                &limits,
                4,
                options,
                |pages| owned_pages.extend(pages),
            )
            .unwrap();
            assert_eq!(owned_pages, serial.pages);
            assert_eq!(owned_stats, serial.statistics);

            let mut mesher = PageMesher::new(&scene, &catalog, &limits, options).unwrap();
            let origins: Vec<_> = mesher.page_origins().collect();
            let mut paged = Vec::new();
            for origin in origins {
                let page = mesher.build_page(origin).unwrap();
                if !page.quads.is_empty() {
                    paged.push(page);
                }
            }
            assert_eq!(paged, serial.pages);
            if options.structured {
                let instances: Vec<_> = serial.pages.iter().flat_map(|p| &p.instances).collect();
                assert_eq!(instances.len(), 1);
                assert_eq!(instances[0].visible_quads.len(), 5);
            }
            for threads in [1, 4] {
                assert_eq!(
                    count_mesh_quads(&scene, &catalog, &limits, threads, options).unwrap(),
                    Some(5)
                );
                assert_eq!(
                    estimate_mesh_quads(&scene, &catalog, &limits, usize::MAX, threads, options)
                        .unwrap(),
                    5
                );
            }
        }
    }
}

#[test]
fn framing_keeps_overhangs_at_the_same_local_offset_as_replaced_models() {
    // The retained banner wins a region overlap and has the same page-local
    // offset as an unrelated, replaced cell. Include both supported extremes.
    let mut mismatches = Vec::new();
    for x in [16, -16, i64::from(i32::MIN), i64::from(i32::MAX)] {
        let replaced_x = x.rem_euclid(16);
        let scene = scene(vec![
            region("covered", [x, 0, 0], [1; 3], &["minecraft:stone"], &[0]),
            region(
                "banner",
                [x, 0, 0],
                [1; 3],
                &["minecraft:white_banner"],
                &[0],
            ),
            region(
                "replaced",
                [replaced_x, 0, 0],
                [1; 3],
                &["minecraft:player_head"],
                &[0],
            ),
        ]);
        let catalog = SuppressedCatalog::new(&scene, [[replaced_x, 0, 0]]);
        let options = MeshBuildOptions::default();
        let limits = MeshLimits::default();
        let mesh = build_mesh_with_options(&scene, &catalog, &limits, options).unwrap();
        let mut expected = scene.bounds;
        for page in &mesh.pages {
            for quad in &page.quads {
                for position in quad.positions(page) {
                    for (axis, local) in position.into_iter().enumerate() {
                        let world = f64::from(page.origin[axis]) + f64::from(local);
                        expected.min[axis] = expected.min[axis].min(world.floor() as i64);
                        expected.max_exclusive[axis] =
                            expected.max_exclusive[axis].max(world.ceil() as i64);
                    }
                }
            }
        }
        assert_ne!(
            expected, scene.bounds,
            "banner at {x} must overhang the scene"
        );
        let actual = block_render_bounds(&scene, &catalog, &limits, options).unwrap();
        if actual != expected {
            mismatches.push((x, actual, expected));
        }
    }
    assert!(
        mismatches.is_empty(),
        "framing differs from emitted geometry: {mismatches:?}"
    );
}

#[test]
fn framing_rejects_an_unrepresentable_region_end_even_if_the_cell_is_air() {
    let scene = scene(vec![region(
        "edge",
        [i64::from(i32::MAX), 0, 0],
        [2, 1, 1],
        &["minecraft:stone", "minecraft:air"],
        &[0, 1],
    )]);
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let mesh = build_mesh(&scene, &catalog, &limits).unwrap();
    assert_eq!(mesh.statistics.quads, 6);
    let error =
        block_render_bounds(&scene, &catalog, &limits, MeshBuildOptions::default()).unwrap_err();
    assert_eq!(error.code, MeshErrorCode::CoordinateOverflow);
    assert!(
        error.to_string().contains("page origin 2147483648"),
        "{error}"
    );
}

#[test]
fn surface_caches_preserve_position_suppression_and_original_coverage() {
    let scene = scene(vec![region(
        "pair",
        [-1, 0, 0],
        [2, 1, 1],
        &["minecraft:stone"],
        &[0, 0],
    )]);
    let catalog = SuppressedCatalog::new(&scene, [[-1, 0, 0]]);
    let (charged, _) = SurfaceCatalog::try_new(&scene, &catalog, |_| Ok(())).unwrap();
    for surfaces in [SurfaceCatalog::new(&scene, &catalog), charged] {
        let mut scratch = surfaces.scratch().unwrap();
        for (world, expected) in [([-1, 0, 0], 0), ([0, 0, 0], 5)] {
            let faces: Vec<_> = scratch
                .faces(&surfaces, world, |p| {
                    region_palette_id(&scene.regions[0], p.map(i64::from)).map(|id| [0, id])
                })
                .collect();
            assert_eq!(faces.len(), expected);
        }
    }
}

#[test]
fn model_suppression_keeps_pure_fluids_and_waterlogged_layers() {
    let mut slab = BlockStateKey::simple("minecraft:oak_slab");
    slab.properties.insert("type".into(), "bottom".into());
    slab.properties.insert("waterlogged".into(), "true".into());
    let water = BlockStateKey::simple("minecraft:water");
    let scene = scene(vec![region_states(
        "wet",
        [-1, 0, 0],
        [2, 1, 1],
        &[slab, water],
        &[0, 1],
    )]);
    let catalog = SuppressedCatalog::new(&scene, [[-1, 0, 0], [0, 0, 0]]);
    let limits = MeshLimits::default();
    let original = build_mesh(&scene, &catalog.base, &limits).unwrap();
    let suppressed = build_mesh_with_options(
        &scene,
        &catalog,
        &limits,
        MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(suppressed.statistics.quads > 0);
    assert_eq!(
        suppressed.statistics.translucent_quads,
        original.statistics.translucent_quads
    );
    assert_eq!(suppressed.statistics.opaque_quads, 0);
    assert!(suppressed.pages.iter().all(|p| p.instances.is_empty()));
    for threads in [1, 4] {
        assert_eq!(
            count_mesh_quads(&scene, &catalog, &limits, threads, Default::default()).unwrap(),
            Some(suppressed.statistics.quads)
        );
    }
}

#[test]
fn fully_suppressed_models_keep_cell_statistics_but_emit_no_pages() {
    let scene = scene(vec![region(
        "unknown",
        [-1, 0, 0],
        [2, 1, 1],
        &["test:unknown"],
        &[0, 0],
    )]);
    let catalog = SuppressedCatalog::new(&scene, [[-1, 0, 0], [0, 0, 0]]);
    let limits = MeshLimits {
        max_quads: 0,
        max_vertices: 0,
        ..Default::default()
    };
    let options = MeshBuildOptions {
        structured: true,
        ..Default::default()
    };
    let serial = build_mesh_with_options(&scene, &catalog, &limits, options).unwrap();
    assert!(serial.pages.is_empty());
    assert_eq!(serial.statistics.blocks_visited, 2);
    assert_eq!(serial.statistics.blocks_rendered, 2);
    assert_eq!(serial.statistics.unknown_blocks, 2);
    assert_eq!(serial.statistics.quads, 0);
    assert_eq!(serial.statistics.vertices, 0);
    assert_eq!(serial.statistics.pages, 0);
    let parallel = build_mesh_parallel_with_options(&scene, &catalog, &limits, 4, options).unwrap();
    assert_eq!(parallel.statistics, serial.statistics);
    let streamed =
        build_mesh_streaming_owned_with_options(&scene, &catalog, &limits, 4, options, |_| {
            panic!("fully suppressed models must not emit a page")
        })
        .unwrap();
    assert_eq!(streamed, serial.statistics);
    assert_eq!(
        count_mesh_quads(&scene, &catalog, &limits, 4, options).unwrap(),
        Some(0)
    );
    assert_eq!(
        estimate_mesh_quads(&scene, &catalog, &limits, 2, 4, options).unwrap(),
        0
    );
}

#[test]
fn default_catalog_path_does_not_query_per_position_suppression() {
    struct DefaultCatalog(ColorSnapshot);
    impl BlockCatalog for DefaultCatalog {
        fn resolve(&self, state: &BlockStateKey) -> ResolvedBlock {
            self.0.resolve(state)
        }
        fn suppress_model_at(&self, _: [i64; 3]) -> bool {
            panic!("default catalogs must not query per-cell suppression")
        }
    }
    let scene = scene(vec![region(
        "cube",
        [0; 3],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let snapshot = SuppressedCatalog::new(&scene, []).base;
    let mesh = build_mesh(&scene, &DefaultCatalog(snapshot), &MeshLimits::default()).unwrap();
    assert_eq!(mesh.statistics.quads, 6);
}
