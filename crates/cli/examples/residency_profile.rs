//! Complete-frame residency benchmark with optional synchronous GPU profiling.
//! Arguments: <litematic> <jar> [samples=60] [timing=0] [budget_mib=max] [png].

#[cfg(feature = "gpu")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
    use blockscope_material::{AssetSource, MaterialSet};
    use blockscope_mesh::{MeshBuildOptions, MeshLimits, PageMesher};
    use blockscope_render::{PageResidencySession, RenderOptions, write_png};
    use std::time::{Duration, Instant};

    let args: Vec<_> = std::env::args().collect();
    if args.len() < 3 {
        return Err(
            "usage: residency_profile <litematic> <jar> [samples] [timing] [budget_mib] [png]"
                .into(),
        );
    }
    let samples = args
        .get(3)
        .map(|v| v.parse::<usize>())
        .transpose()?
        .unwrap_or(60);
    if samples == 0 {
        return Err("samples must be positive".into());
    }
    let timing = args.get(4).is_some_and(|v| v == "1");
    let budget = args
        .get(5)
        .map(|v| v.parse::<u64>())
        .transpose()?
        .map_or(u64::MAX, |v| v.saturating_mul(1 << 20));
    let input = std::fs::read(&args[1])?;
    let scene = LitematicFile::parse_bytes(
        &input,
        &DecodeLimits {
            max_input_bytes: 1 << 36,
            max_decompressed_bytes: 1 << 36,
            max_total_bytes: 1 << 36,
            ignore_block_entity_nbt: true,
            ..Default::default()
        },
        &LitematicLimits {
            max_volume_per_region: 1 << 36,
            max_total_volume: 1 << 36,
            max_regions: 4096,
            ..Default::default()
        },
    )?
    .into_scene()?;
    let mut source = AssetSource::new();
    source.add_jar(std::path::Path::new(&args[2]))?;
    let materials = MaterialSet::open(source)?;
    let snapshot = materials.snapshot(scene.regions.iter().flat_map(|r| r.palette.iter().cloned()));
    let mesher = PageMesher::new(
        &scene,
        &snapshot,
        &MeshLimits {
            max_pages: usize::MAX,
            max_quads: usize::MAX,
            max_vertices: usize::MAX,
        },
        MeshBuildOptions::default(),
    )?;
    let mut options = RenderOptions {
        width: 1280,
        height: 720,
        supersample: 1,
        sphere_fit: true,
        camera_zoom: std::env::var("BLOCKSCOPE_PROFILE_ZOOM")
            .ok()
            .map(|value| value.parse())
            .transpose()?,
        ..Default::default()
    };
    let mut session = PageResidencySession::new(
        mesher,
        &scene,
        &options,
        Some(snapshot.textures()),
        16_384,
        budget,
        32,
    )?;
    session.set_draw_bundles_enabled(std::env::var_os("BLOCKSCOPE_DIRECT_DRAWS").is_none());
    session.set_direct_geometry_upload_enabled(
        std::env::var_os("BLOCKSCOPE_BUFFERED_UPLOADS").is_none(),
    );
    session.enable_ram_geometry(16 << 30)?;
    let prepared = Instant::now();
    while !session.prepare_ram_geometry(Duration::from_secs(1))? {}
    eprintln!("prepared in {:.3}s", prepared.elapsed().as_secs_f64());
    // Replacement may continue forever in an oversized scene. Finish initial
    // cache growth, rather than waiting for the cumulative upload count to stop.
    let mut high_water = 0;
    let mut stable = 0;
    for _ in 0..1000 {
        let stats = session.render_frame_no_readback(&options)?;
        session.wait_for_gpu()?;
        if stats.resident_pages > high_water {
            high_water = stats.resident_pages;
            stable = 0;
        } else {
            stable += 1;
        }
        if stable == 5 {
            break;
        }
    }
    if stable < 5 {
        return Err("GPU cache did not settle within 1000 frames".into());
    }
    session.set_gpu_timing_enabled(timing);
    let upload_diagnostics = std::env::var_os("BLOCKSCOPE_RESIDENCY_UPLOADS").is_some();
    session.set_upload_diagnostics_enabled(upload_diagnostics);
    let mut upload_rows = Vec::with_capacity(samples);
    let mut rows = Vec::with_capacity(samples);
    let mut segment_rows: Vec<[u64; 12]> = Vec::with_capacity(samples);
    let mut last = Default::default();
    let sweep = std::env::var_os("BLOCKSCOPE_PROFILE_SWEEP").is_some();
    let elevations = [10.0f32, 30.0, 60.0];
    for step in 0..samples + 5 {
        let index = step.saturating_sub(5);
        if sweep {
            options.yaw = (index % 12) as f32 * 30.0;
            options.elevation = elevations[(index / 12) % 3];
            if step >= 5 {
                eprintln!(
                    "camera index={index} yaw={} elevation={}",
                    options.yaw, options.elevation
                );
            }
        } else {
            options.yaw = 45.0 + (index % 24) as f32 * 2.0;
        }
        let start = Instant::now();
        let stats = session.render_frame_no_readback(&options)?;
        let submit_us = start.elapsed().as_micros() as u64;
        session.wait_for_gpu()?;
        let frame_us = start.elapsed().as_micros() as u64;
        if stats.missing_pages != 0 {
            return Err(format!("incomplete frame: {} missing pages", stats.missing_pages).into());
        }
        if step >= 5 {
            if upload_diagnostics {
                let diagnostics = session.residency_upload_diagnostics();
                upload_rows.push(serde_json::json!({
                    "index": index,
                    "yaw": options.yaw,
                    "opaqueStreamCompactBytes": diagnostics.opaque_stream.compact_bytes,
                    "opaqueStreamFallbackBytes": diagnostics.opaque_stream.fallback_bytes,
                    "translucentStreamCompactBytes": diagnostics.translucent_stream.compact_bytes,
                    "translucentStreamFallbackBytes": diagnostics.translucent_stream.fallback_bytes,
                    "opaqueCacheCompactBytes": diagnostics.opaque_cache.compact_bytes,
                    "opaqueCacheFallbackBytes": diagnostics.opaque_cache.fallback_bytes,
                    "translucentCacheCompactBytes": diagnostics.translucent_cache.compact_bytes,
                    "translucentCacheFallbackBytes": diagnostics.translucent_cache.fallback_bytes,
                    "streamBytes": diagnostics.opaque_stream.vertex_bytes + diagnostics.translucent_stream.vertex_bytes,
                    "cacheBytes": diagnostics.opaque_cache.vertex_bytes + diagnostics.translucent_cache.vertex_bytes,
                    "originBytes": diagnostics.origin_bytes,
                    "hostBytes": diagnostics.host_bytes,
                    "repeatedStreamBytes": diagnostics.repeated_stream_bytes,
                    "reloadBytes": diagnostics.reload_bytes,
                    "reloads": diagnostics.reloads,
                    "reloadIntervalFrames": diagnostics.reload_interval_frames,
                    "legacyUploadBytes": stats.streamed_geometry_bytes + stats.cache_upload_bytes,
                }));
            }
            rows.push([
                frame_us,
                submit_us,
                stats.gpu.draw_us,
                stats.gpu.upload_us,
                stats.gpu.translucent_us,
                stats.gpu.project_us,
                stats.gpu.gpu_opaque_us,
                stats.gpu.gpu_translucent_us,
                stats.gpu.gpu_frame_us,
                stats.streamed_geometry_bytes + stats.cache_upload_bytes,
                stats.residency_select_us,
                stats.residency_upload_us,
            ]);
            // Read outside the measured frame: the resolve is already landed.
            segment_rows.push(match session.read_stream_segments() {
                Some(segments) => [
                    segments.opaque.samples,
                    segments.opaque.bytes,
                    segments.opaque.cpu_staging_us,
                    segments.opaque.cpu_encode_us,
                    segments.opaque.gpu_staging_plus_copy_us,
                    segments.opaque.gpu_draw_us,
                    segments.translucent.samples,
                    segments.translucent.bytes,
                    segments.translucent.cpu_staging_us,
                    segments.translucent.cpu_encode_us,
                    segments.translucent.gpu_staging_plus_copy_us,
                    segments.translucent.gpu_draw_us,
                ],
                None => [0; 12],
            });
        }
        last = stats;
    }
    if let Some(path) = args.get(6) {
        let frame = session.readback_frame()?;
        let mut png = Vec::new();
        write_png(&frame, &mut png)?;
        std::fs::write(path, png)?;
    }
    let fields = [
        "frameUs",
        "submitUs",
        "residentOpaqueUs",
        "overflowOpaqueUs",
        "translucentUs",
        "drawListUs",
        "gpuOpaqueUs",
        "gpuTranslucentUs",
        "gpuFrameUs",
        "uploadBytes",
        "selectionUs",
        "cacheUploadUs",
    ];
    let mut report = serde_json::json!({
        "scene": args[1], "samples": samples, "gpuTimeSource": last.gpu.gpu_time_source,
        "uploadDiagnostics": upload_rows,
        "budgetBytes": session.effective_budget_bytes(), "ramBytes": last.ram_geometry_bytes,
        "resident": last.resident_pages, "wanted": last.total_regions,
        "missing": last.missing_pages, "quads": last.visible_quads,
    });
    for (index, field) in fields.iter().enumerate() {
        let mut values: Vec<_> = rows.iter().map(|row| row[index]).collect();
        values.sort_unstable();
        report[field] = serde_json::json!({
            "p50": values[samples / 2], "p95": values[(samples * 95 / 100).min(samples - 1)],
        });
    }
    let segment_fields = [
        "opaqueSamples",
        "opaqueBytes",
        "opaqueCpuStagingUs",
        "opaqueCpuEncodeUs",
        "opaqueGpuStagingPlusCopyUs",
        "opaqueGpuDrawUs",
        "translucentSamples",
        "translucentBytes",
        "translucentCpuStagingUs",
        "translucentCpuEncodeUs",
        "translucentGpuStagingPlusCopyUs",
        "translucentGpuDrawUs",
    ];
    for (index, field) in segment_fields.iter().enumerate() {
        let mut values: Vec<_> = segment_rows.iter().map(|row| row[index]).collect();
        values.sort_unstable();
        let count = values.len();
        report[field] = serde_json::json!({
            "p50": values[count / 2], "p95": values[(count * 95 / 100).min(count - 1)],
        });
    }
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

#[cfg(not(feature = "gpu"))]
fn main() {
    eprintln!("residency_profile requires --features gpu");
}
