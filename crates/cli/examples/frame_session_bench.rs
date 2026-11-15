//! Diagnostic: compare per-frame full GPU renders with one resident frame session.
//!
//! ```text
//! cargo run --release -p blockscope-cli --features gpu --example frame_session_bench -- \
//!   fixtures/private/000002.litematic [width] [height] [frames]
//! ```

#[cfg(feature = "gpu")]
fn main() -> Result<(), String> {
    use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
    use blockscope_mesh::{ColorBlockCatalog, MeshLimits, build_mesh_parallel};
    use blockscope_render::{
        GpuFrameSession, GpuStageTimings, RenderBackend, RenderOptions, render_mesh,
    };
    use std::hint::black_box;
    use std::time::Instant;

    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or_else(|| {
        "usage: frame_session_bench <file.litematic> [width] [height] [frames]".to_string()
    })?;
    let parse_arg = |value: Option<String>, name: &str, default: u32| -> Result<u32, String> {
        match value {
            Some(value) => value.parse().map_err(|error| format!("{name}: {error}")),
            None => Ok(default),
        }
    };
    let width = parse_arg(args.next(), "width", 256)?;
    let height = parse_arg(args.next(), "height", 256)?;
    let frame_count = parse_arg(args.next(), "frames", 12)?;
    if width == 0 || height == 0 || frame_count == 0 {
        return Err("width, height, and frames must be positive".to_string());
    }
    let input = std::fs::read(&path).map_err(|error| format!("{path}: {error}"))?;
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
    let catalog = ColorBlockCatalog::new().map_err(|error| error.to_string())?;
    let states = scene
        .regions
        .iter()
        .flat_map(|region| region.palette.iter().cloned());
    let snapshot = catalog.snapshot(states);
    let mesh = build_mesh_parallel(&scene, &snapshot, &mesh_limits, 12)
        .map_err(|error| error.to_string())?;
    eprintln!(
        "mesh: {} pages, {} quads",
        mesh.statistics.pages, mesh.statistics.quads
    );

    let base = RenderOptions {
        width,
        height,
        supersample: 1,
        threads: 12,
        sphere_fit: true,
        backend: RenderBackend::Gpu,
        ..Default::default()
    };
    let frames: Vec<RenderOptions> = (0..frame_count)
        .map(|index| RenderOptions {
            yaw: 45.0 + index as f32 * (360.0 / frame_count as f32),
            ..base.clone()
        })
        .collect();

    // A couple of full renders establish the non-resident comparison without
    // spending the whole run re-uploading the mesh.
    let per_frame_started = Instant::now();
    for frame in frames.iter().take(2) {
        let output = render_mesh(&scene, &mesh, frame).map_err(|error| error.to_string())?;
        black_box(output);
    }
    let per_frame = per_frame_started.elapsed().as_secs_f64() * 1000.0 / 2.0;

    let mut session =
        GpuFrameSession::new(&scene, &mesh, &frames[0], None).map_err(|error| error.to_string())?;
    let mut stages = GpuStageTimings::default();
    let mut session_ms = 0.0;
    for frame in &frames {
        let frame_started = Instant::now();
        let output = session
            .render_frame(frame)
            .map_err(|error| error.to_string())?;
        session_ms += frame_started.elapsed().as_secs_f64() * 1000.0;
        stages.setup_us += output.statistics.gpu.setup_us;
        stages.project_us += output.statistics.gpu.project_us;
        stages.draw_us += output.statistics.gpu.draw_us;
        stages.translucent_us += output.statistics.gpu.translucent_us;
        stages.readback_us += output.statistics.gpu.readback_us;
        stages.resolve_us += output.statistics.gpu.resolve_us;
        black_box(output);
    }
    let resident = session.resident_bytes();
    let count = frames.len() as f64;

    let no_readback_started = Instant::now();
    let mut no_readback_stages = GpuStageTimings::default();
    for frame in &frames {
        let statistics = session
            .render_frame_no_readback(frame)
            .map_err(|error| error.to_string())?;
        no_readback_stages.project_us += statistics.gpu.project_us;
        no_readback_stages.draw_us += statistics.gpu.draw_us;
        no_readback_stages.translucent_us += statistics.gpu.translucent_us;
    }
    session.wait_for_gpu().map_err(|error| error.to_string())?;
    let no_readback_ms = no_readback_started.elapsed().as_secs_f64() * 1000.0;

    println!(
        "frames={} per_frame_ms={per_frame:.1} session_ms={session_ms:.1} speedup={:.2}x resident_mb={:.1} avg_project_ms={:.1} avg_draw_ms={:.1} avg_translucent_ms={:.1} avg_readback_ms={:.1} avg_resolve_ms={:.1}",
        frames.len(),
        per_frame / session_ms,
        resident as f64 / (1024.0 * 1024.0),
        stages.project_us as f64 / count / 1000.0,
        stages.draw_us as f64 / count / 1000.0,
        stages.translucent_us as f64 / count / 1000.0,
        stages.readback_us as f64 / count / 1000.0,
        stages.resolve_us as f64 / count / 1000.0,
    );
    println!(
        "no_readback frames={} total_ms={no_readback_ms:.1} per_frame_ms={:.1} fps={:.1} avg_project_ms={:.1} avg_draw_ms={:.1} avg_translucent_ms={:.1}",
        frames.len(),
        no_readback_ms / count,
        count * 1000.0 / no_readback_ms,
        no_readback_stages.project_us as f64 / count / 1000.0,
        no_readback_stages.draw_us as f64 / count / 1000.0,
        no_readback_stages.translucent_us as f64 / count / 1000.0,
    );
    drop(session);

    let mut interactive = GpuFrameSession::new_interactive(&scene, &mesh, &frames[0], None)
        .map_err(|error| error.to_string())?;
    let interactive_started = Instant::now();
    let mut visible_quads = 0u64;
    let mut drawn_regions = 0u64;
    let mut total_regions = 0u64;
    for frame in &frames {
        let statistics = interactive
            .render_frame_no_readback(frame)
            .map_err(|error| error.to_string())?;
        visible_quads += statistics.visible_quads;
        drawn_regions += statistics.drawn_regions;
        total_regions = total_regions.max(statistics.total_regions);
    }
    interactive
        .wait_for_gpu()
        .map_err(|error| error.to_string())?;
    let interactive_ms = interactive_started.elapsed().as_secs_f64() * 1000.0;
    println!(
        "interactive frames={} total_ms={interactive_ms:.1} per_frame_ms={:.1} fps={:.1} avg_visible_quads={:.0} total_regions={total_regions} avg_drawn_regions={:.1}",
        frames.len(),
        interactive_ms / count,
        count * 1000.0 / interactive_ms,
        visible_quads as f64 / count,
        drawn_regions as f64 / count,
    );
    drop(interactive);

    let mut zoom_options = frames[0].clone();
    zoom_options.camera_zoom = Some(4.0);
    let mut zoomed = GpuFrameSession::new_interactive(&scene, &mesh, &zoom_options, None)
        .map_err(|error| error.to_string())?;
    let zoom_started = Instant::now();
    let zoom_statistics = zoomed
        .render_frame_no_readback(&zoom_options)
        .map_err(|error| error.to_string())?;
    zoomed.wait_for_gpu().map_err(|error| error.to_string())?;
    let zoom_ms = zoom_started.elapsed().as_secs_f64() * 1000.0;
    println!(
        "zoom4 per_frame_ms={zoom_ms:.1} visible_quads={} total_regions={} drawn_regions={}",
        zoom_statistics.visible_quads, zoom_statistics.total_regions, zoom_statistics.drawn_regions,
    );
    drop(zoomed);

    let mut wboit = GpuFrameSession::new_interactive_wboit(&scene, &mesh, &frames[0], None)
        .map_err(|error| error.to_string())?;
    let wboit_started = Instant::now();
    for frame in &frames {
        wboit
            .render_frame_no_readback(frame)
            .map_err(|error| error.to_string())?;
    }
    wboit.wait_for_gpu().map_err(|error| error.to_string())?;
    let wboit_ms = wboit_started.elapsed().as_secs_f64() * 1000.0;
    println!(
        "wboit frames={} total_ms={wboit_ms:.1} per_frame_ms={:.1} fps={:.1}",
        frames.len(),
        wboit_ms / count,
        count * 1000.0 / wboit_ms,
    );
    Ok(())
}

#[cfg(not(feature = "gpu"))]
fn main() {
    eprintln!("build with --features gpu");
}
