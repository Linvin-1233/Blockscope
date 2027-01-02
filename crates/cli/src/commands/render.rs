mod band;
mod candidate;
mod dda;
mod limits;
mod output;
#[cfg(windows)]
mod placement;
mod summary;
mod terminal;
mod textures;
use output::{print_render_stats, view_output_path, write_view_output};
use terminal::terminal_options;

use crate::runtime::preparation::Stage;
use crate::ui::progress::Progress;
use crate::ui::{self, ACCENT, HEADER, MUTED, WARNING};
use crate::{
    AssetArgs, CliError, LimitArgs, MeshOptionArgs, apply_render_limits, mesh_limits,
    parse_background, parse_texture_filter, warn_forced,
};
use blockscope_entity_mesh::{ScenePreparationOptions, prepare_scene_stream_with_phases};
use blockscope_render::terminal::enable_windows_virtual_terminal;
use blockscope_render::{
    Background, LightingProfile, RenderBackend, RenderOptions, RenderOutput, RenderPrecision,
    RenderStatistics, TerminalOptions, band::BandRenderer, encode_terminal,
};
use clap::Args;
use std::fs::File;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum StreamMeshMode {
    /// Stream the mesh, which is the default.
    Auto,
    /// Always stream the mesh.
    On,
    /// Retain the full mesh.
    Off,
}

/// Per-view metadata kept after the RGBA buffer has been written and dropped.
struct ViewResult {
    path: PathBuf,
    statistics: RenderStatistics,
    width: u32,
    height: u32,
    yaw: f32,
    elevation: f32,
    lighting: LightingProfile,
    background: Background,
    render_ms: f64,
    png_ms: f64,
    /// Encoded terminal graphics. Every view is encoded before the first image
    /// is written so all summaries stay together and the images remain
    /// contiguous at the end instead of scrolling each other away.
    terminal: Option<Vec<u8>>,
}

const DEFAULT_EDGE: u32 = 1024;

fn parse_size(input: &str) -> Result<(u32, u32), String> {
    let dimension = |s: &str| {
        s.parse::<u32>().ok().ok_or_else(|| {
            "expected 1080p, 1440p, 4k, 8k, pixels or WIDTHxHEIGHT (33–8192 per side)".to_owned()
        })
    };
    match input.to_ascii_lowercase().as_str() {
        "1080p" => Ok((1920, 1080)),
        "1440p" => Ok((2560, 1440)),
        "4k" => Ok((3840, 2160)),
        "8k" => Ok((7680, 4320)),
        value => {
            let (w, h) = value.split_once('x').unwrap_or((value, value));
            Ok((dimension(w)?, dimension(h)?))
        }
    }
}

#[derive(Debug, Args)]
pub(crate) struct RenderArgs {
    /// Litematic schematic to render.
    pub(crate) file: Option<PathBuf>,
    /// PNG in current directory by default. Explicit paths overwrite.
    ///
    /// Defaults to the input name with a .png extension in the current directory. If taken, append -2, -3, etc. Multiple views share a number and add -yaw-ANGLE. Explicit paths overwrite.
    #[arg(short, long, value_name = "PATH")]
    output: Option<PathBuf>,
    /// 1080p, 1440p, 4k, 8k (7680x4320), square pixels or WIDTHxHEIGHT (33–8192 per side; default: 1024x1024).
    #[arg(long, value_parser = parse_size, conflicts_with_all = ["width", "height"])]
    size: Option<(u32, u32)>,
    /// Print only saved paths, one per line.
    #[arg(short, long, conflicts_with_all = ["json", "verbose"])]
    quiet: bool,
    /// Show detailed timing and render statistics.
    #[arg(long)]
    verbose: bool,
    /// Single-view CPU or DDA PNG band height in final rows (DDA default: 64 or image height, whichever is smaller).
    #[arg(long, value_name = "N", allow_negative_numbers=true, value_parser=band::parse_rows)]
    band_rows: Option<u32>,
    #[command(flatten)]
    selection: candidate::SelectionArgs,
    /// Output width in pixels (33–8192).
    #[arg(long, default_value_t = DEFAULT_EDGE, value_name = "PIXELS")]
    width: u32,
    /// Output height in pixels (33–8192).
    #[arg(long, default_value_t = DEFAULT_EDGE, value_name = "PIXELS")]
    height: u32,
    /// Horizontal rotation: 0 from south, 45 from southwest.
    #[arg(long, default_value_t = 45.0, value_name = "DEGREES")]
    yaw: f32,
    /// Camera elevation in degrees.
    #[arg(long, default_value_t = 30.0, value_name = "DEGREES")]
    elevation: f32,
    /// Fit a rotation-invariant bounding sphere instead of the yaw-dependent
    /// silhouette. Use for turntables or animated camera orbits.
    #[arg(long)]
    sphere_fit: bool,
    /// "transparent" or #RRGGBB / #RRGGBBAA.
    #[arg(long, default_value = "transparent", value_name = "COLOR")]
    background: String,
    /// flat-v1 or simple-ao-v1.
    #[arg(long, default_value = "simple-ao-v1", value_name = "PROFILE")]
    lighting: String,
    /// cpu, gpu, auto or dda (experimental CPU rays).
    #[arg(long, default_value = "auto", value_name = "BACKEND")]
    backend: String,
    /// CPU projection precision: exact (default) or fast.
    #[arg(long, default_value = "exact", value_name = "PRECISION")]
    precision: String,
    /// 1–4. Higher gives smoother edges but takes longer. Image dimensions stay the same.
    #[arg(long, visible_alias = "ss", default_value_t = 2, value_name = "N")]
    supersample: u32,
    /// Worker threads; 0 selects automatically.
    #[arg(long, default_value_t = 0, value_name = "N")]
    threads: u32,
    /// Comma-separated yaw angles, for example 45,225.
    #[arg(long, value_name = "LIST")]
    views: Option<String>,
    /// Print render statistics as JSON.
    #[arg(long)]
    json: bool,
    /// Display the rendered image directly in the terminal.
    #[arg(long, short = 't')]
    terminal: bool,
    /// Terminal graphics protocol: auto, kitty, iterm2, sixel, or halfblocks.
    #[arg(long, value_name = "PROTOCOL")]
    terminal_protocol: Option<String>,
    /// Terminal display width in character columns.
    #[arg(long, value_name = "COLS")]
    terminal_width: Option<u32>,
    /// Terminal display height in character rows.
    #[arg(long, value_name = "ROWS")]
    terminal_height: Option<u32>,
    /// Skip writing output image file (useful with --terminal).
    #[arg(long)]
    no_file: bool,
    /// Mesh streaming: auto and on stream the mesh, off keeps the full mesh.
    /// `--stream-mesh` without a value means on.
    #[arg(
        long,
        value_enum,
        num_args = 0..=1,
        default_missing_value = "on",
        default_value = "auto"
    )]
    stream_mesh: StreamMeshMode,
    #[command(flatten)]
    assets: AssetArgs,
    #[command(flatten)]
    mesh: MeshOptionArgs,
    #[command(flatten)]
    content: crate::EntityContentArgs,
    #[command(flatten)]
    limits: LimitArgs,
}

pub(crate) fn run(args: RenderArgs) -> Result<(), CliError> {
    let forced = args.limits.force_limits;
    render(args).map_err(|mut error| {
        if !forced && limits::is_size_limit(&error.message) {
            error.message.push_str(
                ". This schematic exceeds a default safety limit. If you trust the file and have enough memory, retry with --force-limits.",
            );
        }
        error
    })
}

fn render(mut args: RenderArgs) -> Result<(), CliError> {
    let file = args
        .file
        .take()
        .ok_or_else(|| CliError::input("expected a .litematic file"))?;
    if let Some(size) = args.size {
        (args.width, args.height) = size;
    }
    let output_path = args.output.clone().unwrap_or_else(|| {
        PathBuf::from(file.file_name().unwrap_or_default()).with_extension("png")
    });
    #[cfg(windows)]
    placement::prefer_fast_cores();
    let preparation_timing = std::env::var_os("BLOCKSCOPE_STREAM_TIMING").is_some();
    let started = Instant::now();
    warn_forced(args.limits.force_limits);
    let background = parse_background(&args.background)?;
    let lighting = LightingProfile::parse(&args.lighting).ok_or_else(|| {
        CliError::input(format!(
            "INVALID_RENDER_OPTIONS: unknown lighting profile '{}'",
            args.lighting
        ))
    })?;
    let use_dda = args.backend == "dda";
    let backend = if use_dda {
        RenderBackend::Cpu
    } else {
        RenderBackend::parse(&args.backend).ok_or_else(|| {
            CliError::input(format!(
                "INVALID_RENDER_OPTIONS: unknown backend '{}'",
                args.backend
            ))
        })?
    };
    let precision = RenderPrecision::parse(&args.precision).ok_or_else(|| {
        CliError::input(format!(
            "INVALID_RENDER_OPTIONS: unknown precision '{}'",
            args.precision
        ))
    })?;
    let views = parse_views(&args)?;
    let view_count = views.len();
    let texture_filter = parse_texture_filter(&args.assets.texture_filter)?;

    let show_terminal = args.terminal
        || args.terminal_protocol.is_some()
        || args.terminal_width.is_some()
        || args.terminal_height.is_some();

    candidate::validate(&args, show_terminal, view_count)?;
    if use_dda {
        dda::validate_options(&args, show_terminal, view_count)?;
    }
    if let Some(rows) = args.band_rows
        && (rows == 0
            || rows > args.height
            || backend != RenderBackend::Cpu
            || show_terminal
            || args.no_file
            || view_count != 1)
    {
        return Err(CliError::input(
            "INVALID_RENDER_OPTIONS: --band-rows requires 1..=height, a single CPU or DDA view and PNG file output only",
        ));
    }
    let term_options = if show_terminal {
        // The CLI writes encoded graphics directly instead of going through
        // render_to_terminal, so enable Windows VT processing here.
        enable_windows_virtual_terminal();
        if !std::io::stdout().is_terminal() {
            ui::errln!(
                "{WARNING}warning:{WARNING:#} stdout is not a terminal; the image is emitted as raw escape sequences instead of being displayed"
            );
        }
        Some(terminal_options(&args)?)
    } else {
        None
    };
    let mut view_options: Vec<RenderOptions> = views
        .iter()
        .map(|&yaw| {
            let mut options = RenderOptions {
                local_still: true,
                width: args.width,
                height: args.height,
                yaw,
                elevation: args.elevation,
                sphere_fit: args.sphere_fit,
                background,
                lighting,
                supersample: args.supersample,
                threads: args.threads,
                texture_filter,
                backend,
                precision,
                ..Default::default()
            };
            apply_render_limits(args.limits.force_limits, &mut options);
            options
        })
        .collect();
    let single_png = !show_terminal && !args.no_file && view_count == 1;
    for options in &mut view_options {
        limits::validate(options, &mut args, single_png)?;
    }

    let progress = Progress::new(args.json || args.quiet);

    let parse_started = Instant::now();
    let parse_stage = progress.stage("Parsing scene");
    let scene = crate::runtime::load_render_scene(&file, args.limits)?;
    parse_stage.finish();
    let parse_ms = parse_started.elapsed().as_secs_f64() * 1000.0;
    if !args.json && !args.quiet {
        summary::warn_skipped_block_entities(&scene);
    }
    #[cfg(feature = "diagnostics")]
    let material_start = Instant::now();
    let materials_stage = progress.stage("Loading materials");
    let open_timing = Stage::new(preparation_timing, "material_open");
    // Version labels and scene preparation share the same OnceLock. Parse the
    // bundled catalog while the client archive is being indexed.
    let workers =
        blockscope_parallel::Workers::new(blockscope_scene::worker_count(args.threads, usize::MAX));
    let (textures, _) = workers.join(
        || textures::resolve(&mut args.assets, scene.metadata.minecraft_data_version),
        blockscope_entity::EntityCatalog::builtin,
    );
    let textures = textures?;
    let materials = crate::finish_materials(&args.assets, textures.source)?;
    let has_materials = materials.is_some();
    drop(open_timing);
    materials_stage.finish();
    #[cfg(feature = "diagnostics")]
    let materials_ms = material_start.elapsed().as_secs_f64() * 1000.;
    let mut summary = summary::Summary::loaded(&scene, started);
    if use_dda {
        return dda::run(
            &args,
            &scene,
            &view_options[0],
            parse_ms,
            summary,
            &output_path,
            (materials, textures.label),
        );
    }
    let select_timing = Stage::new(preparation_timing, "selection");
    let decision = candidate::select(&args, &scene, &mut view_options[0])?;
    drop(select_timing);
    let band_rows = decision
        .as_ref()
        .and_then(|d| d.band_rows)
        .or(args.band_rows);
    if let Some(rows) = band_rows {
        limits::check_band(&view_options[0], rows)?;
    }

    let limits = mesh_limits(args.limits.force_limits);

    let stream_mesh = args.stream_mesh != StreamMeshMode::Off;
    let preparation = ScenePreparationOptions {
        threads: args.threads,
        mesh: args.mesh.still_options(),
        content: args.content.options(),
        ..Default::default()
    };
    let mut results = Vec::with_capacity(view_count);
    let reserved = if !args.no_file && args.output.is_none() && band_rows.is_none() {
        output::reserve(&output_path, &views)?
    } else {
        Vec::new()
    };
    let mut files = reserved.iter();
    let mut write_view = |output, render_ms, options: &RenderOptions| {
        if view_count == 1 && !args.no_file && !show_terminal {
            summary.save = Some(Instant::now());
        }
        let stage = progress.stage(if args.no_file {
            "Displaying image"
        } else {
            "Writing output"
        });
        let (path, file) = if reserved.is_empty() {
            (
                view_output_path(&output_path, view_count, options.yaw),
                None,
            )
        } else {
            let (path, file) = files.next().expect("one reserved output per view");
            (path.clone(), Some(file.as_file()))
        };
        let result = write_view_output(
            output,
            options,
            path,
            file,
            render_ms,
            &args,
            term_options.as_ref(),
        );
        stage.finish();
        result
    };
    let (mut report, mesh_ms_total) = if stream_mesh {
        let prepare_started = Instant::now();
        let stage = progress.stage("Preparing mesh stream");
        let mut phase_timing = None;
        let prepared = prepare_scene_stream_with_phases(
            &scene,
            materials.as_ref(),
            &limits,
            preparation,
            |phase| {
                drop(phase_timing.take());
                phase_timing = Some(Stage::new(preparation_timing, phase));
            },
        )
        .map_err(|error| CliError::input(error.to_string()));
        drop(phase_timing);
        stage.finish();
        let mut prepared = prepared?;
        for options in &mut view_options {
            options.render_bounds = Some(prepared.render_bounds);
        }
        let backend_timing = Stage::new(preparation_timing, "backend_selection");
        let backend = crate::runtime::stream_backend(
            &scene,
            &prepared,
            &view_options[0],
            view_count,
            &limits,
            preparation.mesh,
        )?;
        drop(backend_timing);
        if band_rows.is_none()
            && limits::large(&view_options[0])
            && !crate::can_pull(&prepared, backend)
        {
            return Err(limits::buffer_limit("This streaming mode"));
        }
        if view_count > 1 && backend == RenderBackend::Cpu && band_rows.is_none() {
            prepared.prepare_views();
        }
        let mut mesh_ms = prepare_started.elapsed().as_secs_f64() * 1000.;
        summary.draw = Instant::now();
        let mut last_image = None;

        if let Some(rows) = band_rows {
            let options = &view_options[0];
            let init_timing = Stage::new(preparation_timing, "renderer_init");
            let mut renderer = BandRenderer::new(&scene, options, Some(&prepared.textures), rows)?;
            drop(init_timing);
            let start = Instant::now();
            let (build_ms, _) =
                crate::render_stream_pages(&prepared, None, |pages| renderer.render_pages(pages))?;
            mesh_ms += build_ms;
            results.push(band::write(
                renderer,
                options,
                rows,
                &output_path,
                args.output.is_some(),
                start,
                build_ms,
            )?);
        } else {
            for (index, options) in view_options.iter().enumerate() {
                let bar = progress.bar("Building and rendering mesh");
                if view_count > 1 {
                    bar.message(format!("View {}/{view_count}: meshing", index + 1));
                }
                let update = |done, total| bar.update(done, total);
                let result = crate::stream_view(
                    &scene,
                    &prepared,
                    options,
                    backend,
                    Some(&update),
                    preparation_timing,
                );
                bar.finish();
                let (output, build_ms, render_ms, _) = result?;
                mesh_ms += build_ms;
                if index + 1 == view_count && options.threads != 1 && !args.no_file {
                    last_image = Some((output, render_ms, options));
                } else {
                    results.push(write_view(output, render_ms, options)?);
                }
            }
        }
        if let Some((image, render_ms, options)) = last_image {
            // The final output owns its pixels. Release the scene and caches
            // during encoding and propagate the write result before reporting.
            let report = {
                let finished = prepared;
                finished.report
            };
            let result = std::thread::scope(|scope| {
                if cfg!(windows) {
                    // Only the Windows main thread has the fast-core hint.
                    scope.spawn(move || drop((scene, materials)));
                    write_view(image, render_ms, options)
                } else {
                    let writer = scope.spawn(|| write_view(image, render_ms, options));
                    drop((scene, materials));
                    writer.join().expect("PNG writer panicked")
                }
            })?;
            results.push(result);
            (report, mesh_ms)
        } else {
            (prepared.report, mesh_ms)
        }
    } else {
        let bar = progress.bar("Building mesh");
        let update = |done, total| bar.update(done, total);
        let scene_timing = Stage::new(preparation_timing, "scene_prepare");
        let prepared = crate::prepare_scene_with_progress(
            scene,
            materials.as_ref(),
            &limits,
            preparation,
            Some(&update),
        );
        drop(scene_timing);
        bar.finish();
        let prepared = prepared?;
        for options in &mut view_options {
            options.render_bounds = prepared.render_bounds;
        }
        summary.draw = Instant::now();
        if let Some(rows) = band_rows {
            let options = &view_options[0];
            let init_timing = Stage::new(preparation_timing, "renderer_init");
            let mut renderer =
                BandRenderer::new(&prepared.scene, options, prepared.textures.as_ref(), rows)?;
            drop(init_timing);
            let start = Instant::now();
            renderer.render_pages(&prepared.mesh.pages)?;
            results.push(band::write(
                renderer,
                options,
                rows,
                &output_path,
                args.output.is_some(),
                start,
                0.,
            )?);
        } else {
            let options = crate::resolve_view_backends(
                &prepared.scene,
                &prepared.mesh,
                prepared.textures.as_ref(),
                &view_options,
            );
            let single_tile_progress = view_count == 1
                && options[0].backend == RenderBackend::Cpu
                && !blockscope_render::will_stream(&prepared.mesh, &options[0]);
            let tile_bar = single_tile_progress.then(|| progress.bar("Rendering"));
            let tile_update = |done, total| {
                if let Some(bar) = &tile_bar {
                    bar.update(done, total);
                }
            };
            let tile_progress: Option<&(dyn Fn(u64, u64) + Sync)> =
                single_tile_progress.then_some(&tile_update);
            let render_stage = (!single_tile_progress).then(|| progress.stage("Rendering"));
            let result = crate::render_views_with(
                &prepared.scene,
                &prepared.mesh,
                prepared.textures.as_ref(),
                &options,
                args.threads,
                tile_progress,
                |output, render_ms, options| {
                    results.push(write_view(output, render_ms, options)?);
                    if let Some(stage) = &render_stage {
                        stage.message(format!("Rendering view {}/{view_count}", results.len()));
                    }
                    Ok(())
                },
            );
            if let Some(bar) = tile_bar {
                bar.finish();
            }
            if let Some(stage) = render_stage {
                stage.finish();
            }
            result?;
        }
        (prepared.report, prepared.mesh_ms)
    };

    for (_, file) in reserved {
        file.keep()
            .map_err(|e| CliError::input(format!("IO_ERROR: {e}")))?;
    }
    crate::note_ignored_block_entity_nbt(&mut report, args.limits.ignore_block_entity_nbt);
    let finished = Instant::now();
    let total_ms = (finished - started).as_secs_f64() * 1000.0;
    if let Some(decision) = decision {
        decision.report(results[0].statistics.backend_used, stream_mesh);
    }
    #[cfg(feature = "diagnostics")]
    if std::env::var_os("BLOCKSCOPE_COMPARE").is_some() {
        let mem = blockscope_render::probe_process_memory();
        eprintln!(
            "comparison {}",
            serde_json::json!({"peakBytes":mem.peak_bytes,"source":mem.source,"parseMs":parse_ms,"materialsOpenMs":materials_ms,"prepareMs":mesh_ms_total,"renderMs":results[0].render_ms,"pngMs":results[0].png_ms,"commitMs":total_ms})
        );
    }

    if args.json {
        if results.len() == 1 {
            let mut value =
                serde_json::to_value(&results[0].statistics).map_err(CliError::internal)?;
            if !args.no_file {
                value["output"] = results[0].path.display().to_string().into();
            }
            value["renderReport"] =
                crate::render_report_json(&report, results[0].statistics.backend_used.as_str())?;
            let json = serde_json::to_string_pretty(&value).map_err(CliError::internal)?;
            println!("{json}");
        } else {
            let entries: Vec<_> = results
                .iter()
                .map(|view| {
                    Ok(serde_json::json!({
                        "output": view.path.display().to_string(),
                        "statistics": &view.statistics,
                        "renderReport": crate::render_report_json(&report, view.statistics.backend_used.as_str())?,
                    }))
                })
                .collect::<Result<Vec<_>, CliError>>()?;
            let json = serde_json::to_string_pretty(&entries).map_err(CliError::internal)?;
            println!("{json}");
        }
    } else {
        summary::warnings(&report, args.verbose)?;
        if !args.verbose {
            summary.print(
                &args,
                results.iter().map(|v| v.path.as_path()),
                term_options.as_ref(),
                &textures.label,
                finished,
            );
        } else {
            ui::outln!("textures: {}", textures.label);
            for (index, view) in results.iter().enumerate() {
                if results.len() > 1 {
                    ui::outln!("\n{HEADER}view {}/{}{HEADER:#}", index + 1, results.len());
                }
                if args.no_file {
                    if let Some(opts) = &term_options {
                        ui::outln!(
                            "{MUTED}output:{MUTED:#} terminal ({})",
                            opts.protocol.name()
                        );
                    }
                } else {
                    ui::outln!(
                        "{MUTED}output:{MUTED:#} {ACCENT}{}{ACCENT:#}",
                        view.path.display()
                    );
                }
                ui::outln!("{MUTED}size:{MUTED:#} {}x{}", view.width, view.height);
                ui::outln!(
                    "{MUTED}yaw:{MUTED:#} {}, {MUTED}elevation:{MUTED:#} {}",
                    view.yaw,
                    view.elevation
                );
                ui::outln!("{MUTED}lighting:{MUTED:#} {}", view.lighting.as_str());
                ui::outln!("{MUTED}background:{MUTED:#} {}", view.background.as_str());
                ui::outln!(
                    "{MUTED}supersample:{MUTED:#} {} {MUTED}(internal {}x{}){MUTED:#}",
                    view.statistics.supersample,
                    view.statistics.internal_width,
                    view.statistics.internal_height
                );
                print_render_stats(&view.statistics);
                if args.no_file {
                    ui::outln!("{MUTED}render:{MUTED:#} {:.1} ms", view.render_ms);
                } else {
                    ui::outln!(
                        "{MUTED}render:{MUTED:#} {:.1} ms, {MUTED}png:{MUTED:#} {:.1} ms",
                        view.render_ms,
                        view.png_ms
                    );
                }
            }
            ui::outln!(
                "{MUTED}timings:{MUTED:#} parse {parse_ms:.1} ms, mesh {mesh_ms_total:.1} ms, total {total_ms:.1} ms"
            );
            if has_materials {
                let diagnostics = &report.resources.materials;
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
        // Emit graphics last so no further text can scroll the image away.
        for view in &results {
            if let Some(bytes) = &view.terminal {
                let mut stdout = std::io::stdout().lock();
                stdout
                    .write_all(bytes)
                    .and_then(|()| stdout.flush())
                    .map_err(|error| CliError::input(format!("IO_ERROR: stdout: {error}")))?;
            }
        }
    }

    Ok(())
}

fn parse_views(args: &RenderArgs) -> Result<Vec<f32>, CliError> {
    let Some(value) = &args.views else {
        return Ok(vec![args.yaw]);
    };

    let views: Vec<f32> = value
        .split(',')
        .map(|part| {
            part.trim().parse::<f32>().map_err(|_| {
                CliError::input(format!(
                    "INVALID_RENDER_OPTIONS: invalid view angle '{}'",
                    part.trim()
                ))
            })
        })
        .collect::<Result<_, _>>()?;

    if views.is_empty() {
        return Err(CliError::input(
            "INVALID_RENDER_OPTIONS: views must not be empty",
        ));
    }
    if views.len() > crate::MAX_VIEWS {
        return Err(CliError::input(format!(
            "INVALID_RENDER_OPTIONS: views must contain at most {} angles",
            crate::MAX_VIEWS
        )));
    }
    if views.iter().any(|view| !view.is_finite()) {
        return Err(CliError::input(
            "INVALID_RENDER_OPTIONS: view angles must be finite",
        ));
    }

    crate::view_angles::validate_unique(&views)?;
    Ok(views)
}
