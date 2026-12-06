#![cfg(feature = "gpu")]

mod support;

use blockscope_mesh::{ColorBlockCatalog, MeshLimits, PageMesher};
use blockscope_render::{PageResidencySession, RenderErrorCode, RenderOptions};
use std::time::{Duration, Instant};
use support::{region, scene};

fn open(options: &RenderOptions) -> Option<PageResidencySession<'static>> {
    let world = Box::leak(Box::new(scene(vec![
        region("stone", [-16, 0, 0], [1; 3], &["minecraft:stone"], &[0]),
        region("glass", [0, 0, 0], [1; 3], &["minecraft:glass"], &[0]),
        region("water", [16, 0, 0], [1; 3], &["minecraft:water"], &[0]),
    ])));
    let mesher = PageMesher::new(
        world,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        Default::default(),
    )
    .unwrap();
    match PageResidencySession::new(mesher, world, options, None, 8, 1 << 20, 8) {
        Ok(session) => Some(session),
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("{error}");
            None
        }
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn background_geometry_matches_synchronous_frames_across_cameras() {
    let mut options = RenderOptions {
        width: 128,
        height: 96,
        supersample: 1,
        ..Default::default()
    };
    let Some(mut background) = open(&options) else {
        return;
    };
    let Some(mut synchronous) = open(&options) else {
        return;
    };
    background.enable_ram_geometry(1 << 20).unwrap();
    synchronous.enable_ram_geometry(1 << 20).unwrap();
    let (notify, notifications) = std::sync::mpsc::channel();
    background
        .start_ram_geometry_background_with_wakeup(4096, move || {
            notify.send(()).unwrap();
        })
        .unwrap();
    assert!(background.start_ram_geometry_background(4096).is_err());
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut previous = 0;
    while !background.prepare_ram_geometry(Duration::ZERO).unwrap() {
        let (prepared, total) = background.prepared_ram_pages();
        assert!(prepared >= previous && prepared <= total);
        previous = prepared;
        assert!(
            Instant::now() < deadline,
            "background worker failed to complete"
        );
        std::thread::yield_now();
    }
    while !synchronous.prepare_ram_geometry(Duration::ZERO).unwrap() {}
    assert_eq!(
        background.prepared_ram_pages(),
        synchronous.prepared_ram_pages()
    );
    for _ in 0..3 {
        notifications.recv_timeout(Duration::from_secs(2)).unwrap();
    }
    for yaw in [0.0, 45.0, 150.0] {
        options.yaw = yaw;
        let actual = background.render_frame(&options).unwrap();
        let expected = synchronous.render_frame(&options).unwrap();
        assert_eq!(actual.rgba, expected.rgba);
        assert_eq!(actual.statistics.missing_pages, 0);
        assert_eq!(actual.statistics.residency_mesh_us, 0);
        assert_eq!(
            actual.statistics.ram_geometry_bytes,
            expected.statistics.ram_geometry_bytes
        );
    }
}

#[test]
fn background_budget_error_reaches_the_polling_caller() {
    let options = RenderOptions {
        width: 64,
        height: 64,
        supersample: 1,
        ..Default::default()
    };
    let Some(mut session) = open(&options) else {
        return;
    };
    session.enable_ram_geometry(512).unwrap();
    session.start_ram_geometry_background(4096).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match session.prepare_ram_geometry(Duration::ZERO) {
            Err(error) => {
                assert_eq!(error.code, RenderErrorCode::OutputTooLarge);
                break;
            }
            Ok(_) => {
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
        }
    }
}

#[test]
fn background_callback_panic_is_reported_without_hanging_preparation() {
    let options = RenderOptions {
        width: 64,
        height: 64,
        supersample: 1,
        ..Default::default()
    };
    let Some(mut session) = open(&options) else {
        return;
    };
    session.enable_ram_geometry(1 << 20).unwrap();
    let first = std::sync::atomic::AtomicBool::new(true);
    session
        .start_ram_geometry_background_with_wakeup(4096, move || {
            if first.swap(false, std::sync::atomic::Ordering::Relaxed) {
                panic!("test callback failure");
            }
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match session.prepare_ram_geometry(Duration::ZERO) {
            Err(error) => {
                assert_eq!(error.code, RenderErrorCode::InvalidOptions);
                assert!(error.message.contains("worker panicked"));
                break;
            }
            Ok(_) => {
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
        }
    }
}
