//! Interactive region pipeline benchmark.
//!
//! Measures the compact arena path on a real litematic and reports p50/p95
//! frame time, GPU time per pass from timestamp queries, visible geometry,
//! and resident bytes split by arena. The instanced WBOIT baseline is run on
//! the same cameras so the translucent strategy cost is an isolated delta.
//!
//! ```text
//! cargo run --release -p blockscope-cli --features gpu --example frame_session_bench -- \
//!   fixtures/private/000001.litematic --jar fixtures/private/texture/26.2-Fabric.jar \
//!   --width 1920 --height 1080 --frames 120
//! ```
//!
//! `--camera-script <path>` reads `yaw,elevation,zoom` lines, one per frame,
//! looping to `--frames`. A zoom of `1` keeps the auto fit. Without a script
//! the camera orbits at a fixed elevation.

#[cfg(feature = "gpu")]
use blockscope_render::RenderOptions;

#[cfg(feature = "gpu")]
fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

#[cfg(feature = "gpu")]
fn run() -> Result<(), String> {
    use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
    use blockscope_material::{AssetSource, MaterialSet};
    use blockscope_mesh::{MeshLimits, build_mesh_parallel};
    use std::time::Instant;

    let args = Args::parse(std::env::args().skip(1))?;
    let input =
        std::fs::read(&args.path).map_err(|error| format!("{}: {error}", args.path.display()))?;
    let decode_limits = DecodeLimits {
        max_input_bytes: 1 << 40,
        max_decompressed_bytes: 1 << 40,
        max_total_bytes: 1 << 40,
        ignore_block_entity_nbt: true,
        ..Default::default()
    };
    let scene_limits = LitematicLimits {
        max_volume_per_region: 1_000_000_000_000,
        max_total_volume: 1_000_000_000_000,
        ..Default::default()
    };
    let file = LitematicFile::parse_bytes(&input, &decode_limits, &scene_limits)
        .map_err(|error| error.to_string())?;
    let scene = file.into_scene().map_err(|error| error.to_string())?;

    let mesh_limits = MeshLimits {
        max_pages: usize::MAX,
        max_quads: usize::MAX,
        max_vertices: usize::MAX,
    };
    let mesh_started = Instant::now();
    let (mesh, textures) = match &args.jar {
        Some(jar) => {
            let mut source = AssetSource::new();
            source
                .add_jar(std::path::Path::new(jar))
                .map_err(|error| error.to_string())?;
            let materials = MaterialSet::open(source).map_err(|error| error.to_string())?;
            let states = scene
                .regions
                .iter()
                .flat_map(|region| region.palette.iter().cloned());
            let snapshot = materials.snapshot(states);
            let mesh = build_mesh_parallel(&scene, &snapshot, &mesh_limits, 12)
                .map_err(|error| error.to_string())?;
            (mesh, Some(snapshot))
        }
        None => {
            let catalog =
                blockscope_mesh::ColorBlockCatalog::new().map_err(|error| error.to_string())?;
            let states = scene
                .regions
                .iter()
                .flat_map(|region| region.palette.iter().cloned());
            let snapshot = catalog.snapshot(states);
            let mesh = build_mesh_parallel(&scene, &snapshot, &mesh_limits, 12)
                .map_err(|error| error.to_string())?;
            (mesh, None)
        }
    };
    let mesh_ms = mesh_started.elapsed().as_secs_f64() * 1000.0;

    let stats = &mesh.statistics;
    let name = args.path.file_name().map_or_else(
        || args.path.display().to_string(),
        |name| name.to_string_lossy().to_string(),
    );
    println!(
        "scene path={name} textured={} size={}x{}x{}",
        textures.is_some(),
        scene.bounds.max_exclusive[0] - scene.bounds.min[0],
        scene.bounds.max_exclusive[1] - scene.bounds.min[1],
        scene.bounds.max_exclusive[2] - scene.bounds.min[2],
    );
    println!(
        "mesh pages={} quads={} opaque={} cutout={} translucent={} mesh_ms={mesh_ms:.0}",
        stats.pages, stats.quads, stats.opaque_quads, stats.cutout_quads, stats.translucent_quads
    );

    let cameras = args.cameras()?;
    println!(
        "frames={} size={}x{} camera={}",
        cameras.len(),
        args.width,
        args.height,
        if args.camera_script.is_some() {
            "script"
        } else {
            "orbit"
        }
    );

    println!();
    println!("interactive (sorted translucent, compact arena):");
    let sorted = measure(
        &scene,
        &mesh,
        &cameras,
        textures.as_ref(),
        SessionKind::Interactive,
    )?;
    sorted.print("sorted");

    println!();
    println!("interactive_wboit (instanced WBOIT baseline, compact arena):");
    let wboit = measure(
        &scene,
        &mesh,
        &cameras,
        textures.as_ref(),
        SessionKind::Wboit,
    )?;
    wboit.print("wboit");

    // The first session pays atlas construction and pipeline warm-up that
    // can leak into GPU timing even after a warm-up frame. A second sorted
    // pass, with every pipeline already hot, is the honest comparison.
    println!();
    println!("interactive (sorted, second pass with all pipelines warm):");
    let sorted_warm = measure(
        &scene,
        &mesh,
        &cameras,
        textures.as_ref(),
        SessionKind::Interactive,
    )?;
    sorted_warm.print("sorted2");

    println!();
    println!(
        "translucent strategy delta (wboit - sorted2): frame_p50_ms={:+.2} gpu_frame_p50_us={:+}",
        wboit.frame_p50_ms - sorted_warm.frame_p50_ms,
        wboit.gpu_frame_p50_us as i64 - sorted_warm.gpu_frame_p50_us as i64,
    );
    Ok(())
}

#[cfg(feature = "gpu")]
struct Args {
    path: std::path::PathBuf,
    jar: Option<String>,
    camera_script: Option<String>,
    width: u32,
    height: u32,
    frames: u32,
}

#[cfg(feature = "gpu")]
impl Args {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let path = args.next().ok_or_else(|| {
            "usage: frame_session_bench <file.litematic> [--jar <jar>] [--camera-script <path>] \
             [--width <px>] [--height <px>] [--frames <n>]"
                .to_string()
        })?;
        let mut parsed = Self {
            path: std::path::PathBuf::from(path),
            jar: None,
            camera_script: None,
            width: 1920,
            height: 1080,
            frames: 120,
        };
        while let Some(flag) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--jar" => parsed.jar = Some(value()?),
                "--camera-script" => parsed.camera_script = Some(value()?),
                "--width" => parsed.width = parse(value()?, "--width")?,
                "--height" => parsed.height = parse(value()?, "--height")?,
                "--frames" => parsed.frames = parse(value()?, "--frames")?,
                other => return Err(format!("unknown argument {other:?}")),
            }
        }
        if parsed.width == 0 || parsed.height == 0 || parsed.frames == 0 {
            return Err("width, height, and frames must be positive".to_string());
        }
        Ok(parsed)
    }

    /// Build the per-frame camera options. A camera script loops to the
    /// requested frame count; without one the camera orbits at 30 degrees.
    fn cameras(&self) -> Result<Vec<RenderOptions>, String> {
        use blockscope_render::RenderBackend;
        let base = RenderOptions {
            width: self.width,
            height: self.height,
            supersample: 1,
            threads: 12,
            sphere_fit: true,
            backend: RenderBackend::Gpu,
            ..Default::default()
        };
        let count = self.frames as usize;
        let Some(script) = &self.camera_script else {
            return Ok((0..count)
                .map(|index| RenderOptions {
                    yaw: index as f32 * (360.0 / count as f32),
                    elevation: 30.0,
                    ..base.clone()
                })
                .collect());
        };
        let text = std::fs::read_to_string(script).map_err(|error| format!("{script}: {error}"))?;
        let mut keys: Vec<(f32, f32, f32)> = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split(',').map(str::trim);
            let mut next = |name: &str| -> Result<f32, String> {
                parts
                    .next()
                    .ok_or_else(|| format!("{script}:{}: missing {name}", number + 1))?
                    .parse()
                    .map_err(|error| format!("{script}:{}: {name}: {error}", number + 1))
            };
            keys.push((next("yaw")?, next("elevation")?, next("zoom")?));
        }
        if keys.is_empty() {
            return Err(format!("{script}: no camera keys"));
        }
        Ok((0..count)
            .map(|index| {
                let (yaw, elevation, zoom) = keys[index % keys.len()];
                RenderOptions {
                    yaw,
                    elevation,
                    camera_zoom: if zoom > 0.0 && (zoom - 1.0).abs() > 1e-3 {
                        Some(f64::from(zoom))
                    } else {
                        None
                    },
                    ..base.clone()
                }
            })
            .collect())
    }
}

#[cfg(feature = "gpu")]
fn parse(value: String, name: &str) -> Result<u32, String> {
    value.parse().map_err(|error| format!("{name}: {error}"))
}

#[cfg(feature = "gpu")]
#[derive(Clone, Copy)]
enum SessionKind {
    Interactive,
    Wboit,
}

#[cfg(feature = "gpu")]
struct Measurement {
    frame_p50_ms: f64,
    frame_p95_ms: f64,
    gpu_frame_p50_us: u64,
    gpu_frame_p95_us: u64,
    gpu_opaque_p50_us: u64,
    gpu_translucent_p50_us: u64,
    gpu_source: String,
    visible_p50: u64,
    total_regions: u64,
    drawn_p50: f64,
    resident_quads: u64,
    compact_quads: u64,
    fallback_quads: u64,
    resident_bytes: u64,
    translucent_bytes: u64,
    setup_ms: f64,
}

#[cfg(feature = "gpu")]
impl Measurement {
    fn print(&self, label: &str) {
        let mb = |bytes: u64| bytes as f64 / (1024.0 * 1024.0);
        println!(
            "{label} frame_ms p50={:.2} p95={:.2} fps_p50={:.1} setup_ms={:.0}",
            self.frame_p50_ms,
            self.frame_p95_ms,
            1000.0 / self.frame_p50_ms,
            self.setup_ms,
        );
        println!(
            "{label} gpu_us source={} frame p50={} p95={} opaque_p50={} translucent_p50={}",
            self.gpu_source,
            self.gpu_frame_p50_us,
            self.gpu_frame_p95_us,
            self.gpu_opaque_p50_us,
            self.gpu_translucent_p50_us,
        );
        println!(
            "{label} geometry visible_p50={:.0} total_regions={} drawn_p50={:.1}",
            self.visible_p50, self.total_regions, self.drawn_p50,
        );
        println!(
            "{label} resident quads={} compact={} fallback={} bytes_total={:.1}MB translucent={:.1}MB",
            self.resident_quads,
            self.compact_quads,
            self.fallback_quads,
            mb(self.resident_bytes),
            mb(self.translucent_bytes),
        );
    }
}

#[cfg(feature = "gpu")]
fn measure(
    scene: &blockscope_scene::Scene,
    mesh: &blockscope_mesh::Mesh,
    cameras: &[RenderOptions],
    textures: Option<&blockscope_material::MaterialSnapshot>,
    kind: SessionKind,
) -> Result<Measurement, String> {
    use blockscope_render::GpuFrameSession;
    use std::time::Instant;

    let open = Instant::now();
    let mut session = match kind {
        SessionKind::Interactive => GpuFrameSession::new_interactive(
            scene,
            mesh,
            &cameras[0],
            textures.map(|s| s.textures()),
        ),
        SessionKind::Wboit => GpuFrameSession::new_interactive_wboit(
            scene,
            mesh,
            &cameras[0],
            textures.map(|s| s.textures()),
        ),
    }
    .map_err(|error| error.to_string())?;
    let setup_ms = open.elapsed().as_secs_f64() * 1000.0;
    let (resident_quads, compact_quads, fallback_quads, resident_bytes, translucent_bytes) = (
        session.resident_quads(),
        session.compact_quads(),
        session.fallback_quads(),
        session.resident_bytes(),
        session.translucent_bytes(),
    );

    // One warm-up frame so shader compilation and the first resolve do not
    // land in the measured window.
    session
        .render_frame_no_readback(&cameras[0])
        .map_err(|error| error.to_string())?;
    session.wait_for_gpu().map_err(|error| error.to_string())?;

    let mut frame_ms = Vec::with_capacity(cameras.len());
    let mut gpu_frame = Vec::with_capacity(cameras.len());
    let mut visible = Vec::with_capacity(cameras.len());
    let mut drawn = Vec::with_capacity(cameras.len());
    let mut gpu_opaque = Vec::with_capacity(cameras.len());
    let mut gpu_translucent = Vec::with_capacity(cameras.len());
    let mut total_regions = 0u64;
    let mut gpu_source = String::from("wall_clock");
    for camera in cameras {
        let started = Instant::now();
        let statistics = session
            .render_frame_no_readback(camera)
            .map_err(|error| error.to_string())?;
        session.wait_for_gpu().map_err(|error| error.to_string())?;
        frame_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        // Timestamps describe the frame whose resolve was just read, which is
        // the previous iteration; recording them in order keeps p50/p95 honest.
        gpu_frame.push(statistics.gpu.gpu_frame_us);
        gpu_opaque.push(statistics.gpu.gpu_opaque_us);
        gpu_translucent.push(statistics.gpu.gpu_translucent_us);
        gpu_source = statistics.gpu.gpu_time_source.clone();
        visible.push(statistics.visible_quads);
        drawn.push(statistics.drawn_regions as f64);
        total_regions = total_regions.max(statistics.total_regions);
    }
    // The last frame's resolve is read by the final wait but not reported by
    // any statistics; one more no-op frame would measure it, so the GPU
    // arrays are one shorter than the wall-clock array. Trim to align.
    let n = gpu_frame.len().min(frame_ms.len()).saturating_sub(1);
    frame_ms.truncate(n);
    gpu_frame.truncate(n);
    gpu_opaque.truncate(n);
    gpu_translucent.truncate(n);
    visible.truncate(n);
    drawn.truncate(n);

    Ok(Measurement {
        frame_p50_ms: percentile_u64(
            &frame_ms
                .iter()
                .map(|ms| (ms * 1000.0) as u64)
                .collect::<Vec<_>>(),
        ) as f64
            / 1000.0,
        frame_p95_ms: percentile_u64_p95(
            &frame_ms
                .iter()
                .map(|ms| (ms * 1000.0) as u64)
                .collect::<Vec<_>>(),
        ) as f64
            / 1000.0,
        gpu_frame_p50_us: percentile_u64(&gpu_frame),
        gpu_frame_p95_us: percentile_u64_p95(&gpu_frame),
        gpu_opaque_p50_us: percentile_u64(&gpu_opaque),
        gpu_translucent_p50_us: percentile_u64(&gpu_translucent),
        gpu_source,
        visible_p50: percentile_u64(&visible),
        total_regions,
        drawn_p50: percentile_u64(&drawn.iter().map(|d| *d as u64).collect::<Vec<_>>()) as f64,
        resident_quads,
        compact_quads,
        fallback_quads,
        resident_bytes,
        translucent_bytes,
        setup_ms,
    })
}

#[cfg(feature = "gpu")]
fn percentile_u64(values: &[u64]) -> u64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.get(sorted.len() / 2).copied().unwrap_or(0)
}

#[cfg(feature = "gpu")]
fn percentile_u64_p95(values: &[u64]) -> u64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let index = (sorted.len() * 95).div_ceil(100).saturating_sub(1);
    sorted.get(index).copied().unwrap_or(0)
}

#[cfg(not(feature = "gpu"))]
fn main() {
    eprintln!("build with --features gpu");
}
