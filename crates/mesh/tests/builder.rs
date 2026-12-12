mod support;

use blockscope_mesh::{
    ColorBlockCatalog, MeshBuildOptions, MeshErrorCode, MeshLimits, PageMesher, build_mesh,
    build_mesh_with_options, count_mesh_quads, estimate_mesh_quads,
};
use support::{region as make_region, scene as make_scene};

fn build(scene: &blockscope_scene::Scene, limits: &MeshLimits) -> blockscope_mesh::Mesh {
    let catalog = ColorBlockCatalog::default();
    build_mesh(scene, &catalog, limits).unwrap()
}

fn cross(left: [f32; 3], right: [f32; 3]) -> [f32; 3] {
    [
        left[1] * right[2] - left[2] * right[1],
        left[2] * right[0] - left[0] * right[2],
        left[0] * right[1] - left[1] * right[0],
    ]
}

fn dot(left: [f32; 3], right: [f32; 3]) -> f32 {
    left[0] * right[0] + left[1] * right[1] + left[2] * right[2]
}

#[test]
fn single_cube_emits_six_quads() {
    let region = make_region(
        "main",
        [0, 0, 0],
        [1, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1],
    );
    let mesh = build(&make_scene(vec![region]), &MeshLimits::default());

    assert_eq!(mesh.statistics.quads, 6);
    assert_eq!(mesh.statistics.pages, 1);
    assert_eq!(mesh.statistics.blocks_visited, 1);
    assert_eq!(mesh.statistics.blocks_rendered, 1);
    assert_eq!(mesh.statistics.opaque_quads, 6);
    assert_eq!(mesh.pages.len(), 1);
    assert_eq!(mesh.pages[0].origin, [0, 0, 0]);
    assert_eq!(mesh.pages[0].quads.len(), 6);

    let page = &mesh.pages[0];
    for quad in &page.quads {
        let positions = page.quad_positions(quad);
        let p0 = positions[0];
        let p1 = positions[1];
        let p2 = positions[2];
        let u = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let v = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
        assert!(
            dot(cross(u, v), page.quad_normal(quad)) > 0.0,
            "quad winding should match its normal"
        );
    }
}

#[test]
fn page_mesher_matches_the_full_mesh() {
    let size = [32u32, 16, 16];
    let values = vec![1u32; (size[0] * size[1] * size[2]) as usize];
    let scene = make_scene(vec![make_region(
        "main",
        [0, 0, 0],
        size,
        &["minecraft:air", "minecraft:stone"],
        &values,
    )]);
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let full = build_mesh(&scene, &catalog, &limits).unwrap();

    let mut mesher =
        PageMesher::new(&scene, &catalog, &limits, MeshBuildOptions::default()).unwrap();
    let origins: Vec<_> = mesher.page_origins().collect();
    let pages: Vec<_> = origins
        .into_iter()
        .map(|origin| mesher.build_page(origin).unwrap())
        .collect();

    assert_eq!(pages, full.pages);
}

#[test]
fn page_capacity_tracks_density() {
    let size = [32u32, 16, 16];
    let mut values = vec![0u32; (size[0] * size[1] * size[2]) as usize];
    let index = |x: u32, y: u32, z: u32| (x + size[0] * (z + size[2] * y)) as usize;
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                values[index(x, y, z)] = 1;
            }
        }
    }
    values[index(16, 0, 0)] = 1;

    let scene = make_scene(vec![make_region(
        "main",
        [0, 0, 0],
        size,
        &["minecraft:air", "minecraft:stone"],
        &values,
    )]);
    let mesh = build(&scene, &MeshLimits::default());

    assert_eq!(mesh.pages.len(), 2);
    for page in &mesh.pages {
        assert!(
            page.quads.capacity() <= page.quads.len() * 4 + 64,
            "{} quads reserved {} slots",
            page.quads.len(),
            page.quads.capacity()
        );
    }
}

#[test]
fn quad_count_matches_the_built_mesh() {
    let mut values = vec![0u32; 34 * 34];
    for (index, value) in values.iter_mut().enumerate() {
        if index % 3 == 0 {
            *value = 1;
        }
    }
    let scene = make_scene(vec![make_region(
        "main",
        [0, 0, 0],
        [34, 34, 1],
        &["minecraft:air", "minecraft:stone"],
        &values,
    )]);
    let catalog = ColorBlockCatalog::default();
    let snapshot = catalog.snapshot(
        scene
            .regions
            .iter()
            .flat_map(|region| region.palette.iter().cloned()),
    );

    for threads in [1, 4] {
        let count = count_mesh_quads(
            &scene,
            &snapshot,
            &MeshLimits::default(),
            threads,
            MeshBuildOptions::default(),
        )
        .unwrap();
        let mesh = build_mesh(&scene, &catalog, &MeshLimits::default()).unwrap();
        assert_eq!(count, Some(mesh.statistics.quads), "threads={threads}");

        // Sampling every page must reproduce the exact count.
        let estimate = estimate_mesh_quads(
            &scene,
            &snapshot,
            &MeshLimits::default(),
            usize::MAX,
            threads,
            MeshBuildOptions::default(),
        )
        .unwrap();
        assert_eq!(estimate, mesh.statistics.quads, "threads={threads}");
    }
}

#[test]
fn sampled_quad_estimate_is_deterministic() {
    let mut values = vec![0u32; 34 * 34];
    for (index, value) in values.iter_mut().enumerate() {
        if index % 3 == 0 {
            *value = 1;
        }
    }
    let scene = make_scene(vec![make_region(
        "main",
        [0, 0, 0],
        [34, 34, 1],
        &["minecraft:air", "minecraft:stone"],
        &values,
    )]);
    let catalog = ColorBlockCatalog::default();
    let snapshot = catalog.snapshot(
        scene
            .regions
            .iter()
            .flat_map(|region| region.palette.iter().cloned()),
    );

    let first = estimate_mesh_quads(
        &scene,
        &snapshot,
        &MeshLimits::default(),
        3,
        4,
        MeshBuildOptions::default(),
    )
    .unwrap();
    let second = estimate_mesh_quads(
        &scene,
        &snapshot,
        &MeshLimits::default(),
        3,
        4,
        MeshBuildOptions::default(),
    )
    .unwrap();

    assert!(first > 0);
    assert_eq!(first, second);
}

#[test]
fn quad_count_stops_at_the_quad_limit() {
    let scene = make_scene(vec![make_region(
        "main",
        [0, 0, 0],
        [1, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1],
    )]);
    let catalog = ColorBlockCatalog::default();
    let snapshot = catalog.snapshot(
        scene
            .regions
            .iter()
            .flat_map(|region| region.palette.iter().cloned()),
    );
    let limits = MeshLimits {
        max_quads: 5,
        ..Default::default()
    };

    assert_eq!(
        count_mesh_quads(&scene, &snapshot, &limits, 2, MeshBuildOptions::default()).unwrap(),
        None
    );
}

#[test]
fn adjacent_opaque_cubes_cull_shared_faces() {
    let region = make_region(
        "main",
        [0, 0, 0],
        [2, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1, 1],
    );
    let mesh = build(&make_scene(vec![region]), &MeshLimits::default());

    assert_eq!(mesh.statistics.quads, 10);
    assert_eq!(mesh.statistics.blocks_rendered, 2);
}

#[test]
fn stone_and_glass_keep_the_visible_interface() {
    let region = make_region(
        "main",
        [0, 0, 0],
        [2, 1, 1],
        &["minecraft:air", "minecraft:stone", "minecraft:glass"],
        &[1, 2],
    );
    let mesh = build(&make_scene(vec![region]), &MeshLimits::default());

    assert_eq!(mesh.statistics.quads, 11);
    assert_eq!(mesh.statistics.opaque_quads, 6);
    assert_eq!(mesh.statistics.translucent_quads, 5);
}

#[test]
fn adjacent_glass_culls_shared_faces() {
    let region = make_region(
        "main",
        [0, 0, 0],
        [2, 1, 1],
        &["minecraft:air", "minecraft:glass"],
        &[1, 1],
    );
    let mesh = build(&make_scene(vec![region]), &MeshLimits::default());

    assert_eq!(mesh.statistics.quads, 10);
    assert_eq!(mesh.statistics.translucent_quads, 10);
}

#[test]
fn page_boundary_blocks_go_to_separate_pages() {
    let region = make_region(
        "main",
        [15, 0, 0],
        [2, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1, 1],
    );
    let mesh = build(&make_scene(vec![region]), &MeshLimits::default());

    assert_eq!(mesh.statistics.quads, 10);
    assert_eq!(mesh.pages.len(), 2);
    let origins: Vec<_> = mesh.pages.iter().map(|page| page.origin).collect();
    assert_eq!(origins, vec![[0, 0, 0], [16, 0, 0]]);

    for page in &mesh.pages {
        for quad in &page.quads {
            for position in page.quad_positions(quad) {
                for value in position {
                    assert!(value >= 0.0);
                    assert!(value <= 16.0);
                }
            }
        }
    }
}

#[test]
fn solid_blocks_have_no_interior_faces() {
    let values = vec![1; 27];
    let region = make_region(
        "main",
        [0, 0, 0],
        [3, 3, 3],
        &["minecraft:air", "minecraft:stone"],
        &values,
    );
    let mesh = build(&make_scene(vec![region]), &MeshLimits::default());

    assert_eq!(mesh.statistics.quads, 54);
    assert_eq!(mesh.statistics.blocks_visited, 27);
    assert_eq!(mesh.statistics.blocks_rendered, 27);
}

#[test]
fn equal_states_cull_across_region_boundaries() {
    let west = make_region("west", [0, 0, 0], [1, 1, 1], &["minecraft:glass"], &[0]);
    let east = make_region("east", [1, 0, 0], [1, 1, 1], &["minecraft:glass"], &[0]);
    let mesh = build(&make_scene(vec![west, east]), &MeshLimits::default());

    assert_eq!(mesh.statistics.quads, 10);
    assert_eq!(mesh.statistics.translucent_quads, 10);
}

#[test]
fn cross_page_glass_culls_across_region_boundaries() {
    let west = make_region("west", [15, 0, 0], [1, 1, 1], &["minecraft:glass"], &[0]);
    let east = make_region("east", [16, 0, 0], [1, 1, 1], &["minecraft:glass"], &[0]);
    let mesh = build(&make_scene(vec![west, east]), &MeshLimits::default());

    assert_eq!(mesh.statistics.quads, 10);
    assert_eq!(mesh.statistics.translucent_quads, 10);
    assert_eq!(mesh.pages.len(), 2);
}

#[test]
fn sparse_pages_are_not_counted_against_the_page_limit() {
    let mut values = vec![0u32; 64];
    values[63] = 1;
    let region = make_region(
        "sparse",
        [0, 0, 0],
        [64, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &values,
    );
    let limits = MeshLimits {
        max_pages: 1,
        max_quads: 100,
        max_vertices: 400,
    };
    let mesh = build(&make_scene(vec![region]), &limits);

    assert_eq!(mesh.statistics.pages, 1);
    assert_eq!(mesh.statistics.quads, 6);
    assert_eq!(mesh.statistics.blocks_visited, 16);
}

#[test]
fn negative_page_glass_culls_across_region_boundaries() {
    let west = make_region("west", [-1, 0, 0], [1, 1, 1], &["minecraft:glass"], &[0]);
    let east = make_region("east", [0, 0, 0], [1, 1, 1], &["minecraft:glass"], &[0]);
    let mesh = build(&make_scene(vec![west, east]), &MeshLimits::default());

    assert_eq!(mesh.statistics.quads, 10);
    assert_eq!(mesh.statistics.translucent_quads, 10);
    assert_eq!(mesh.pages.len(), 2);
}

#[test]
fn unknown_blocks_are_counted_and_visible() {
    let region = make_region(
        "main",
        [0, 0, 0],
        [1, 1, 1],
        &["minecraft:air", "modded:unknown"],
        &[1],
    );
    let mesh = build(&make_scene(vec![region]), &MeshLimits::default());

    assert_eq!(mesh.statistics.quads, 6);
    assert_eq!(mesh.statistics.unknown_blocks, 1);
    assert_eq!(mesh.pages[0].quads[0].color, [255, 0, 255, 255]);
}

#[test]
fn adjacent_partial_blocks_cull_shared_boundaries() {
    let region = make_region(
        "main",
        [0, 0, 0],
        [2, 1, 1],
        &["minecraft:air", "minecraft:oak_slab"],
        &[1, 1],
    );
    let scene = make_scene(vec![region]);
    let mesh = build(&scene, &MeshLimits::default());

    assert_eq!(mesh.statistics.quads, 10);
    assert_eq!(mesh.statistics.blocks_rendered, 2);
}

#[test]
fn parallel_mesh_matches_serial_across_pages_and_regions() {
    use blockscope_mesh::{ColorSnapshot, build_mesh_parallel};

    let west_values: Vec<u32> = (0..40 * 10 * 40).map(|index| (index % 3) as u32).collect();
    let west = make_region(
        "west",
        [-20, -5, -20],
        [40, 10, 40],
        &["minecraft:air", "minecraft:stone", "minecraft:oak_stairs"],
        &west_values,
    );
    let east_values: Vec<u32> = (0..20 * 10 * 20).map(|index| (index % 2) as u32).collect();
    let east = make_region(
        "east",
        [10, 0, 10],
        [20, 10, 20],
        &["minecraft:glass", "minecraft:stone"],
        &east_values,
    );
    let scene = make_scene(vec![west, east]);

    let catalog = ColorBlockCatalog::default();
    let states = scene
        .regions
        .iter()
        .flat_map(|region| region.palette.iter().cloned());
    let snapshot: ColorSnapshot = catalog.snapshot(states);

    let serial = build_mesh(&scene, &snapshot, &MeshLimits::default()).unwrap();
    for threads in [2, 4, 8] {
        let parallel =
            build_mesh_parallel(&scene, &snapshot, &MeshLimits::default(), threads).unwrap();
        assert_eq!(serial, parallel, "threads={threads}");
    }

    let serial_error = build_mesh(&scene, &snapshot, &MeshLimits::small()).unwrap_err();
    let parallel_error =
        build_mesh_parallel(&scene, &snapshot, &MeshLimits::small(), 4).unwrap_err();
    assert_eq!(serial_error.code, parallel_error.code);
}

#[test]
fn streaming_builder_matches_the_full_mesh() {
    use blockscope_mesh::{ColorSnapshot, build_mesh_streaming};

    let values: Vec<u32> = (0..128 * 10 * 128)
        .map(|index| (index % 3) as u32)
        .collect();
    let region = make_region(
        "main",
        [0, 0, 0],
        [128, 10, 128],
        &["minecraft:air", "minecraft:stone", "minecraft:glass"],
        &values,
    );
    let scene = make_scene(vec![region]);
    let catalog = ColorBlockCatalog::default();
    let states = scene
        .regions
        .iter()
        .flat_map(|region| region.palette.iter().cloned());
    let snapshot: ColorSnapshot = catalog.snapshot(states);

    let full = build_mesh(&scene, &snapshot, &MeshLimits::default()).unwrap();
    let mut pages = Vec::new();
    let statistics = build_mesh_streaming(&scene, &snapshot, &MeshLimits::default(), 4, |chunk| {
        pages.extend_from_slice(chunk)
    })
    .unwrap();

    assert_eq!(statistics, full.statistics);
    assert_eq!(pages, full.pages);
}

#[test]
fn owned_streaming_builder_matches_the_borrowed_builder() {
    use blockscope_mesh::{ColorSnapshot, build_mesh_streaming, build_mesh_streaming_owned};

    let values: Vec<u32> = (0..32 * 4 * 32).map(|index| (index % 3) as u32).collect();
    let region = make_region(
        "main",
        [0, 0, 0],
        [32, 4, 32],
        &["minecraft:air", "minecraft:stone", "minecraft:glass"],
        &values,
    );
    let scene = make_scene(vec![region]);
    let catalog = ColorBlockCatalog::default();
    let states = scene
        .regions
        .iter()
        .flat_map(|region| region.palette.iter().cloned());
    let snapshot: ColorSnapshot = catalog.snapshot(states);

    let mut borrowed_pages = Vec::new();
    let borrowed_statistics =
        build_mesh_streaming(&scene, &snapshot, &MeshLimits::default(), 4, |chunk| {
            borrowed_pages.extend_from_slice(chunk)
        })
        .unwrap();

    let mut owned_pages = Vec::new();
    let owned_statistics =
        build_mesh_streaming_owned(&scene, &snapshot, &MeshLimits::default(), 4, |chunk| {
            owned_pages.extend(chunk)
        })
        .unwrap();

    assert_eq!(borrowed_statistics, owned_statistics);
    assert_eq!(borrowed_pages, owned_pages);
}

#[test]
fn stopped_sink_takes_precedence_over_limits_on_later_batches() {
    use std::ops::ControlFlow;
    let scene = make_scene(vec![make_region(
        "wide",
        [0; 3],
        [16 * 70, 1, 1],
        &["minecraft:stone"],
        &vec![0; 16 * 70],
    )]);
    let catalog = ColorBlockCatalog::default();
    let snapshot = catalog.snapshot(scene.regions[0].palette.clone());
    let limits = MeshLimits {
        max_quads: 2100,
        ..Default::default()
    };
    let mut seen = 0;
    let progress = std::sync::Mutex::new(Vec::new());
    let result = blockscope_mesh::try_stream_mesh(
        &scene,
        &snapshot,
        &limits,
        4,
        MeshBuildOptions::default(),
        Some(&|done, _| progress.lock().unwrap().push(done)),
        |pages| {
            seen += pages.len();
            ControlFlow::Break("disk full")
        },
    )
    .unwrap();
    assert_eq!(result, ControlFlow::Break("disk full"));
    assert!(seen > 0 && seen < 70);
    assert_eq!(progress.into_inner().unwrap(), vec![0]);
    assert_eq!(
        build_mesh(&scene, &snapshot, &limits).unwrap_err().code,
        MeshErrorCode::MeshLimitExceeded
    );
}

#[test]
fn streaming_builder_enforces_limits() {
    use blockscope_mesh::{ColorSnapshot, build_mesh_streaming};

    let region = make_region(
        "main",
        [0, 0, 0],
        [2, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1, 1],
    );
    let scene = make_scene(vec![region]);
    let catalog = ColorBlockCatalog::default();
    let states = scene
        .regions
        .iter()
        .flat_map(|region| region.palette.iter().cloned());
    let snapshot: ColorSnapshot = catalog.snapshot(states);
    let limits = MeshLimits {
        max_pages: 10,
        max_quads: 5,
        max_vertices: 100,
    };

    let error = build_mesh_streaming(&scene, &snapshot, &limits, 1, |_| {}).unwrap_err();
    assert_eq!(error.code, MeshErrorCode::MeshLimitExceeded);
}

#[test]
fn all_air_scene_produces_an_empty_mesh() {
    let region = make_region("main", [0, 0, 0], [2, 1, 1], &["minecraft:air"], &[0, 0]);
    let mesh = build(&make_scene(vec![region]), &MeshLimits::default());

    assert_eq!(mesh.statistics.quads, 0);
    assert_eq!(mesh.statistics.pages, 0);
    assert_eq!(mesh.statistics.blocks_visited, 0);
    assert_eq!(mesh.statistics.blocks_rendered, 0);
    assert!(mesh.pages.is_empty());
}

#[test]
fn mesh_limits_are_enforced() {
    let region = make_region(
        "main",
        [0, 0, 0],
        [1, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1],
    );
    let scene = make_scene(vec![region]);
    let limits = MeshLimits {
        max_pages: 10,
        max_quads: 5,
        max_vertices: 100,
    };

    let error = build_mesh(&scene, &ColorBlockCatalog::default(), &limits).unwrap_err();
    assert_eq!(error.code, MeshErrorCode::MeshLimitExceeded);
}

#[test]
fn ambient_occlusion_darkens_contact_vertices() {
    let region = make_region(
        "main",
        [0, 0, 0],
        [2, 2, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1, 0, 0, 1],
    );
    let scene = make_scene(vec![region]);
    let mesh = build(&scene, &MeshLimits::default());

    assert!(
        mesh.pages[0]
            .quads
            .iter()
            .any(|quad| (0..4).any(|index| quad.ambient_occlusion(index) < 0.99))
    );
    assert!(
        mesh.pages[0]
            .quads
            .iter()
            .all(|quad| (0..4).all(|index| quad.ambient_occlusion(index) > 0.0))
    );
}

#[test]
fn mesh_is_deterministic() {
    let region = make_region(
        "main",
        [0, 0, 0],
        [3, 2, 2],
        &["minecraft:air", "minecraft:stone", "minecraft:glass"],
        &[1, 1, 0, 0, 2, 1, 0, 0, 1, 0, 0, 0],
    );
    let scene = make_scene(vec![region]);
    let first = build(&scene, &MeshLimits::default());
    let second = build(&scene, &MeshLimits::default());

    assert_eq!(first, second);
}

#[test]
fn structured_mode_emits_one_instance_per_rendered_block() {
    use blockscope_mesh::MeshBuildOptions;
    // A 2x1x2 floor of stone: every block renders, every block exposes at
    // least its top face, so every block gets an instance record.
    let region = make_region(
        "main",
        [0, 0, 0],
        [2, 1, 2],
        &["minecraft:air", "minecraft:stone"],
        &[1, 1, 1, 1],
    );
    let scene = make_scene(vec![region]);
    let mesh = build_mesh_with_options(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
    )
    .unwrap();

    let instances: Vec<_> = mesh
        .pages
        .iter()
        .flat_map(|page| page.instances.iter())
        .collect();
    assert_eq!(instances.len(), 4, "one instance per rendered block");
    for instance in &instances {
        assert_eq!(instance.state_id, mesh.state_id("minecraft:stone").unwrap());
        // Each floor block touches two siblings of the same state, so two of
        // its six faces are culled by the neighbour rule.
        assert_eq!(instance.visible_quads.len(), 4);
        assert_eq!(instance.ao.len(), 4, "one AO per visible quad");
    }
    // Page-local positions in block units.
    let positions: Vec<[i32; 3]> = instances.iter().map(|instance| instance.position).collect();
    assert!(positions.contains(&[0, 0, 0]));
    assert!(positions.contains(&[1, 0, 1]));
}

#[test]
fn structured_mode_skips_fully_enclosed_blocks() {
    use blockscope_mesh::MeshBuildOptions;
    // A 3x3x3 cube: the centre block is occluded on all six faces and emits
    // no quads, so it must not get an instance either.
    let region = make_region(
        "main",
        [0, 0, 0],
        [3, 3, 3],
        &["minecraft:air", "minecraft:stone"],
        &[1; 27],
    );
    let scene = make_scene(vec![region]);
    let mesh = build_mesh_with_options(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
    )
    .unwrap();

    let instances: Vec<_> = mesh
        .pages
        .iter()
        .flat_map(|page| page.instances.iter())
        .collect();
    assert!(
        instances
            .iter()
            .all(|instance| instance.position != [1, 1, 1]),
        "the enclosed centre must have no instance"
    );
    // 27 blocks minus the enclosed centre.
    assert_eq!(instances.len(), 26);
}

#[test]
fn structured_mode_masks_neighbour_occluded_faces() {
    use blockscope_mesh::MeshBuildOptions;
    // Two adjacent stones: each exposes five faces, and the face that touches
    // the other stone is culled. The instance must record exactly the five
    // visible quad indices, not six.
    let region = make_region(
        "main",
        [0, 0, 0],
        [2, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1, 1],
    );
    let scene = make_scene(vec![region]);
    let mesh = build_mesh_with_options(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
    )
    .unwrap();

    let model = mesh
        .state_model(mesh.state_id("minecraft:stone").unwrap())
        .unwrap();
    let instances: Vec<_> = mesh
        .pages
        .iter()
        .flat_map(|page| page.instances.iter())
        .collect();
    assert_eq!(instances.len(), 2);
    for instance in &instances {
        assert_eq!(instance.visible_quads.len(), 5);
        for &index in &instance.visible_quads {
            assert!(index < model.quads.len() as u8);
        }
    }
    // The two blocks culled opposite faces: the set of visible quad indices
    // differs between them.
    assert_ne!(instances[0].visible_quads, instances[1].visible_quads);
}

#[test]
fn structured_mode_leaves_quads_unchanged() {
    use blockscope_mesh::MeshBuildOptions;
    // Structured mode is additive. The quad stream must be byte-identical to
    // the default build so goldens and the arena path are untouched.
    let region = make_region(
        "main",
        [0, 0, 0],
        [3, 2, 2],
        &["minecraft:air", "minecraft:stone", "minecraft:glass"],
        &[1, 1, 0, 0, 2, 1, 0, 0, 1, 0, 0, 0],
    );
    let scene = make_scene(vec![region]);
    let plain = build_mesh_with_options(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        MeshBuildOptions::default(),
    )
    .unwrap();
    let structured = build_mesh_with_options(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
    )
    .unwrap();

    assert_eq!(plain.statistics, structured.statistics);
    assert_eq!(plain.pages.len(), structured.pages.len());
    for (plain_page, structured_page) in plain.pages.iter().zip(&structured.pages) {
        assert_eq!(plain_page.origin, structured_page.origin);
        assert_eq!(plain_page.quads, structured_page.quads);
        assert_eq!(plain_page.float_positions, structured_page.float_positions);
    }
    assert!(plain.pages.iter().all(|page| page.instances.is_empty()));
    assert!(plain.states().next().is_none());
}

#[test]
fn structured_mode_shares_state_ids_across_regions() {
    use blockscope_mesh::MeshBuildOptions;
    // The same state in two regions must resolve to one canonical state id so
    // the state table has one entry.
    let a = make_region(
        "a",
        [0, 0, 0],
        [1, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1],
    );
    let b = make_region(
        "b",
        [16, 0, 0],
        [1, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1],
    );
    let scene = make_scene(vec![a, b]);
    let mesh = build_mesh_with_options(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
    )
    .unwrap();

    let stone = mesh.state_id("minecraft:stone").unwrap();
    let instances: Vec<_> = mesh
        .pages
        .iter()
        .flat_map(|page| page.instances.iter())
        .collect();
    assert_eq!(instances.len(), 2);
    assert!(instances.iter().all(|instance| instance.state_id == stone));
    // The state table is dense over every palette entry, including air, so
    // ids index directly. Air resolves to the empty model.
    assert_eq!(mesh.states().count(), 2);
    let air = mesh.state_id("minecraft:air").unwrap();
    assert!(mesh.state_model(air).unwrap().quads.is_empty());
}

#[test]
fn structured_mode_refuses_greedy_merging() {
    // Greedy merging collapses quads across blocks, so per-block instances
    // would no longer describe the quad stream. The combination is refused.
    let region = make_region(
        "main",
        [0, 0, 0],
        [2, 1, 2],
        &["minecraft:air", "minecraft:stone"],
        &[1, 1, 1, 1],
    );
    let scene = make_scene(vec![region]);
    let error = build_mesh_with_options(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        MeshBuildOptions {
            greedy: true,
            structured: true,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(error.code, MeshErrorCode::InvalidOptions);
    assert_eq!(error.code.as_str(), "INVALID_MESH_OPTIONS");
}

#[test]
fn page_mesher_refuses_greedy_merging_with_structured_output() {
    // PageMesher builds one page at a time for the residency session. It has to
    // refuse the same combination the full builders refuse: with greedy on,
    // every model quad goes into the pending merge list, so the page quads stay
    // empty and an instance would record a zero-length quad_range.
    let region = make_region(
        "main",
        [0, 0, 0],
        [2, 1, 2],
        &["minecraft:air", "minecraft:stone"],
        &[1, 1, 1, 1],
    );
    let scene = make_scene(vec![region]);
    let error = PageMesher::new(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        MeshBuildOptions {
            greedy: true,
            structured: true,
            ..Default::default()
        },
    )
    .err()
    .expect("greedy merging with structured output must be refused");
    assert_eq!(error.code, MeshErrorCode::InvalidOptions);
}

#[test]
fn structured_mode_records_the_page_quad_range_per_instance() {
    // Each instance owns exactly the page quads its visible model quads
    // produced, in order, so a shared-geometry consumer can subtract them
    // from its own arena without touching Quad.
    let region = make_region(
        "main",
        [0, 0, 0],
        [2, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1, 1],
    );
    let scene = make_scene(vec![region]);
    let mesh = build_mesh_with_options(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
    )
    .unwrap();

    let page = &mesh.pages[0];
    assert_eq!(page.instances.len(), 2);
    for instance in &page.instances {
        let (start, end) = instance.quad_range;
        assert_eq!(
            (end - start) as usize,
            instance.visible_quads.len(),
            "quad range length equals visible model quads"
        );
        assert!(end as usize <= page.quads.len());
    }
    // The two ranges are disjoint and together cover the page's quads.
    let (a, b) = (page.instances[0].quad_range, page.instances[1].quad_range);
    assert_eq!(a.1, b.0, "ranges are consecutive in block order");
    assert_eq!(b.1 as usize, page.quads.len());
}
