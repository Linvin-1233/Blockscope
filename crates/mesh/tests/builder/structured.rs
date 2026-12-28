use super::*;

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
fn sparse_structured_pages_share_full_palette_ids_with_the_full_builder() {
    let first = make_region(
        "first",
        [0; 3],
        [2, 1, 1],
        &[
            "minecraft:air",
            "minecraft:white_wool",
            "minecraft:stone",
            "minecraft:glass",
        ],
        &[2, 3],
    );
    let later = make_region(
        "later",
        [16, 0, 0],
        [3, 1, 1],
        &[
            "minecraft:dirt",
            "minecraft:stone",
            "minecraft:white_wool",
            "example:unused",
        ],
        &[0, 1, 2],
    );
    let scene = make_scene(vec![first, later]);
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let options = MeshBuildOptions {
        structured: true,
        ..Default::default()
    };
    let full = build_mesh_with_options(&scene, &catalog, &limits, options).unwrap();
    assert_eq!(full.state_id("minecraft:air"), Some(0));
    assert_eq!(full.state_id("minecraft:white_wool"), Some(1));
    assert_eq!(full.state_id("minecraft:stone"), Some(2));
    assert_eq!(full.state_id("minecraft:glass"), Some(3));
    assert_eq!(full.state_id("minecraft:dirt"), Some(4));
    assert_eq!(full.state_id("example:unused"), Some(5));
    assert!(!full.state_model(1).unwrap().quads.is_empty());
    let unused = blockscope_mesh::BlockCatalog::resolve(
        &catalog,
        &blockscope_scene::BlockStateKey::simple("example:unused"),
    );
    assert_eq!(full.state_model(5).unwrap(), unused.model.as_ref());
    assert_eq!(full.states[5].color, unused.color);
    assert!(!unused.model.quads.is_empty());

    let mut mesher = PageMesher::new(&scene, &catalog, &limits, options).unwrap();
    let origins: Vec<_> = mesher.page_origins().collect();
    let pages: Vec<_> = origins
        .into_iter()
        .map(|origin| mesher.build_page(origin).unwrap())
        .collect();
    assert_eq!(pages, full.pages);

    let plain = build_mesh(&scene, &catalog, &limits).unwrap();
    assert_eq!(plain.statistics, full.statistics);
    for (plain, structured) in plain.pages.iter().zip(&full.pages) {
        assert_eq!(plain.quads, structured.quads);
        assert_eq!(plain.float_positions, structured.float_positions);
        assert_eq!(plain.float_normals, structured.float_normals);
    }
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
