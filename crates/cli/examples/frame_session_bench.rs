//! Interactive region pipeline benchmark.
//!
//! Measures the compact arena path on a real litematic and reports p50/p95
//! frame time, GPU time per pass from timestamp queries, visible geometry,
//! and resident bytes split by arena. The compact WBOIT session is run on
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
//! the camera orbits at a fixed elevation. An optional `tx,ty,tz` after the
//! zoom sets the camera target, which is what lets page occlusion run: a
//! camera with neither target nor zoom frames the whole scene and skips it.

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
    use blockscope_mesh::{MeshLimits, build_mesh_parallel_with_options};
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
    // Structured so the state layout can be measured next to the arena on
    // Greedy is mutually exclusive with structured output, so a greedy run
    // measures the arena alone: it merges coplanar faces across blocks,
    // which is exactly what the per-block instance layout cannot express.
    let structured = if args.greedy {
        blockscope_mesh::MeshBuildOptions::GREEDY
    } else {
        blockscope_mesh::MeshBuildOptions {
            structured: true,
            ..Default::default()
        }
    };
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
            let mesh =
                build_mesh_parallel_with_options(&scene, &snapshot, &mesh_limits, 12, structured)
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
            let mesh =
                build_mesh_parallel_with_options(&scene, &snapshot, &mesh_limits, 12, structured)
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
        "mesh pages={} quads={} opaque={} cutout={} translucent={} states={} mesh_ms={mesh_ms:.0}",
        stats.pages,
        stats.quads,
        stats.opaque_quads,
        stats.cutout_quads,
        stats.translucent_quads,
        mesh.states.len()
    );
    if args.greedy {
        println!("mesh greedy=true (structured off, arena only)");
    }
    if let Some(info) = blockscope_render::gpu_adapter_info() {
        println!(
            "adapter name={} vram={:.0}MB working_set={:.0}MB source={}",
            info.name,
            info.vram_bytes as f64 / (1024.0 * 1024.0),
            info.working_set_bytes as f64 / (1024.0 * 1024.0),
            info.vram_source,
        );
    }
    // How much of the mesh the state layout can instance. A state whose
    // model has float-position or billboard quads, or more than 32 quads,
    // stays on the arena whatever the layout. Empty for a greedy mesh.
    if !args.greedy {
        let eligibility = mesh.state_instancing_eligibility();
        println!(
            "state eligibility instanced_quads={} arena_only_quads={} instanced_states={} arena_only_states={}",
            eligibility.instanced_quads,
            eligibility.arena_only_quads,
            eligibility.instanced_states,
            eligibility.arena_only_states
        );
    }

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
    // One throwaway session pays atlas construction, shader compilation,
    // and pipeline warm-up that would otherwise land on whichever pass
    // runs first. Every measured pass below starts with hot pipelines.
    let warm = measure(
        &scene,
        &mesh,
        &cameras[..2],
        textures.as_ref(),
        SessionKind::Interactive,
    )?;
    drop(warm);

    println!("interactive (admission's choice, sorted translucent):");
    let auto = measure(
        &scene,
        &mesh,
        &cameras,
        textures.as_ref(),
        SessionKind::Interactive,
    )?;
    auto.print("auto");

    println!();
    println!("interactive_arena (compact arena, forced):");
    // On scenes the arena cannot hold this is refused with the byte count,
    // which is itself the measurement: the arena is not an option there.
    let arena = measure(
        &scene,
        &mesh,
        &cameras,
        textures.as_ref(),
        SessionKind::Arena,
    );
    let arena = match arena {
        Ok(measurement) => {
            measurement.print("arena");
            Some(measurement)
        }
        Err(error) => {
            println!("arena refused: {error}");
            None
        }
    };

    // The state layout needs a structured mesh; a greedy mesh has no
    // per-block instances to instance, so this pass is skipped.
    if !args.greedy {
        println!();
        println!("interactive_state (block-state instancing, forced):");
        let state = measure(
            &scene,
            &mesh,
            &cameras,
            textures.as_ref(),
            SessionKind::State,
        )?;
        state.print("state");

        if let Some(arena) = arena {
            println!();
            println!(
                "layout delta (state - arena): frame_p50_ms={:+.2} gpu_frame_p50_us={:+} bytes={:+.1}MB",
                state.frame_p50_ms - arena.frame_p50_ms,
                state.gpu_frame_p50_us as i64 - arena.gpu_frame_p50_us as i64,
                (state.resident_bytes as f64 - arena.resident_bytes as f64) / (1024.0 * 1024.0),
            );
        } else {
            println!();
            println!(
                "layout delta: arena refused, state is the only renderable layout at {:.1}MB",
                state.resident_bytes as f64 / (1024.0 * 1024.0)
            );
        }
    }

    println!();
    println!("interactive_wboit (compact WBOIT translucent):");
    let wboit = measure(
        &scene,
        &mesh,
        &cameras,
        textures.as_ref(),
        SessionKind::Wboit,
    );
    match wboit {
        Ok(wboit) => {
            wboit.print("wboit");
            println!();
            println!(
                "translucent strategy delta (wboit - auto): frame_p50_ms={:+.2} gpu_frame_p50_us={:+}",
                wboit.frame_p50_ms - auto.frame_p50_ms,
                wboit.gpu_frame_p50_us as i64 - auto.gpu_frame_p50_us as i64,
            );
        }
        Err(error) => println!("wboit refused: {error}"),
    }
    Ok(())
}

#[cfg(feature = "gpu")]
struct Args {
    path: std::path::PathBuf,
    jar: Option<String>,
    camera_script: Option<String>,
    /// Merge coplanar faces; measures the arena without structured output.
    greedy: bool,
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
            greedy: false,
            width: 1920,
            height: 1080,
            frames: 120,
        };
        while let Some(flag) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--jar" => parsed.jar = Some(value()?),
                "--camera-script" => parsed.camera_script = Some(value()?),
                "--greedy" => parsed.greedy = true,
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
        let mut keys: Vec<CameraKey> = Vec::new();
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
            let yaw = next("yaw")?;
            let elevation = next("elevation")?;
            let zoom = next("zoom")?;
            // Target coordinates are optional and may be fractional.
            let target = match (parts.next(), parts.next(), parts.next()) {
                (Some(x), Some(y), Some(z)) => {
                    let parse = |value: &str, name: &str| -> Result<f64, String> {
                        value
                            .trim()
                            .parse()
                            .map_err(|error| format!("{script}:{}: {name}: {error}", number + 1))
                    };
                    Some([parse(x, "tx")?, parse(y, "ty")?, parse(z, "tz")?])
                }
                _ => None,
            };
            keys.push(CameraKey {
                yaw,
                elevation,
                zoom,
                target,
            });
        }
        if keys.is_empty() {
            return Err(format!("{script}: no camera keys"));
        }
        Ok((0..count)
            .map(|index| {
                let key = &keys[index % keys.len()];
                RenderOptions {
                    yaw: key.yaw,
                    elevation: key.elevation,
                    camera_target: key.target,
                    camera_zoom: if key.zoom > 0.0 && (key.zoom - 1.0).abs() > 1e-3 {
                        Some(f64::from(key.zoom))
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
struct CameraKey {
    yaw: f32,
    elevation: f32,
    zoom: f32,
    target: Option<[f64; 3]>,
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
    State,
    /// Arena layout forced, for benches on scenes where admission picks the
    /// state layout and the arena's cost is still wanted.
    Arena,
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
    /// Translucent quads on the compact arenas and on the fallback.
    translucent_quads: u64,
    translucent_fallback_quads: u64,
    /// Admission's view: which candidate is smaller and both sizes.
    state_smaller: Option<bool>,
    arena_candidate_bytes: u64,
    state_candidate_bytes: u64,
    setup_ms: f64,
    /// Page culling: occupied pages, frustum pages, and the frustum pages the
    /// occlusion search did not reach. The last two are p50 over frames.
    pages_total: u64,
    pages_frustum_p50: u64,
    pages_occluded_p50: u64,
    pages_drawn_p50: u64,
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
            "{label} pages total={} frustum_p50={} occluded_p50={} drawn_p50={}",
            self.pages_total, self.pages_frustum_p50, self.pages_occluded_p50, self.pages_drawn_p50,
        );
        println!(
            "{label} resident quads={} compact={} fallback={} bytes_total={:.1}MB translucent={:.1}MB translucent_quads={} translucent_fallback={}",
            self.resident_quads,
            self.compact_quads,
            self.fallback_quads,
            mb(self.resident_bytes),
            mb(self.translucent_bytes),
            self.translucent_quads,
            self.translucent_fallback_quads,
        );
        if let Some(state_smaller) = self.state_smaller {
            println!(
                "{label} admission state_smaller={state_smaller} arena_candidate={:.1}MB state_candidate={:.1}MB",
                mb(self.arena_candidate_bytes),
                mb(self.state_candidate_bytes),
            );
        }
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
        SessionKind::State => GpuFrameSession::new_interactive_state(
            scene,
            mesh,
            &cameras[0],
            textures.map(|s| s.textures()),
        ),
        SessionKind::Arena => GpuFrameSession::new_interactive_arena(
            scene,
            mesh,
            &cameras[0],
            textures.map(|s| s.textures()),
        ),
    }
    .map_err(|error| error.to_string())?;
    let setup_ms = open.elapsed().as_secs_f64() * 1000.0;
    let (
        resident_quads,
        compact_quads,
        fallback_quads,
        resident_bytes,
        translucent_bytes,
        translucent_quads,
        translucent_fallback_quads,
    ) = (
        session.resident_quads(),
        session.compact_quads(),
        session.fallback_quads(),
        session.resident_bytes(),
        session.translucent_bytes(),
        session.translucent_quads(),
        session.translucent_fallback_quads(),
    );
    let choice = session.layout_choice();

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
    let mut pages_total = 0u64;
    let mut pages_frustum = Vec::with_capacity(cameras.len());
    let mut pages_occluded = Vec::with_capacity(cameras.len());
    let mut pages_drawn = Vec::with_capacity(cameras.len());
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
        pages_total = pages_total.max(statistics.pages_total);
        pages_frustum.push(statistics.pages_frustum);
        pages_occluded.push(statistics.pages_occluded);
        pages_drawn.push(statistics.pages_drawn);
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
    pages_frustum.truncate(n);
    pages_occluded.truncate(n);
    pages_drawn.truncate(n);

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
        translucent_quads,
        translucent_fallback_quads,
        state_smaller: choice.map(|c| c.state_smaller),
        arena_candidate_bytes: choice.map_or(0, |c| c.arena_bytes),
        state_candidate_bytes: choice.map_or(0, |c| c.state_bytes),
        setup_ms,
        pages_total,
        pages_frustum_p50: percentile_u64(&pages_frustum),
        pages_occluded_p50: percentile_u64(&pages_occluded),
        pages_drawn_p50: percentile_u64(&pages_drawn),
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
