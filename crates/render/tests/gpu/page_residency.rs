use super::*;

#[test]
fn gpu_page_residency_matches_the_full_mesh() {
    let scene = four_page_scene();
    let mesh = build(&scene);
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU page residency test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let mesher = PageMesher::new(&scene, &catalog, &limits, MeshBuildOptions::default()).unwrap();
    let mut pages = PageResidencySession::new(
        mesher,
        &scene,
        &options,
        None,
        4,
        4 * PageResidencySession::slot_bytes(),
        4,
    )
    .unwrap();

    let expected = flat.render_frame(&options).unwrap();
    let actual = pages.render_frame(&options).unwrap();
    assert_eq!(actual.rgba, expected.rgba);
    assert_eq!(actual.statistics.resident_pages, 4);
    assert_eq!(actual.statistics.missing_pages, 0);
}

#[test]
fn gpu_page_residency_keeps_offscreen_pages_when_the_view_needs_no_upload() {
    let scene = four_page_scene();
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let options = options(RenderBackend::Gpu);
    let mesher = PageMesher::new(&scene, &catalog, &limits, MeshBuildOptions::default()).unwrap();
    let mut pages = PageResidencySession::new(
        mesher,
        &scene,
        &options,
        None,
        2,
        2 * PageResidencySession::slot_bytes(),
        2,
    )
    .unwrap();

    let statistics = match pages.render_frame_no_readback(&options) {
        Ok(statistics) => statistics,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU page residency test: {error}");
            return;
        }
        Err(error) => panic!("GPU page residency failed: {error}"),
    };
    assert_eq!(statistics.total_regions, 4);
    assert_eq!(statistics.resident_pages, 2);
    assert_eq!(statistics.missing_pages, 2);

    let mut zoom = options.clone();
    zoom.camera_target = Some([0.5, 0.5, 0.5]);
    zoom.camera_zoom = Some(8.0);
    let statistics = pages.render_frame_no_readback(&zoom).unwrap();
    assert_eq!(statistics.resident_pages, 2);
    assert_eq!(statistics.evicted_pages, 0);
    assert_eq!(statistics.missing_pages, 0);
}

/// A 16^3 checkerboard exposes three faces per block: 12,288 quads, the
/// maximum any page of full cubes can reach without greedy meshing.
fn checkerboard_scene() -> Scene {
    let mut values = Vec::with_capacity(16 * 16 * 16);
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                values.push(((x + y + z) % 2) as u32);
            }
        }
    }
    scene(vec![region(
        "main",
        [0, 0, 0],
        [16, 16, 16],
        &["minecraft:air", "minecraft:stone"],
        &values,
    )])
}

#[test]
fn gpu_page_residency_arena_is_one_buffer() {
    let scene = four_page_scene();
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let options = options(RenderBackend::Gpu);
    let mesher = PageMesher::new(&scene, &catalog, &limits, MeshBuildOptions::default()).unwrap();
    let mut pages = PageResidencySession::new(
        mesher,
        &scene,
        &options,
        None,
        4,
        4 * PageResidencySession::slot_bytes(),
        4,
    )
    .unwrap();

    let statistics = match pages.render_frame_no_readback(&options) {
        Ok(statistics) => statistics,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU page residency test: {error}");
            return;
        }
        Err(error) => panic!("GPU page residency failed: {error}"),
    };
    assert_eq!(statistics.resident_pages, 4);
    // Every resident page shares one arena; nothing else is allocated per page.
    assert_eq!(pages.arena_buffers(), 1);
    assert_eq!(pages.vertex_buffer_binds_per_frame(), 1);
}

#[test]
fn gpu_page_residency_converges_on_a_static_camera() {
    let scene = four_page_scene();
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let options = options(RenderBackend::Gpu);
    let mesher = PageMesher::new(&scene, &catalog, &limits, MeshBuildOptions::default()).unwrap();
    // One page per frame: the first frame cannot satisfy all four pages, so
    // convergence depends on later frames finishing the work.
    let mut pages = PageResidencySession::new(
        mesher,
        &scene,
        &options,
        None,
        4,
        4 * PageResidencySession::slot_bytes(),
        1,
    )
    .unwrap();

    let first = match pages.render_frame_no_readback(&options) {
        Ok(statistics) => statistics,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU page residency test: {error}");
            return;
        }
        Err(error) => panic!("GPU page residency failed: {error}"),
    };
    assert_eq!(first.resident_pages, 1);
    assert_eq!(first.missing_pages, 3);

    let mut last = first;
    for _ in 0..3 {
        last = pages.render_frame_no_readback(&options).unwrap();
    }
    assert_eq!(last.resident_pages, 4);
    assert_eq!(last.missing_pages, 0);
}

#[test]
fn gpu_page_residency_draws_a_page_with_an_off_grid_quad_through_the_fallback() {
    // A model with a vertex off the 1/16 grid cannot take the compact
    // record. The page must then be drawn entirely through the full-record
    // fallback and still match the flat path byte for byte. This guards the
    // admission rule: an empty compact vector alone must not be read as
    // "fits the arena" when the fallback holds the page's quads.
    let pack = tempfile::tempdir().unwrap();
    let assets = pack.path().join("assets/minecraft");
    std::fs::create_dir_all(assets.join("blockstates")).unwrap();
    std::fs::create_dir_all(assets.join("models/block")).unwrap();
    std::fs::create_dir_all(assets.join("textures/block")).unwrap();
    std::fs::write(
        assets.join("blockstates/stone.json"),
        r##"{ "variants": { "": { "model": "block/off_grid" } } }"##,
    )
    .unwrap();
    // Two elements: one on the grid, one starting at 8.5/16 so its quads
    // fail the compact qualify rule.
    std::fs::write(
        assets.join("models/block/off_grid.json"),
        r##"{
            "elements": [
                { "from": [0, 0, 0], "to": [8, 16, 16],
                  "faces": { "north": { "texture": "#all" }, "south": { "texture": "#all" } } },
                { "from": [8.5, 0, 0], "to": [16, 16, 16],
                  "faces": { "north": { "texture": "#all" }, "south": { "texture": "#all" } } }
            ],
            "textures": { "all": "block/test_texture" }
        }"##,
    )
    .unwrap();
    support::write_test_texture(&assets.join("textures/block/test_texture.png"));

    let scene = scene(vec![region(
        "main",
        [0, 0, 0],
        [1, 1, 1],
        &["minecraft:air", "minecraft:stone"],
        &[1],
    )]);
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let limits = MeshLimits::default();
    let mesh = build_mesh(&scene, &materials, &limits).unwrap();
    let textures = materials.textures();
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, Some(&textures)) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU page residency test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let mesher = PageMesher::new(&scene, &materials, &limits, MeshBuildOptions::default()).unwrap();
    let mut pages = PageResidencySession::new(
        mesher,
        &scene,
        &options,
        Some(&textures),
        4,
        4 * PageResidencySession::slot_bytes(),
        4,
    )
    .unwrap();

    let expected = flat.render_frame(&options).unwrap();
    let actual = pages.render_frame(&options).unwrap();
    assert_eq!(
        pages.fallback_pages(),
        1,
        "the off-grid quads are on the fallback"
    );
    assert_eq!(
        pages.arena_buffers(),
        2,
        "arena plus the shared fallback buffer"
    );
    // Both pipelines draw this frame: the on-grid quads from the arena
    // slot, the off-grid quads from the fallback. One bind each.
    assert_eq!(pages.vertex_buffer_binds_per_frame(), 2);
    assert_eq!(
        actual.rgba, expected.rgba,
        "split page must render identically"
    );
}

#[test]
fn gpu_page_residency_full_cap_page_matches_the_full_mesh() {
    // A page at the slot cap must still take the arena and draw identically.
    let scene = checkerboard_scene();
    let mesh = build(&scene);
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;

    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU page residency test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let mesher = PageMesher::new(&scene, &catalog, &limits, MeshBuildOptions::default()).unwrap();
    let mut pages = PageResidencySession::new(
        mesher,
        &scene,
        &options,
        None,
        4,
        4 * PageResidencySession::slot_bytes(),
        4,
    )
    .unwrap();

    let expected = flat.render_frame(&options).unwrap();
    let actual = pages.render_frame(&options).unwrap();
    assert_eq!(actual.rgba, expected.rgba);
    assert_eq!(pages.fallback_pages(), 0);
}

#[test]
fn gpu_page_residency_small_pages_fit_many_in_one_increment() {
    // 100 pages of one stone block each: every page's compact records
    // round up to the 8 KB class, so 100 pages cost 800 KB and fit the
    // first 64 MB increment without growing. Under the fixed slot each
    // page cost 1.125 MB. The image matches the flat session.
    let scene = scattered_pages_scene(100);
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let options = options(RenderBackend::Gpu);
    let mesher = PageMesher::new(&scene, &catalog, &limits, MeshBuildOptions::default()).unwrap();
    let mut session = match PageResidencySession::new(
        mesher,
        &scene,
        &options,
        None,
        200,
        200 * PageResidencySession::min_class_bytes(),
        8,
    ) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU residency class test: {error}");
            return;
        }
        Err(error) => panic!("GPU page residency failed: {error}"),
    };
    assert_eq!(
        session.arena_bytes() / (1024 * 1024),
        64,
        "the arena opens at one 64 MB increment, not the full budget"
    );
    let statistics = converge(&mut session, &options);
    assert_eq!(statistics.resident_pages, 100);
    assert_eq!(statistics.missing_pages, 0);
    // The opening layout gives every class an equal share of the first
    // increment: 868 of the 8 KB class, so 100 pages never grow.
    assert_eq!(
        session.arena_growths(),
        0,
        "100 pages of 8 KB fit the opening share of the smallest class"
    );
    assert_eq!(
        session.resident_bytes(),
        100 * PageResidencySession::min_class_bytes(),
        "each page is charged its 8 KB class, not a 1.125 MB slot"
    );
    let classes = session.compact_classes();
    assert_eq!(
        classes.get(&PageResidencySession::min_class_bytes()),
        Some(&100)
    );
    assert_eq!(session.arena_buffers(), 1);

    let mesh = build(&scene);
    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU residency class parity: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let expected = flat.render_frame(&options).unwrap();
    let actual = session.readback_frame().unwrap();
    if actual.rgba != expected.rgba {
        explain_parity(&expected, &actual);
    }
    assert_eq!(
        actual.rgba, expected.rgba,
        "class allocation must not change the image"
    );
}

#[test]
fn gpu_page_residency_budget_is_charged_in_class_bytes() {
    // A 32 KB budget holds four 8 KB pages and no more, and the arena does
    // not grow for it.
    let scene = scattered_pages_scene(100);
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let options = options(RenderBackend::Gpu);
    let mesher = PageMesher::new(&scene, &catalog, &limits, MeshBuildOptions::default()).unwrap();
    let mut session = match PageResidencySession::new(
        mesher,
        &scene,
        &options,
        None,
        100,
        4 * PageResidencySession::min_class_bytes(),
        8,
    ) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU residency class budget test: {error}");
            return;
        }
        Err(error) => panic!("GPU page residency failed: {error}"),
    };
    let statistics = converge(&mut session, &options);
    assert_eq!(statistics.resident_pages, 4);
    assert_eq!(statistics.missing_pages, 96);
    assert_eq!(
        session.resident_bytes(),
        4 * PageResidencySession::min_class_bytes()
    );
    // The budget bounds pages, not the arena: four fit, the fifth is
    // refused, and the arena never grows for a budget this small.
    assert_eq!(session.arena_growths(), 0);
}

#[test]
fn gpu_page_residency_revisits_without_reloading_when_every_page_fits() {
    let scene = scattered_pages_scene(100);
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;
    let mesher = PageMesher::new(&scene, &catalog, &limits, MeshBuildOptions::default()).unwrap();
    let mut session = match PageResidencySession::new(
        mesher,
        &scene,
        &options,
        None,
        100,
        100 * PageResidencySession::min_class_bytes(),
        8,
    ) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU residency eviction test: {error}");
            return;
        }
        Err(error) => panic!("GPU page residency failed: {error}"),
    };
    let before = converge(&mut session, &options);
    assert_eq!(before.resident_pages, 100);
    let bytes_before = session.resident_bytes();

    // A narrower viewport changes draw submission without freeing allocations.
    let mut zoom = options.clone();
    zoom.camera_target = Some([0.5, 0.5, 0.5]);
    zoom.camera_zoom = Some(8.0);
    let zoomed = converge(&mut session, &zoom);
    assert!(zoomed.pages_drawn < 100, "{zoomed:?}");
    assert_eq!(zoomed.resident_pages, 100);
    assert_eq!(zoomed.evicted_pages, 0);
    assert_eq!(session.resident_bytes(), bytes_before);

    // Every page is immediately available again in its original allocation.
    let growths = session.arena_growths();
    let again = session.render_frame_no_readback(&options).unwrap();
    assert_eq!(again.loaded_pages, before.loaded_pages);
    assert_eq!(again.resident_pages, 100);
    assert_eq!(again.missing_pages, 0);
    assert_eq!(session.arena_growths(), growths, "freed classes are reused");
}

#[test]
fn gpu_page_residency_budget_is_capped_by_the_working_set() {
    // A budget larger than any card is clamped to the page geometry cap,
    // not refused and not pre-allocated. A budget below the cap is the
    // caller's.
    let scene = four_page_scene();
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let options = options(RenderBackend::Gpu);
    let mesher = PageMesher::new(&scene, &catalog, &limits, MeshBuildOptions::default()).unwrap();
    let session =
        match PageResidencySession::new(mesher, &scene, &options, None, usize::MAX, u64::MAX, 4) {
            Ok(session) => session,
            Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
                eprintln!("skipping GPU residency budget cap test: {error}");
                return;
            }
            Err(error) => panic!("GPU page residency failed: {error}"),
        };
    let effective = session.effective_budget_bytes();
    assert!(effective < u64::MAX, "a u64::MAX budget must be clamped");
    // The cap is the working set minus fixed bytes and headroom; the
    // reference card reports a 2.36 GB working set, so the cap is in the
    // gigabyte range, not the slot range.
    assert!(
        effective >= 64 * PageResidencySession::slot_bytes(),
        "a card that can open the session can hold at least one increment: {effective}"
    );
    // A budget below the cap is returned unchanged.
    let mesher = PageMesher::new(&scene, &catalog, &limits, MeshBuildOptions::default()).unwrap();
    let small = PageResidencySession::new(
        mesher,
        &scene,
        &options,
        None,
        4,
        4 * PageResidencySession::slot_bytes(),
        4,
    )
    .unwrap();
    assert_eq!(
        small.effective_budget_bytes(),
        4 * PageResidencySession::slot_bytes()
    );
}
