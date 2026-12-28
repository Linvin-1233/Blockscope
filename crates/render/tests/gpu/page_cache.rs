use super::*;

/// Open a residency session on `scattered_pages_scene(count)` with a
/// budget that holds every page, skipping on `BACKEND_UNAVAILABLE`.
fn open_scattered<'a>(
    scene: &'a Scene,
    options: &RenderOptions,
    count: usize,
    host_cache_bytes: u64,
) -> Option<PageResidencySession<'a>> {
    let catalog = ColorBlockCatalog::default();
    let mesher = PageMesher::new(
        scene,
        &catalog,
        &MeshLimits::default(),
        MeshBuildOptions::default(),
    )
    .unwrap();
    match PageResidencySession::new(
        mesher,
        scene,
        options,
        None,
        count,
        count as u64 * PageResidencySession::min_class_bytes(),
        // Enough per frame that a scene of `count` pages converges in
        // one frame; the selection tests rely on that.
        count,
    ) {
        Ok(session) => Some(session.with_host_cache_bytes(host_cache_bytes)),
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU residency revisit test: {error}");
            None
        }
        Err(error) => panic!("GPU page residency failed: {error}"),
    }
}

/// Mesh calls are uploads that did not come from the host cache.
fn mesh_calls(statistics: &RenderStatistics) -> u64 {
    statistics.loaded_pages - statistics.host_cache_hits
}

#[test]
fn gpu_page_residency_selection_recomputes_once_on_a_still_camera() {
    // 100 pages, pages_per_frame 100: the first frame converges and is
    // the only one that selects. Every later frame is a hit. The counter
    // is the assertion; no wall-clock comparison.
    let scene = scattered_pages_scene(100);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;
    let Some(mut session) = open_scattered(&scene, &options, 100, 0) else {
        return;
    };
    let first = session.render_frame_no_readback(&options).unwrap();
    assert_eq!(first.resident_pages, 100);
    assert_eq!(first.missing_pages, 0, "a converging first frame reports 0");
    assert_eq!(first.selection_recomputes, 1);
    for _ in 0..10 {
        let frame = session.render_frame_no_readback(&options).unwrap();
        assert_eq!(frame.selection_recomputes, 1, "still camera, no recompute");
        assert_eq!(frame.missing_pages, 0);
        assert_eq!(frame.loaded_pages, 100, "nothing more to load");
    }
}

#[test]
fn gpu_page_residency_selection_recomputes_on_each_moving_frame() {
    // Three frames with the zoom changed each time, then held: the
    // counter rises by exactly three and then stops.
    let scene = scattered_pages_scene(100);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;
    let Some(mut session) = open_scattered(&scene, &options, 100, 0) else {
        return;
    };
    let first = session.render_frame_no_readback(&options).unwrap();
    assert_eq!(first.selection_recomputes, 1);
    let mut moving = options.clone();
    moving.camera_target = Some([0.5, 0.5, 0.5]);
    let mut last = first;
    for step in 1..=3u64 {
        moving.camera_zoom = Some(8.0 + step as f64 * 0.1);
        last = session.render_frame_no_readback(&moving).unwrap();
        assert_eq!(
            last.selection_recomputes,
            1 + step,
            "frame {step} recomputed"
        );
    }
    let after_move = last.selection_recomputes;
    for _ in 0..5 {
        last = session.render_frame_no_readback(&moving).unwrap();
        assert_eq!(
            last.selection_recomputes, after_move,
            "held camera, no recompute"
        );
    }
}

#[test]
fn gpu_page_residency_selection_parity_after_a_move_and_a_still_run() {
    // Converge at A, move to B and converge, hold B so the compared frame
    // is served from the cache, then compare with the flat session at B.
    // Two assertions make the comparison mean something: every page B
    // wants is resident, and the compared frame did not recompute.
    let scene = scattered_pages_scene(100);
    let mut a = options(RenderBackend::Gpu);
    a.sphere_fit = true;
    let Some(mut session) = open_scattered(&scene, &a, 100, 0) else {
        return;
    };
    let at_a = converge(&mut session, &a);
    assert_eq!(at_a.missing_pages, 0);

    let mut b = a.clone();
    b.camera_target = Some([100.0, 0.0, 0.0]);
    b.camera_zoom = Some(2.0);
    let at_b = converge(&mut session, &b);
    assert_eq!(at_b.missing_pages, 0, "B's pages all fit the budget");
    let recomputes_at_b = at_b.selection_recomputes;
    // Hold B. The frame that is compared must be a hit, which is what
    // proves the cached selection draws what the uncached path would.
    let mut compared = at_b;
    for _ in 0..2 {
        compared = session.render_frame_no_readback(&b).unwrap();
    }
    assert_eq!(
        compared.selection_recomputes, recomputes_at_b,
        "the compared frame was served from the cache"
    );
    assert_eq!(compared.missing_pages, 0);

    let mesh = build(&scene);
    let mut flat = match GpuFrameSession::new(&scene, &mesh, &b, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU residency selection parity: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let expected = flat.render_frame(&b).unwrap();
    let actual = session.readback_frame().unwrap();
    if actual.rgba != expected.rgba {
        explain_parity(&expected, &actual);
    }
    assert_eq!(
        actual.rgba, expected.rgba,
        "a cached selection must draw what a recomputed one would"
    );
}

#[test]
fn gpu_page_residency_revisit_uploads_from_the_host_cache_instead_of_meshing() {
    let scene = scattered_pages_scene(100);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;
    options.camera_target = Some([0.5, 0.5, 0.5]);
    options.camera_zoom = Some(8.0);
    let Some(mut session) = open_scattered(&scene, &options, 32, 1 << 30) else {
        return;
    };
    let first = converge(&mut session, &options);
    assert_eq!(first.missing_pages, 0);
    assert_eq!(mesh_calls(&first), first.resident_pages);
    assert_eq!(first.host_cache_hits, 0);

    let mut zoom = options.clone();
    zoom.camera_target = Some([1584.5, 0.5, 0.5]);
    let zoomed = converge(&mut session, &zoom);
    // The viewport margin keeps a few pages in view at 8x; most leave.
    let evicted = zoomed.evicted_pages;
    assert!(evicted > 0, "{zoomed:?}");
    assert!(zoomed.host_cache_bytes > 0, "evicted pages are cached");

    let again = converge(&mut session, &options);
    assert_eq!(again.resident_pages, 32);
    assert_eq!(again.missing_pages, 0);
    assert_eq!(
        mesh_calls(&again),
        mesh_calls(&zoomed),
        "no page was meshed twice: hits {} loaded {}",
        again.host_cache_hits,
        again.loaded_pages
    );
    // Every page that left came back from the cache; the ones that stayed
    // were never unloaded and are neither hits nor misses.
    assert_eq!(
        again.host_cache_hits, evicted,
        "each evicted page is one hit"
    );

    // The revisit drew the same image as a session that never evicted.
    let mesh = build(&scene);
    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU residency revisit parity: {error}");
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
        "a revisit must not change the image"
    );
}

#[test]
fn gpu_page_residency_without_a_host_cache_remeshes_on_revisit() {
    // The control for the test above: a zero-byte cache re-meshes every
    // evicted page, which proves the mesh count measures the cache.
    let scene = scattered_pages_scene(100);
    let mut options = options(RenderBackend::Gpu);
    options.sphere_fit = true;
    options.camera_target = Some([0.5, 0.5, 0.5]);
    options.camera_zoom = Some(8.0);
    let Some(mut session) = open_scattered(&scene, &options, 32, 0) else {
        return;
    };
    let first = converge(&mut session, &options);
    assert_eq!(first.missing_pages, 0);

    let mut zoom = options.clone();
    zoom.camera_target = Some([1584.5, 0.5, 0.5]);
    let zoomed = converge(&mut session, &zoom);
    let evicted = zoomed.evicted_pages;
    assert!(evicted > 0, "{zoomed:?}");
    assert_eq!(zoomed.host_cache_bytes, 0, "nothing is cached");

    let again = converge(&mut session, &options);
    assert_eq!(again.resident_pages, 32);
    assert_eq!(again.host_cache_hits, 0);
    assert_eq!(
        mesh_calls(&again),
        mesh_calls(&zoomed) + evicted,
        "every evicted page was meshed again"
    );
}

#[test]
fn gpu_page_residency_rejects_a_lighting_change() {
    // Records are encoded under the session's lighting profile and the
    // host cache is keyed by origin alone, so a frame under another
    // profile is refused, as a supersample change is.
    let scene = scattered_pages_scene(4);
    let options = options(RenderBackend::Gpu);
    let Some(mut session) = open_scattered(&scene, &options, 4, 0) else {
        return;
    };
    session.render_frame_no_readback(&options).unwrap();
    let mut other = options.clone();
    other.lighting = if options.lighting == LightingProfile::SimpleAoV1 {
        LightingProfile::FlatV1
    } else {
        LightingProfile::SimpleAoV1
    };
    let error = session.render_frame_no_readback(&other).unwrap_err();
    assert_eq!(error.code, RenderErrorCode::InvalidOptions, "{error}");
    assert!(error.to_string().contains("lighting"), "{error}");
}
