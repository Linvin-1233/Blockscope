use super::*;

#[test]
fn gpu_interactive_zoom_culls_regions() {
    let scene = scene(vec![
        region(
            "near",
            [0, 0, 0],
            [1, 1, 1],
            &["minecraft:air", "minecraft:stone"],
            &[1],
        ),
        region(
            "far",
            [400, 0, 0],
            [1, 1, 1],
            &["minecraft:air", "minecraft:stone"],
            &[1],
        ),
    ]);
    let mesh = build(&scene);
    let mut options = options(RenderBackend::Gpu);
    options.yaw = 0.0;
    options.elevation = 0.0;
    options.camera_target = Some([0.5, 0.5, 0.5]);
    options.camera_zoom = Some(8.0);

    let mut session = match GpuFrameSession::new_interactive(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU zoom culling test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let statistics = session.render_frame_no_readback(&options).unwrap();

    assert_eq!(statistics.total_regions, 2);
    assert_eq!(
        statistics.drawn_regions, 1,
        "zoom should cull the far region"
    );
    assert!(statistics.visible_quads > 0);
}

/// A 5 x 5 x 5-page stone cube with a sealed cavity: the outer page layer is
/// solid stone, the inner 3 x 3 x 3 pages hold a 2^3 stone block in one
/// corner and air elsewhere. Every cavity page has geometry, and none of it
/// can be seen from outside.
fn sealed_cavity_scene() -> Scene {
    let size = 80u32;
    let mut values = Vec::with_capacity((size * size * size) as usize);
    for y in 0..size {
        for z in 0..size {
            for x in 0..size {
                let page = [x / 16, y / 16, z / 16];
                let shell = page.iter().any(|value| *value == 0 || *value == 4);
                let furnished = x % 16 < 2 && y % 16 < 2 && z % 16 < 2;
                values.push(u32::from(shell || furnished));
            }
        }
    }
    scene(vec![region(
        "cube",
        [0, 0, 0],
        [size; 3],
        &["minecraft:air", "minecraft:stone"],
        &values,
    )])
}

fn cavity_options(zoom: Option<f64>, target: Option<[f64; 3]>) -> RenderOptions {
    let mut options = options(RenderBackend::Gpu);
    options.width = 160;
    options.height = 160;
    options.yaw = 45.0;
    options.elevation = 30.0;
    options.sphere_fit = true;
    options.camera_target = target;
    options.camera_zoom = zoom;
    options
}

fn open_interactive<'a>(
    scene: &Scene,
    mesh: &'a Mesh,
    options: &RenderOptions,
) -> Option<GpuFrameSession<'a>> {
    match GpuFrameSession::new_interactive(scene, mesh, options, None) {
        Ok(session) => Some(session),
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU occlusion test: {error}");
            None
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    }
}

#[test]
fn gpu_occlusion_culling_keeps_the_image_byte_identical() {
    // Zoom 1 with a target still runs the occlusion search over the whole
    // cube, so every cavity page is in the frustum and rejected.
    let scene = sealed_cavity_scene();
    let mesh = build(&scene);
    let options = cavity_options(Some(1.0), Some([40.0, 40.0, 40.0]));

    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU occlusion parity test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let expected = flat.render_frame(&options).unwrap();

    let Some(mut interactive) = open_interactive(&scene, &mesh, &options) else {
        return;
    };
    let statistics = interactive.render_frame_no_readback(&options).unwrap();
    let actual = interactive.readback_frame().unwrap();
    if actual.rgba != expected.rgba {
        explain_parity(&expected, &actual);
    }
    assert_eq!(
        actual.rgba, expected.rgba,
        "occlusion culling must not change the image"
    );
    // 98 shell pages plus 27 furnished cavity pages; the search reaches
    // the shell through the surrounding air and stops at its closed faces.
    assert_eq!(statistics.pages_total, 125);
    assert_eq!(statistics.pages_frustum, 125);
    assert_eq!(statistics.pages_occluded, 27);
    assert_eq!(statistics.pages_drawn, 98);
    assert_eq!(statistics.drawn_regions, statistics.total_regions);
}

#[test]
fn gpu_occlusion_culling_zoom_rejects_hidden_pages() {
    let scene = sealed_cavity_scene();
    let mesh = build(&scene);
    // Zoomed four times into the cube's low corner.
    let options = cavity_options(Some(4.0), Some([8.0, 72.0, 8.0]));
    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU occlusion zoom test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let expected = flat.render_frame(&options).unwrap();
    let Some(mut session) = open_interactive(&scene, &mesh, &options) else {
        return;
    };
    let statistics = session.render_frame_no_readback(&options).unwrap();
    let actual = session.readback_frame().unwrap();
    assert_eq!(actual.rgba, expected.rgba, "zoomed image must not change");
    assert_eq!(statistics.pages_total, 125);
    assert!(statistics.pages_occluded > 0, "{statistics:?}");
    assert!(
        statistics.pages_drawn < statistics.pages_total,
        "zoomed: drawn {} of {}",
        statistics.pages_drawn,
        statistics.pages_total
    );
    // Everything the frustum kept is either drawn or occluded.
    assert_eq!(
        statistics.pages_frustum,
        statistics.pages_drawn + statistics.pages_occluded
    );
    assert!(statistics.pages_frustum < statistics.pages_total);
}

#[test]
fn gpu_occlusion_culling_auto_fit_draws_every_page() {
    let scene = sealed_cavity_scene();
    let mesh = build(&scene);
    // Neither target nor zoom: the auto-fit camera frames the whole cube.
    let options = cavity_options(None, None);
    let Some(mut session) = open_interactive(&scene, &mesh, &options) else {
        return;
    };
    let statistics = session.render_frame_no_readback(&options).unwrap();
    assert_eq!(statistics.pages_total, 125);
    assert_eq!(statistics.pages_occluded, 0);
    assert_eq!(statistics.pages_drawn, statistics.pages_frustum);
    assert_eq!(statistics.pages_frustum, statistics.pages_total);
}

/// Open a residency session on `scene`, skipping on `BACKEND_UNAVAILABLE`
/// like the other GPU tests. `max_pages` and the byte budget are generous
/// enough that every page fits, so what is requested depends only on the
/// cull.
fn open_residency<'a>(
    scene: &'a Scene,
    options: &RenderOptions,
    pages: usize,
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
        pages,
        pages as u64 * PageResidencySession::slot_bytes(),
        pages,
    ) {
        Ok(session) => Some(session),
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU residency occlusion test: {error}");
            None
        }
        Err(error) => panic!("GPU page residency failed: {error}"),
    }
}

#[test]
fn gpu_page_residency_never_requests_occluded_pages() {
    // Zoomed into the sealed cavity: the 27 interior pages are behind the
    // shell. The loader must not mesh or upload them, and the session must
    // converge with nothing missing.
    let scene = sealed_cavity_scene();
    let options = cavity_options(Some(4.0), Some([8.0, 72.0, 8.0]));
    let Some(mut session) = open_residency(&scene, &options, 125) else {
        return;
    };
    let mut statistics = None;
    for _ in 0..10 {
        statistics = Some(session.render_frame_no_readback(&options).unwrap());
        if statistics.as_ref().unwrap().missing_pages == 0 {
            break;
        }
    }
    let statistics = statistics.unwrap();
    assert_eq!(statistics.pages_total, 125);
    assert!(statistics.pages_occluded > 0, "{statistics:?}");
    assert_eq!(statistics.missing_pages, 0);
    // Every page the search kept is resident and was requested, and nothing
    // else was: the loader never meshed an occluded page.
    let visible = statistics.pages_frustum - statistics.pages_occluded;
    assert_eq!(statistics.resident_pages, visible);
    assert_eq!(statistics.total_regions, visible);
    // Drawn can be below visible: a page whose every front-facing group is
    // back-face culled at this camera submits nothing.
    assert!(statistics.pages_drawn <= visible, "{statistics:?}");
    assert!(statistics.pages_drawn > 0);
}

#[test]
fn gpu_page_residency_occlusion_keeps_the_image_byte_identical() {
    let scene = sealed_cavity_scene();
    let mesh = build(&scene);
    let options = cavity_options(Some(4.0), Some([8.0, 72.0, 8.0]));
    let mut flat = match GpuFrameSession::new(&scene, &mesh, &options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU residency occlusion parity test: {error}");
            return;
        }
        Err(error) => panic!("GPU frame session failed: {error}"),
    };
    let expected = flat.render_frame(&options).unwrap();

    let Some(mut session) = open_residency(&scene, &options, 125) else {
        return;
    };
    for _ in 0..10 {
        let statistics = session.render_frame_no_readback(&options).unwrap();
        if statistics.missing_pages == 0 {
            break;
        }
    }
    let actual = session.readback_frame().unwrap();
    if actual.rgba != expected.rgba {
        explain_parity(&expected, &actual);
    }
    assert_eq!(
        actual.rgba, expected.rgba,
        "occlusion must not change the image"
    );
}

#[test]
fn gpu_page_residency_auto_fit_requests_every_page() {
    let scene = sealed_cavity_scene();
    let options = cavity_options(None, None);
    let Some(mut session) = open_residency(&scene, &options, 125) else {
        return;
    };
    let mut statistics = None;
    for _ in 0..10 {
        statistics = Some(session.render_frame_no_readback(&options).unwrap());
        if statistics.as_ref().unwrap().missing_pages == 0 {
            break;
        }
    }
    let statistics = statistics.unwrap();
    assert_eq!(statistics.pages_occluded, 0);
    assert_eq!(statistics.missing_pages, 0);
    assert_eq!(statistics.total_regions, 125);
    assert_eq!(statistics.resident_pages, 125);
}
