use crate::ui::progress::Progress;
use crate::ui::{self, ACCENT, BOLD, MUTED};
use crate::{
    AssetArgs, CliError, LimitArgs, MeshOptionArgs, PreparedScene, apply_render_limits,
    load_materials, load_scene, mesh_limits, parse_texture_filter, warn_forced,
};
use blockscope_render::{
    Background, LightingProfile, RenderBackend, RenderOptions, RenderPrecision, render_mesh,
    render_mesh_with_progress, render_mesh_with_textures, render_mesh_with_textures_and_progress,
    uses_portal_effect, will_stream, write_png,
};
use clap::Args;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Args)]
#[command(after_help = "\
Examples:
  blockscope bench model.litematic
  blockscope bench model.litematic --iterations 5 --threads 8
  blockscope bench model.litematic --client-jar client.jar --json")]
pub(crate) struct BenchArgs {
    file: PathBuf,
    /// Output width in pixels.
    #[arg(long, default_value_t = 1024, value_name = "PIXELS")]
    width: u32,
    /// Output height in pixels.
    #[arg(long, default_value_t = 1024, value_name = "PIXELS")]
    height: u32,
    /// Camera elevation in degrees.
    #[arg(long, default_value_t = 30.0, value_name = "DEGREES")]
    elevation: f32,
    /// Fit a rotation-invariant bounding sphere instead of the yaw-dependent
    /// silhouette.
    #[arg(long)]
    sphere_fit: bool,
    /// Supersampling factor: 1, 2, 3, or 4.
    #[arg(long, default_value_t = 2, value_name = "N")]
    supersample: u32,
    /// Rasterizer worker threads; 0 selects available parallelism.
    #[arg(long, default_value_t = 0, value_name = "N")]
    threads: u32,
    /// Number of render iterations.
    #[arg(long, default_value_t = 3, value_name = "N")]
    iterations: u32,
    /// flat-v1 or simple-ao-v1.
    #[arg(long, default_value = "simple-ao-v1", value_name = "PROFILE")]
    lighting: String,
    /// Rasterization backend: cpu, gpu, or auto (default).
    #[arg(long, default_value = "auto", value_name = "BACKEND")]
    backend: String,
    /// CPU projection precision: exact (default) or fast.
    #[arg(long, default_value = "exact", value_name = "PRECISION")]
    precision: String,
    /// Print the report as JSON.
    #[arg(long)]
    json: bool,
    #[command(flatten)]
    assets: AssetArgs,
    #[command(flatten)]
    mesh: MeshOptionArgs,
    #[command(flatten)]
    content: crate::EntityContentArgs,
    #[command(flatten)]
    limits: LimitArgs,
}

#[derive(Debug, Clone, Copy)]
struct TimingSummary {
    min: f64,
    median: f64,
    mean: f64,
    max: f64,
}

pub(crate) fn run(args: BenchArgs) -> Result<(), CliError> {
    if args.iterations == 0 {
        return Err(CliError::input(
            "INVALID_RENDER_OPTIONS: iterations must be positive",
        ));
    }
    warn_forced(args.limits.force_limits);
    let progress = Progress::new(args.json);

    let lighting = LightingProfile::parse(&args.lighting).ok_or_else(|| {
        CliError::input(format!(
            "INVALID_RENDER_OPTIONS: unknown lighting profile '{}'",
            args.lighting
        ))
    })?;

    let backend = RenderBackend::parse(&args.backend).ok_or_else(|| {
        CliError::input(format!(
            "INVALID_RENDER_OPTIONS: unknown backend '{}'",
            args.backend
        ))
    })?;
    let precision = RenderPrecision::parse(&args.precision).ok_or_else(|| {
        CliError::input(format!(
            "INVALID_RENDER_OPTIONS: unknown precision '{}'",
            args.precision
        ))
    })?;
    let texture_filter = parse_texture_filter(&args.assets.texture_filter)?;
    let materials_stage = progress.stage("Loading materials");
    let materials = load_materials(&args.assets)?;
    materials_stage.finish();

    let parse_started = Instant::now();
    let parse_stage = progress.stage("Parsing scene");
    let (_, scene) = load_scene(
        &args.file,
        args.limits.force_limits,
        args.limits.ignore_block_entity_nbt,
    )?;
    parse_stage.finish();
    let parse_ms = parse_started.elapsed().as_secs_f64() * 1000.0;

    let bar = progress.bar("Building mesh");
    let prepared = {
        let update = |done, total| bar.update(done, total);
        crate::prepare_scene_with_progress(
            scene,
            materials.as_ref(),
            &mesh_limits(args.limits.force_limits),
            blockscope_entity_mesh::ScenePreparationOptions {
                threads: args.threads,
                mesh: args.mesh.options(),
                content: args.content.options(),
                ..Default::default()
            },
            Some(&update),
        )
    };
    bar.finish();
    let prepared = prepared?;
    let PreparedScene {
        scene,
        mesh,
        snapshot,
        textures,
        render_bounds,
        mesh_ms,
        report: mut content_report,
    } = prepared;
    crate::note_ignored_block_entity_nbt(&mut content_report, args.limits.ignore_block_entity_nbt);
    let mut options = RenderOptions {
        width: args.width,
        height: args.height,
        yaw: 45.0,
        elevation: args.elevation,
        sphere_fit: args.sphere_fit,
        background: Background::Transparent,
        lighting,
        supersample: args.supersample,
        threads: args.threads,
        texture_filter,
        backend,
        precision,
        ..Default::default()
    };
    options.render_bounds = render_bounds;
    apply_render_limits(args.limits.force_limits, &mut options);
    options.validate().map_err(CliError::from)?;
    if options.backend != RenderBackend::Cpu && uses_portal_effect(&mesh.pages, textures.as_ref()) {
        options.backend = RenderBackend::Cpu;
    }

    let mut render_samples = Vec::with_capacity(args.iterations as usize);
    let mut png_samples = Vec::with_capacity(args.iterations as usize);
    let mut png_bytes = 0u64;
    let mut last_output = None;

    for iteration in 0..args.iterations {
        let display_backend = if options.backend == RenderBackend::Auto {
            crate::backend_decision(
                &scene,
                &options,
                mesh.statistics.quads,
                false,
                textures.as_ref(),
                1,
            )
            .backend
        } else {
            options.backend
        };
        let gpu = display_backend == RenderBackend::Gpu;
        let streaming = !gpu && will_stream(&mesh, &options);
        let show_tile_progress = !gpu && !streaming;
        let render_bar = show_tile_progress.then(|| progress.bar("Rendering"));
        if let Some(bar) = &render_bar {
            bar.message(format!("Rendering {}/{}", iteration + 1, args.iterations));
        }
        let render_stage = (gpu || streaming).then(|| {
            progress.stage(if gpu {
                "Rendering (gpu)"
            } else {
                "Rendering (streaming)"
            })
        });
        let render_started = Instant::now();
        let output = {
            let update = |done, total| {
                if let Some(bar) = &render_bar {
                    bar.update(done, total);
                }
            };
            match (&textures, show_tile_progress) {
                (Some(textures), true) => render_mesh_with_textures_and_progress(
                    &scene, &mesh, &options, textures, &update,
                )
                .map_err(CliError::from)?,
                (None, true) => render_mesh_with_progress(&scene, &mesh, &options, &update)
                    .map_err(CliError::from)?,
                (Some(textures), false) => {
                    render_mesh_with_textures(&scene, &mesh, &options, textures)
                        .map_err(CliError::from)?
                }
                (None, false) => render_mesh(&scene, &mesh, &options).map_err(CliError::from)?,
            }
        };
        if let Some(bar) = render_bar {
            bar.finish();
        }
        if let Some(stage) = render_stage {
            stage.finish();
        }
        render_samples.push(render_started.elapsed().as_secs_f64() * 1000.0);

        let png_stage = progress.stage("Encoding PNG");
        let png_started = Instant::now();
        let mut bytes = Vec::new();
        write_png(&output, &mut bytes).map_err(CliError::from)?;
        png_stage.finish();
        png_samples.push(png_started.elapsed().as_secs_f64() * 1000.0);

        png_bytes = bytes.len() as u64;
        last_output = Some(output);
    }

    let output = last_output.expect("iterations is positive");
    let totals: Vec<f64> = render_samples
        .iter()
        .zip(&png_samples)
        .map(|(render, png)| render + png)
        .collect();
    let render = summarize(&render_samples);
    let png = summarize(&png_samples);
    let total = summarize(&totals);
    let peak_rss = peak_rss_bytes();

    if args.json {
        let report = serde_json::json!({
            "file": args.file.display().to_string(),
            "iterations": args.iterations,
            "width": options.width,
            "height": options.height,
            "supersample": options.supersample,
            "threads": options.threads,
            "backend": output.statistics.backend_used.as_str(),
            "precision": options.precision.as_str(),
            "parseMs": parse_ms,
            "meshMs": mesh_ms,
            "renderMs": timing_json(&render),
            "pngMs": timing_json(&png),
            "totalMs": timing_json(&total),
            "mesh": mesh.statistics,
            "meshBytes": mesh.heap_bytes(),
            "renderStatistics": output.statistics,
            "renderReport": crate::render_report_json(&content_report, output.statistics.backend_used.as_str())?,
            "pngBytes": png_bytes,
            "rgbaBytes": output.rgba.len() as u64,
            "peakRssBytes": peak_rss,
            "materials": snapshot.as_ref().map(|snapshot| snapshot.diagnostics().clone()),
        });
        let json = serde_json::to_string_pretty(&report).map_err(CliError::internal)?;
        println!("{json}");
    } else {
        crate::print_content_diagnostics(&content_report)?;
        ui::outln!(
            "{MUTED}file:{MUTED:#} {ACCENT}{}{ACCENT:#}",
            args.file.display()
        );
        ui::outln!(
            "{MUTED}size:{MUTED:#} {}x{} {MUTED}(supersample {}){MUTED:#}",
            options.width,
            options.height,
            options.supersample
        );
        ui::outln!(
            "{MUTED}threads:{MUTED:#} {}",
            if options.threads == 0 {
                "auto".to_string()
            } else {
                options.threads.to_string()
            }
        );
        ui::outln!("{MUTED}parse:{MUTED:#} {parse_ms:.2} ms");
        ui::outln!("{MUTED}mesh:{MUTED:#} {mesh_ms:.2} ms");
        print_timing("render", &render);
        print_timing("png", &png);
        print_timing("total", &total);
        ui::outln!(
            "{MUTED}mesh:{MUTED:#} {} pages, {} quads, {} vertices, {} bytes",
            mesh.statistics.pages,
            mesh.statistics.quads,
            mesh.statistics.vertices,
            mesh.heap_bytes()
        );
        ui::outln!(
            "{MUTED}buffers:{MUTED:#} {} rgba bytes, {} png bytes",
            output.rgba.len(),
            png_bytes
        );
        if let Some(peak_rss) = peak_rss {
            ui::outln!("{MUTED}peak rss:{MUTED:#} {} bytes", peak_rss);
        }
        if let Some(snapshot) = &snapshot {
            let diagnostics = snapshot.diagnostics();
            ui::outln!(
                "{MUTED}materials:{MUTED:#} pack {} states, chest {} states, fallback {} states, missing models {} missing textures {}",
                diagnostics.pack_models,
                diagnostics.chests,
                diagnostics.fallback_shapes,
                diagnostics.missing_models,
                diagnostics.missing_textures
            );
        }
    }

    Ok(())
}

fn summarize(samples: &[f64]) -> TimingSummary {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);

    let min = sorted.first().copied().unwrap_or(0.0);
    let max = sorted.last().copied().unwrap_or(0.0);
    let mean = sorted.iter().sum::<f64>() / sorted.len().max(1) as f64;
    let median = if sorted.is_empty() {
        0.0
    } else if sorted.len() % 2 == 1 {
        sorted[sorted.len() / 2]
    } else {
        (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) * 0.5
    };

    TimingSummary {
        min,
        median,
        mean,
        max,
    }
}

fn timing_json(summary: &TimingSummary) -> serde_json::Value {
    serde_json::json!({
        "min": summary.min,
        "median": summary.median,
        "mean": summary.mean,
        "max": summary.max,
    })
}

fn print_timing(name: &str, summary: &TimingSummary) {
    ui::outln!(
        "{BOLD}{name}:{BOLD:#} min {:.2} ms, median {:.2} ms, mean {:.2} ms, max {:.2} ms",
        summary.min,
        summary.median,
        summary.mean,
        summary.max
    );
}

/// Peak resident set size. Linux exposes it through `/proc`; macOS exposes it
/// through `getrusage`; other platforms report nothing rather than guessing.
fn peak_rss_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        for line in status.lines() {
            let Some(value) = line.strip_prefix("VmHWM:") else {
                continue;
            };
            let kilobytes = value
                .trim()
                .trim_end_matches("kB")
                .trim()
                .parse::<u64>()
                .ok()?;
            return Some(kilobytes * 1024);
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        #[repr(C)]
        struct TimeVal {
            tv_sec: usize,
            tv_usec: i32,
        }
        #[repr(C)]
        struct RUsage {
            ru_utime: TimeVal,
            ru_stime: TimeVal,
            ru_maxrss: i64,
            ru_ixrss: i64,
            ru_idrss: i64,
            ru_isrss: i64,
            ru_minflt: i64,
            ru_majflt: i64,
            ru_nswap: i64,
            ru_inblock: i64,
            ru_oublock: i64,
            ru_msgsnd: i64,
            ru_msgrcv: i64,
            ru_nsignals: i64,
            ru_nvcsw: i64,
            ru_nivcsw: i64,
        }
        const RUSAGE_SELF: i32 = 0;
        // SAFETY: the signature matches the platform libc `getrusage`.
        unsafe extern "C" {
            fn getrusage(who: i32, usage: *mut RUsage) -> i32;
        }
        // SAFETY: `RUsage` is a plain C-layout struct, and an all-zero value is
        // a valid starting point for the call.
        let mut usage: RUsage = unsafe { std::mem::zeroed() };
        // SAFETY: `usage` points to a live `RUsage` buffer.
        let ret = unsafe { getrusage(RUSAGE_SELF, &mut usage) };
        if ret == 0 && usage.ru_maxrss > 0 {
            Some(usage.ru_maxrss as u64)
        } else {
            None
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn peak_rss_on_macos_is_nonzero() {
        let rss = peak_rss_bytes();
        assert!(rss.is_some());
        assert!(rss.unwrap() > 0);
    }
}
