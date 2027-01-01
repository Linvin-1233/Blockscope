//! Complete-frame navigation benchmark and private synthetic acceptance suite.
#[path = "viewer/assets.rs"]
mod assets;
#[path = "drag_bench/cases.rs"]
mod cases;
#[cfg(windows)]
#[path = "viewer/driver.rs"]
mod driver;
use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
use blockscope_entity_mesh::prepare_scene_stream;
use blockscope_mesh::MeshLimits;
use blockscope_render::{
    NavigationScene, PageResidencySession, RenderBackend, RenderOptions, RenderPrecision,
    StreamingRenderer,
};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[cfg(windows)]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Parser)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Compare each synthetic scene and its stopped frame against CPU Exact.
    Quality {
        fixtures: PathBuf,
        #[arg(long)]
        case: Option<String>,
    },
    /// Time a full-resolution route, waiting for every frame.
    Time {
        schematic: PathBuf,
        jar: PathBuf,
        #[arg(value_parser=["slow","fast","jump"])]
        route: String,
        /// Compare the last frame to CPU Exact and save both PNGs outside the timing.
        #[arg(long)]
        compare: Option<PathBuf>,
        /// Square viewport for bounded stress runs. Default is 3840x2160.
        #[arg(long)]
        size: Option<u32>,
        #[arg(long, default_value_t = 128, value_parser = clap::value_parser!(i32).range(1..))]
        frames: i32,
    },
}

fn main() -> Result<()> {
    match Args::parse().command {
        Command::Quality { fixtures, case } => {
            let manifest: serde_json::Value =
                serde_json::from_slice(&std::fs::read(fixtures.join("synthetic/cases.json"))?)?;
            let mut seen = 0;
            for item in manifest["cases"].as_array().ok_or("missing cases")? {
                let name = item["id"].as_str().ok_or("missing id")?;
                if case.as_deref().is_some_and(|filter| name != filter) {
                    continue;
                }
                let file = fixtures
                    .join("synthetic")
                    .join(item["file"].as_str().ok_or("missing file")?);
                let jar = fixtures
                    .join("texture")
                    .join(item["jar"].as_str().ok_or("missing jar")?);
                let records = (
                    item["entities"].as_u64().ok_or("missing entity count")?,
                    item["blockEntities"]
                        .as_u64()
                        .ok_or("missing block entity count")?,
                );
                run(&file, &jar, None, None, None, Some(records))?;
                seen += 1;
            }
            for (name, scene) in cases::scenes()? {
                if case.as_deref().is_some_and(|filter| name != filter) {
                    continue;
                }
                run(
                    Path::new(name),
                    &fixtures.join("texture/1.20.1.jar"),
                    None,
                    Some(scene),
                    None,
                    None,
                )?;
                seen += 1;
            }
            if seen == 0 {
                return Err("no matching synthetic case".into());
            }
            Ok(())
        }
        Command::Time {
            schematic,
            jar,
            route,
            compare,
            size,
            frames,
        } => run(
            &schematic,
            &jar,
            Some((&route, size, frames)),
            None,
            compare.as_deref(),
            None,
        ),
    }
}

fn run(
    file: &Path,
    jar: &Path,
    route: Option<(&str, Option<u32>, i32)>,
    generated: Option<blockscope_scene::Scene>,
    compare: Option<&Path>,
    expected_records: Option<(u64, u64)>,
) -> Result<()> {
    let boot = Instant::now();
    #[cfg(windows)]
    driver::configure();
    let warm = std::thread::spawn(PageResidencySession::warm_up_device);
    let assets = assets::start(jar.to_owned())?;
    let scene = if let Some(scene) = generated {
        scene
    } else {
        LitematicFile::parse_bytes(
            &std::fs::read(file)?,
            &DecodeLimits {
                max_input_bytes: 1 << 36,
                max_decompressed_bytes: 1 << 36,
                max_total_bytes: 1 << 36,
                max_array_len: i32::MAX as usize,
                max_tags: 100_000_000,
                ignore_block_entity_nbt: false,
                ..Default::default()
            },
            &LitematicLimits {
                max_volume_per_region: 1 << 36,
                max_total_volume: 1 << 36,
                max_regions: 4096,
                ..Default::default()
            },
        )?
        .into_render_scene()?
    };
    if let Some(expected) = expected_records {
        assert_eq!(
            (scene.statistics.entities, scene.statistics.block_entities),
            expected,
            "{}: check NBT decoding before comparing images",
            file.display()
        );
    }
    // Match the viewer: compile the predicted layout while resolving assets.
    std::thread::Builder::new().spawn(PageResidencySession::navigation_warmup(&scene))?;
    let materials = assets.join().map_err(|_| "asset loading panicked")??;
    let limits = MeshLimits {
        max_pages: usize::MAX,
        max_quads: usize::MAX,
        max_vertices: usize::MAX,
    };
    let prepared = NavigationScene::new(&scene, &materials, limits.clone())?;
    let (width, height) = if let Some((_, size, _)) = route {
        size.map_or((3840, 2160), |n| (n, n))
    } else {
        (512, 384)
    };
    let mut options = RenderOptions {
        width,
        height,
        supersample: 1,
        sphere_fit: true,
        elevation: 30.,
        yaw: 45.,
        backend: RenderBackend::Gpu,
        precision: RenderPrecision::Exact,
        threads: 4,
        ..Default::default()
    };
    let mut session = prepared.open(&options)?;
    warm.join().map_err(|_| "GPU warmup panicked")??;
    assert_eq!(session.mode(), "Ray", "full model navigation required");
    eprintln!(
        "{} mode={} entities={} block_entities={} content_warnings={}",
        file.display(),
        session.mode(),
        scene.statistics.entities,
        scene.statistics.block_entities,
        prepared.content_warnings()
    );
    if let Some(report) = prepared.report() {
        for diagnostic in &report.diagnostics {
            eprintln!("{}: {}", diagnostic.code, diagnostic.message);
        }
    }
    if let Some((route, _, frames)) = route {
        let mut times = Vec::new();
        let warmup = frames.min(16);
        for i in -warmup..=frames {
            if i > 0 {
                let t = f64::from(i);
                if route == "jump" {
                    let j = (t / 29.).floor();
                    options.yaw = (45. + 143. * j + 70. * (t * 0.094).sin()) as f32;
                    options.elevation = (66. * (t * 0.072 + j).cos()) as f32;
                    options.camera_zoom = Some(1.55 + 0.74 * (t * 0.116 + j).sin());
                    let offset = [
                        42. * (t * 0.11 + j).sin(),
                        21. * (t * 0.13).cos(),
                        35. * (t * 0.07 - j).cos(),
                    ];
                    options.camera_target = Some(std::array::from_fn(|a| {
                        scene.bounds.min[a] as f64 + scene.bounds.size()[a] as f64 * 0.5 + offset[a]
                    }));
                } else {
                    let (yaw, el) = if route == "slow" {
                        (0.75, 0.125)
                    } else {
                        (4.5, 0.25)
                    };
                    options.yaw =
                        45. + (i - 2 * (i - 44).max(0) + 2 * (i - 104).max(0)) as f32 * yaw;
                    options.elevation = 30. + (i - 2 * (i - 64).max(0)) as f32 * el;
                }
            }
            let start = Instant::now();
            let stats = session.render_frame_no_readback(&options)?;
            session.wait_for_gpu()?;
            let ms = start.elapsed().as_secs_f64() * 1000.;
            if stats.missing_pages != 0 {
                return Err("missing pages".into());
            }
            if i == -warmup {
                println!("first_interactive_us={}", boot.elapsed().as_micros());
            }
            if i > 0 {
                times.push(ms);
                println!("frame {i} {ms:.4}");
            }
        }
        times.sort_unstable_by(f64::total_cmp);
        let percentile = |p: usize| times[(times.len() * p).div_ceil(100) - 1];
        println!(
            "{route} fps={:.2} p95={:.3} p99={:.3} max={:.3}",
            f64::from(frames) * 1000. / times.iter().sum::<f64>(),
            percentile(95),
            percentile(99),
            percentile(100)
        );
        if compare.is_none() {
            return Ok(());
        }
    }
    let reference = prepare_scene_stream(&scene, Some(&materials), &limits, Default::default())?;
    let views = if route.is_some() {
        vec![options.yaw]
    } else {
        vec![45., 135., -45.]
    };
    for yaw in views {
        options.yaw = yaw;
        let moving = session.render_frame_no_readback(&options)?;
        let frame = session.readback_frame()?;
        session.render_frame_no_readback(&options)?;
        assert!(
            frame.rgba == session.readback_frame()?.rgba,
            "changed after release"
        );
        let cpu_options = RenderOptions {
            backend: RenderBackend::Cpu,
            render_bounds: Some(if route.is_some() {
                prepared.render_bounds()
            } else {
                reference.render_bounds
            }),
            ..options.clone()
        };
        let (expected, _) = StreamingRenderer::pull_prepared(&cpu_options, &reference, None)?;
        if let Some(directory) = compare {
            std::fs::create_dir_all(directory)?;
            for (name, image) in [("gpu", &frame), ("cpu", &expected)] {
                let mut file = std::fs::File::create(directory.join(format!("{name}.png")))?;
                blockscope_render::write_png(image, &mut file)?;
            }
        }
        let (mut visible, mut coverage, mut small, mut large, mut max) = (0, 0, 0, 0, 0);
        for (actual, cpu) in frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(expected.rgba.as_chunks::<4>().0.iter())
        {
            if cpu[3] != 0 {
                visible += 1;
            }
            let d = actual
                .iter()
                .zip(cpu)
                .map(|(&a, &b)| a.abs_diff(b))
                .max()
                .unwrap();
            max = max.max(d);
            if (actual[3] == 0) != (cpu[3] == 0) {
                coverage += 1;
            } else if d > 2 {
                large += 1;
            } else if d > 0 {
                small += 1;
            }
        }
        println!(
            "yaw={yaw} cpu={visible} coverage={coverage} delta1_2={small} delta_gt2={large} max={max}"
        );
        assert!(visible > 0, "empty CPU reference");
        assert_eq!(coverage, 0, "{} yaw={yaw}", file.display());
        assert_eq!(moving.missing_pages, 0);
        assert_eq!(frame.rgba.len(), expected.rgba.len());
    }
    Ok(())
}
