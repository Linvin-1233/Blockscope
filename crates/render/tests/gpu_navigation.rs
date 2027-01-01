#![cfg(feature = "gpu")]

#[path = "gpu/navigation_blocks.rs"]
mod navigation_blocks;
#[path = "gpu/navigation_glass.rs"]
mod navigation_glass;
mod support;

use blockscope_material::{AssetSource, MaterialSet};
use blockscope_mesh::{ColorBlockCatalog, MeshLimits, PageMesher, build_mesh};
use blockscope_render::NavigationScene;
use blockscope_render::{
    PageResidencySession, RenderBackend, RenderErrorCode, RenderOptions, render_mesh,
};
use support::{region, scene};

fn materials() -> (tempfile::TempDir, MaterialSet) {
    let pack = tempfile::tempdir().unwrap();
    support::pack(pack.path());
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    (pack, MaterialSet::open(source).unwrap())
}

fn display(name: &str, scale: f32) -> blockscope_scene::Entity {
    use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
    use blockscope_scene::Entity;
    let mut state = NbtCompound::default();
    state.insert("Name".into(), NbtValue::String(name.into()));
    let mut transform = NbtCompound::default();
    transform.insert(
        "scale".into(),
        NbtValue::List(NbtList::new(
            NbtTagType::Float,
            vec![NbtValue::Float(scale); 3],
        )),
    );
    let mut data = NbtCompound::default();
    data.insert("block_state".into(), NbtValue::Compound(state));
    data.insert("transformation".into(), NbtValue::Compound(transform));
    Entity {
        id: "minecraft:block_display".into(),
        local_pos: [(1. - f64::from(scale)) / 2.; 3],
        rotation: [0.; 2],
        motion: None,
        data,
    }
}

#[test]
fn opaque_display_clips_coincident_lava_in_both_pipelines() {
    let pack = tempfile::tempdir().unwrap();
    support::pack(pack.path());
    let assets = pack.path().join("assets/minecraft");
    std::fs::copy(
        assets.join("blockstates/stone.json"),
        assets.join("blockstates/blue_stained_glass.json"),
    )
    .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let mut reference = None;
    // Six faces per hidden cube straddle the 1024 translucent face threshold.
    for count in [170, 171] {
        let mut r = region("lava", [0; 3], [1; 3], &["minecraft:lava"], &[0]);
        r.entities.push(display("minecraft:stone", 1.));
        r.entities
            .extend(vec![display("minecraft:blue_stained_glass", 0.5); count]);
        let world = scene(vec![r]);
        let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
        let view = RenderOptions {
            width: 160,
            height: 160,
            supersample: 1,
            // An axial ray hits both surfaces at exactly the same f32 depth.
            yaw: 0.,
            elevation: 0.,
            sphere_fit: true,
            render_bounds: Some(nav.rotation_bounds()),
            ..Default::default()
        };
        let mut session = match nav.open(&view) {
            Ok(s) => s,
            Err(e) if e.code == RenderErrorCode::BackendUnavailable => return,
            Err(e) => panic!("{e}"),
        };
        session.render_frame_no_readback(&view).unwrap();
        let frame = session.readback_frame().unwrap();
        if let Some(first) = reference {
            assert!(
                frame.rgba == first,
                "hidden glass changed the visible lava boundary"
            );
        }
        reference = Some(frame.rgba);
    }
}

#[test]
fn deep_glass_preserves_depth_ties_and_the_layers_after_sixteen() {
    let (pack, _) = materials();
    let assets = pack.path().join("assets/minecraft");
    std::fs::copy(
        assets.join("blockstates/stone.json"),
        assets.join("blockstates/blue_stained_glass.json"),
    )
    .unwrap();
    let file = std::fs::File::create(assets.join("textures/block/test_texture.png")).unwrap();
    let mut encoder = png::Encoder::new(file, 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let row = [[255, 0, 0, 24].repeat(8), [0, 0, 255, 24].repeat(8)].concat();
    writer.write_image_data(&row.repeat(16)).unwrap();
    writer.finish().unwrap();
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();

    let mut reference = Vec::new();
    let alpha = (255. * (1. - (1. - 24. / 255_f64).powi(19))).round() as u8;
    for deep in [false, true] {
        // Shuffled depths with ties. Low alpha keeps layers 17–19 visible.
        let mut r = region("stack", [0; 3], [5, 1, 10], &["minecraft:air"], &[0; 50]);
        for i in 0..19 {
            let mut glass = display("minecraft:blue_stained_glass", 1.);
            let z = (i * 7 % 19) / 2;
            let x = if i % 2 == 0 { 1.75 } else { 2.25 };
            glass.local_pos = [x, 0., f64::from(z)];
            r.entities.push(glass);
        }
        if deep {
            // Cross the BVH threshold without changing the visible stack.
            r.entities
                .extend(vec![display("minecraft:blue_stained_glass", 0.125); 171]);
        }
        let world = scene(vec![r]);
        let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
        let mut view = RenderOptions {
            width: 64,
            height: 64,
            padding: 0.,
            supersample: 1,
            camera_zoom: Some(100.),
            sphere_fit: true,
            elevation: 0.,
            ..Default::default()
        };
        let mut session = match nav.open(&view) {
            Ok(s) => s,
            Err(e) if e.code == RenderErrorCode::BackendUnavailable && !deep => return,
            Err(e) => panic!("{e}"),
        };
        for (i, yaw) in [0., 180.].into_iter().enumerate() {
            view.yaw = yaw;
            session.render_frame_no_readback(&view).unwrap();
            let rgba = session.readback_frame().unwrap().rgba;
            assert_eq!(rgba[3], alpha, "layer count at yaw {yaw}, deep={deep}");
            assert!(
                rgba[0] > 0 && rgba[2] > 0,
                "missing colour: {:?}",
                &rgba[..4]
            );
            if deep {
                assert!(rgba == reference[i], "different glass order at yaw {yaw}");
            } else {
                reference.push(rgba);
            }
        }
    }
}

#[test]
fn glass_frame_exceeding_one_dispatch_matches_a_single_visible_layer() {
    if PageResidencySession::warm_up_gpu().is_err() {
        return;
    }
    if std::env::var_os("TEST_GLASS_BANDS").is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "glass_frame_exceeding_one_dispatch_matches_a_single_visible_layer",
                "--nocapture",
            ])
            .env("TEST_GLASS_BANDS", "1")
            .env("BLOCKSCOPE_RESIDENCY_TRACE", "1")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{log}");
        assert_eq!(log.matches("navigation frame split").count(), 1, "{log}");
        return;
    }
    let (pack, _) = materials();
    let states = pack.path().join("assets/minecraft/blockstates");
    std::fs::copy(
        states.join("stone.json"),
        states.join("blue_stained_glass.json"),
    )
    .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    // Four opaque texel colours expose missed or displaced rows. Coincident
    // translucent displays add traversal work without changing those colours.
    let render = |count| {
        let mut r = region("glass", [0; 3], [1; 3], &["minecraft:air"], &[0]);
        r.entities = vec![display("minecraft:blue_stained_glass", 1.); count];
        let world = scene(vec![r]);
        let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
        let options = RenderOptions {
            width: 3072,
            height: 2049,
            supersample: 1,
            yaw: 0.,
            elevation: 0.,
            camera_zoom: Some(6.),
            ..Default::default()
        };
        let mut session = nav.open(&options).unwrap();
        session.render_frame_no_readback(&options).unwrap();
        if count == 128 {
            session.render_frame_no_readback(&options).unwrap();
        }
        session.readback_frame().unwrap().rgba
    };
    let reference = render(1);
    assert_ne!(reference[..4], reference[reference.len() - 4..]);
    assert!(
        render(128) == reference,
        "split frame changed visible glass"
    );
}

#[test]
fn navigation_rejects_unbounded_translucent_work() {
    let catalog = ColorBlockCatalog::from_json_str(
        r##"{"blocks":{"minecraft:blue_stained_glass":{"color":"#0000f001","layer":"translucent"}}}"##,
    ).unwrap();
    let view = RenderOptions {
        width: 2,
        height: 2,
        padding: 0.,
        supersample: 1,
        yaw: 0.,
        elevation: 0.,
        camera_zoom: Some(10000.),
        ..Default::default()
    };
    for layers in [768, 4096] {
        let cells = [0, 1].repeat(layers);
        let world = scene(vec![region(
            "deep",
            [0; 3],
            [1, 1, cells.len() as u32],
            &["minecraft:air", "minecraft:blue_stained_glass"],
            &cells,
        )]);
        let mesher =
            PageMesher::new(&world, &catalog, &MeshLimits::default(), Default::default()).unwrap();
        let mut rays = match PageResidencySession::new_navigation(
            mesher,
            &world,
            &view,
            None,
            512,
            16 << 20,
            1,
        ) {
            Ok(s) => s,
            Err(e) if e.code == RenderErrorCode::BackendUnavailable => return,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(rays.navigation_cell_size(), Some(1));
        let error = rays.render_frame_no_readback(&view).unwrap_err();
        assert!(error.message.contains("ray budget"), "{error}");
    }
}

#[test]
fn navigation_resize_respects_the_opening_budget() {
    // Isolate the process-wide adapter and VRAM override.
    if std::env::var_os("TEST_NAVIGATION_CHILD").is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "navigation_resize_respects_the_opening_budget",
                "--nocapture",
            ])
            .env("TEST_NAVIGATION_CHILD", "1")
            .env("BLOCKSCOPE_RESIDENCY_TRACE", "1")
            .env("BLOCKSCOPE_GPU_VRAM_BYTES", (80u64 << 20).to_string())
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{log}");
        if let Some((prepared, accepted)) = log.split_once("accept rotated detail") {
            assert_eq!(accepted.matches("navigation index=").count(), 0, "{log}");
            assert_eq!(prepared.matches("navigation index=").count(), 4, "{log}");
        }
        return;
    }
    let (_dir, materials) = materials();
    let world = scene(vec![region(
        "stone",
        [0; 3],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
    let mut view = RenderOptions {
        width: 1280,
        height: 720,
        supersample: 1,
        ..Default::default()
    };
    let mut rays = match nav.open(&view) {
        Ok(s) => s,
        Err(e) if e.code == RenderErrorCode::BackendUnavailable => return,
        Err(e) => panic!("{e}"),
    };
    view.width = 2048;
    view.height = 2048;
    assert!(nav.open(&view).is_err());
    assert!(rays.resize(&view, None).is_err());

    // Only the pages intersecting the close-up fit. A rotated camera
    // cannot reuse the first bundle of parallel rays.
    let world = scene(vec![
        region(
            "pool",
            [0; 3],
            [16384, 1, 96],
            &["minecraft:water"],
            &vec![0; 16384 * 96],
        ),
        region("sky", [0, 24, 0], [1; 3], &["minecraft:air"], &[0]),
    ]);
    let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
    let mut close = RenderOptions {
        width: 1440,
        height: 900,
        supersample: 1,
        sphere_fit: true,
        yaw: 0.,
        elevation: 0.,
        camera_target: Some([8192., 0.5, 48.]),
        camera_zoom: Some(20000.),
        ..Default::default()
    };
    let mut session = nav.open(&close).unwrap();
    assert!(!session.is_overview() && session.can_load_detail());
    close.yaw = 30.;
    session.render_frame_no_readback(&close).unwrap();
    assert!(session.needs_detail(&close).unwrap());
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    let allocated = {
        use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};
        let device = MTLCreateSystemDefaultDevice().unwrap();
        move || device.currentAllocatedSize()
    };
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    let before = allocated();
    let rotated = nav.detail(&close).unwrap().unwrap();
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    assert!(
        allocated() < before + close.width as usize * close.height as usize * 4,
        "detail allocated another frame target"
    );
    eprintln!("accept rotated detail");
    assert!(session.accept_detail(rotated, &close).unwrap());
    session.render_frame_no_readback(&close).unwrap();
    assert!(!session.is_overview());
}

#[test]
fn navigation_propagates_block_texture_limits() {
    let (_dir, materials) = materials();
    let world = scene(vec![region(
        "stone",
        [0; 3],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let budget = materials.source().texture_budget_scope(3);
    let result = NavigationScene::new(&world, &materials, MeshLimits::default());
    let error = budget.check().unwrap_err();
    assert!(matches!(result, Err(e) if e.message.contains(&error.message)));
}

#[test]
fn navigation_frames_the_top_of_a_banner_without_nbt() {
    let (_dir, materials) = materials();
    let world = scene(vec![region(
        "banner",
        [0; 3],
        [1; 3],
        &["minecraft:red_banner"],
        &[0],
    )]);
    let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
    assert!(nav.render_bounds().max_exclusive[1] >= 2);
}

#[test]
fn navigation_skips_suppressed_models() {
    struct Hidden;
    impl blockscope_mesh::BlockCatalog for Hidden {
        fn resolve(
            &self,
            state: &blockscope_scene::BlockStateKey,
        ) -> blockscope_mesh::ResolvedBlock {
            ColorBlockCatalog::default().resolve(state)
        }
        fn has_model_suppression(&self) -> bool {
            true
        }
        fn suppress_model_at(&self, _: [i64; 3]) -> bool {
            true
        }
    }
    let world = scene(vec![region(
        "stone",
        [0; 3],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let view = RenderOptions {
        width: 64,
        height: 64,
        supersample: 1,
        ..Default::default()
    };
    let mesher =
        PageMesher::new(&world, &Hidden, &MeshLimits::default(), Default::default()).unwrap();
    let mut rays =
        match PageResidencySession::new_navigation(mesher, &world, &view, None, 1, 16 << 20, 1) {
            Ok(s) => s,
            Err(e) if e.code == RenderErrorCode::BackendUnavailable => return,
            Err(e) => panic!("{e}"),
        };
    rays.render_frame_no_readback(&view).unwrap();
    assert!(
        rays.readback_frame()
            .unwrap()
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|c| c[3] == 0)
    );
}

#[test]
fn one_cell_overview_binds_and_draws_with_eight_kib() {
    let world = scene(vec![region(
        "stone",
        [0; 3],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let options = RenderOptions {
        width: 128,
        height: 96,
        supersample: 1,
        ..Default::default()
    };
    let mesher = PageMesher::new(
        &world,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        Default::default(),
    )
    .unwrap();
    let mut session =
        match PageResidencySession::new_navigation(mesher, &world, &options, None, 1, 8192, 1) {
            Ok(s) => s,
            Err(e) if e.code == RenderErrorCode::BackendUnavailable => {
                eprintln!("{e}");
                return;
            }
            Err(e) => panic!("{e}"),
        };
    assert_eq!(session.navigation_cell_size(), Some(2));
    session.render_frame_no_readback(&options).unwrap();
    let output = session.readback_frame().unwrap();
    assert!(output.rgba.as_chunks::<4>().0.iter().any(|c| c[3] != 0));
}

#[test]
fn thin_glass_keeps_the_background_beyond_the_local_sort_buffer() {
    let catalog = ColorBlockCatalog::from_json_str(
        r##"{"blocks":{
        "minecraft:gold_block":{"color":"#ebce37"},
        "minecraft:blue_stained_glass":{"color":"#0000f008","layer":"translucent"}
    }}"##,
    )
    .unwrap();
    let options = RenderOptions {
        width: 256,
        height: 256,
        yaw: 0.,
        elevation: 0.,
        camera_zoom: Some(24.),
        supersample: 1,
        backend: RenderBackend::Cpu,
        ..Default::default()
    };
    let mut failed = Vec::new();
    for layers in [1, 3, 4, 5, 15, 16, 17, 33, 80] {
        let mut cells = vec![1];
        for _ in 0..layers {
            cells.extend([0, 2]);
        }
        let world = scene(vec![region(
            "glass",
            [0; 3],
            [1, 1, cells.len() as u32],
            &[
                "minecraft:air",
                "minecraft:gold_block",
                "minecraft:blue_stained_glass",
            ],
            &cells,
        )]);
        let limits = MeshLimits::default();
        let mesh = build_mesh(&world, &catalog, &limits).unwrap();
        let cpu = render_mesh(&world, &mesh, &options).unwrap();
        let mesher = PageMesher::new(&world, &catalog, &limits, Default::default()).unwrap();
        let mut session = match PageResidencySession::new_navigation(
            mesher,
            &world,
            &options,
            None,
            64,
            16 << 20,
            64,
        ) {
            Ok(s) => s,
            Err(e) if e.code == RenderErrorCode::BackendUnavailable => {
                eprintln!("{e}");
                return;
            }
            Err(e) => panic!("{e}"),
        };
        assert_eq!(session.navigation_cell_size(), Some(1));
        session.render_frame_no_readback(&options).unwrap();
        let gpu = session.readback_frame().unwrap();
        let max = cpu
            .rgba
            .iter()
            .zip(&gpu.rgba)
            .map(|(&a, &b)| a.abs_diff(b))
            .max()
            .unwrap();
        eprintln!(
            "layers={layers} cpu={:?} gpu={:?} max={max}",
            &cpu.rgba[..4],
            &gpu.rgba[..4]
        );
        if max > 1 || gpu.rgba.as_chunks::<4>().0.iter().any(|c| c[3] != 255) {
            failed.push(layers);
        }
    }
    assert!(failed.is_empty(), "incorrect glass composition: {failed:?}");
}

#[test]
fn block_only_navigation_does_not_claim_a_complete_entity_frame() {
    let mut region = region("mixed", [0; 3], [1; 3], &["minecraft:stone"], &[0]);
    region.entities.push(blockscope_scene::Entity {
        id: "minecraft:pig".into(),
        local_pos: [0.5, 1., 0.5],
        rotation: [0.; 2],
        motion: None,
        data: Default::default(),
    });
    let world = scene(vec![region]);
    let mesher = PageMesher::new(
        &world,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        Default::default(),
    )
    .unwrap();
    let result = PageResidencySession::new_navigation(
        mesher,
        &world,
        &RenderOptions::default(),
        None,
        64,
        16 << 20,
        64,
    );
    assert!(
        matches!(result, Err(e) if e.message.contains("NavigationScene")),
        "the block-only session accepted a scene with entities"
    );
}

#[test]
fn long_empty_run_preserves_distant_block_coverage() {
    let mut indices = vec![0; 64 * 400];
    indices[48] = 1;
    let world = scene(vec![region(
        "long",
        [0; 3],
        [64, 1, 400],
        &["minecraft:air", "minecraft:gold_block"],
        &indices,
    )]);
    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits::default();
    let mesh = build_mesh(&world, &catalog, &limits).unwrap();
    let mut failures = Vec::new();
    for (width, height, yaw, zoom) in [
        (512, 384, 2., 240.),
        (512, 384, 3., 240.),
        (1280, 720, 3., 1.),
        (1280, 720, 3., 10.),
    ] {
        let options = RenderOptions {
            width,
            height,
            yaw,
            elevation: 0.,
            camera_target: (width == 512).then_some([48.5, 0.5, 0.5]),
            camera_zoom: Some(zoom),
            supersample: 1,
            sphere_fit: true,
            backend: RenderBackend::Cpu,
            ..Default::default()
        };
        let cpu = render_mesh(&world, &mesh, &options).unwrap();
        let mesher = PageMesher::new(&world, &catalog, &limits, Default::default()).unwrap();
        let mut session = match PageResidencySession::new_navigation(
            mesher,
            &world,
            &options,
            None,
            64,
            16 << 20,
            64,
        ) {
            Ok(s) => s,
            Err(e) if e.code == RenderErrorCode::BackendUnavailable => {
                eprintln!("{e}");
                return;
            }
            Err(e) => panic!("{e}"),
        };
        assert_eq!(session.navigation_cell_size(), Some(1));
        let stats = session.render_frame_no_readback(&options).unwrap();
        assert_eq!(stats.missing_pages, 0);
        let gpu = session.readback_frame().unwrap();
        let coverage = |rgba: &[u8]| {
            rgba.as_chunks::<4>()
                .0
                .iter()
                .map(|c| c[3] != 0)
                .collect::<Vec<_>>()
        };
        let expected = coverage(&cpu.rgba);
        let actual = coverage(&gpu.rgba);
        let count = |v: &[bool]| v.iter().filter(|&&x| x).count();
        assert!(count(&expected) > 0);
        eprintln!(
            "{width}x{height} yaw={yaw} zoom={zoom} cpu={} gpu={}",
            count(&expected),
            count(&actual)
        );
        if actual != expected {
            failures.push((width, yaw, zoom));
        }
    }
    assert!(failures.is_empty(), "coverage differs: {failures:?}");
}

#[test]
fn wide_repeated_rows_keep_the_near_blocks_at_full_resolution() {
    let (_pack, materials) = materials();
    for name in ["minecraft:stone", "minecraft:water"] {
        let mut reference = None;
        for width in [256, 16384] {
            let mut values = vec![0; width];
            values[width / 2] = 1;
            let world = scene(vec![region(
                "strip",
                [0; 3],
                [width as u32, 1, 1],
                &["minecraft:air", name],
                &values,
            )]);
            let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
            let view = RenderOptions {
                width: 160,
                height: 160,
                supersample: 1,
                yaw: 0.,
                elevation: 0.,
                camera_zoom: Some(width as f64 / 4.),
                ..Default::default()
            };
            let mut session = match nav.open(&view) {
                Ok(s) => s,
                Err(e) if e.code == RenderErrorCode::BackendUnavailable && width == 256 => return,
                Err(e) => panic!("{e}"),
            };
            session.render_frame_no_readback(&view).unwrap();
            let frame = session.readback_frame().unwrap();
            if let Some(expected) = &reference {
                assert!(
                    &frame.rgba == expected,
                    "zoom showed a {name} macrocell instead of the isolated block"
                );
            } else {
                assert!(frame.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
                reference = Some(frame.rgba);
            }
        }
    }
}

#[test]
fn empty_crossings_exhaust_the_ray_and_leave_detail_reloadable() {
    if let Err(e) = PageResidencySession::warm_up_gpu() {
        assert_eq!(e.code, RenderErrorCode::BackendUnavailable);
        eprintln!("no GPU adapter: {e}");
        return;
    }
    let (_pack, materials) = materials();
    let mut cells = vec![0; 65536];
    cells[0] = 1;
    let world = scene(vec![region(
        "long",
        [0; 3],
        [1, 1, 65536],
        &["minecraft:air", "minecraft:stone"],
        &cells,
    )]);
    let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
    let mut options = RenderOptions {
        width: 160,
        height: 160,
        supersample: 1,
        yaw: 0.,
        elevation: 0.,
        sphere_fit: true,
        camera_zoom: Some(20000.),
        ..Default::default()
    };
    let mut session = nav.open(&options).unwrap();
    assert!(!session.is_overview());
    session.render_frame_no_readback(&options).unwrap();
    assert!(
        session.is_overview(),
        "65536 empty crossings escaped the ray budget"
    );
    assert!(
        session
            .readback_frame()
            .unwrap()
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] != 0)
    );
    options.yaw = 90.;
    options.camera_target = Some([0.5; 3]);
    assert!(session.needs_detail(&options).unwrap());
    let detail = nav.detail(&options).unwrap().unwrap();
    assert!(session.accept_detail(detail, &options).unwrap());
    session.render_frame_no_readback(&options).unwrap();
    assert!(!session.is_overview());
    assert!(
        session
            .readback_frame()
            .unwrap()
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] != 0)
    );
}
