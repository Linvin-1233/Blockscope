//! Diagnostic: bounded page residency with a real material snapshot.
//!
//! ```text
//! cargo run --release -p blockscope-cli --features gpu \
//!   --example page_residency_bench -- \
//!   fixtures/private/000002.litematic fixtures/private/texture/26.2-Fabric.jar \
//!   128 128 4 512 400
//! ```

// The JSON report has grown past the macro's default recursion budget.
#![recursion_limit = "512"]

#[cfg(feature = "gpu")]
fn main() -> Result<(), String> {
    use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
    use blockscope_material::{AssetSource, MaterialSet};
    use blockscope_mesh::{MeshBuildOptions, MeshLimits, PageMesher};
    use blockscope_render::{
        PageResidencySession, RenderBackend, RenderOptions, RenderStatistics, write_png,
    };
    use std::time::Instant;

    const USAGE: &str = "usage: page_residency_bench <file> <jar> <width> <height> <zoom> <budget_mb> <max_frames> [host_cache_mb]";

    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or_else(|| USAGE.to_string())?;
    let jar = args.next().ok_or_else(|| USAGE.to_string())?;
    let width: u32 = args
        .next()
        .ok_or_else(|| USAGE.to_string())?
        .parse()
        .map_err(|error| format!("width: {error}"))?;
    let height: u32 = args
        .next()
        .ok_or_else(|| USAGE.to_string())?
        .parse()
        .map_err(|error| format!("height: {error}"))?;
    let zoom: f64 = args
        .next()
        .ok_or_else(|| USAGE.to_string())?
        .parse()
        .map_err(|error| format!("zoom: {error}"))?;
    let budget_mb: u64 = args
        .next()
        .ok_or_else(|| USAGE.to_string())?
        .parse()
        .map_err(|error| format!("budget: {error}"))?;
    let max_frames: u32 = args
        .next()
        .ok_or_else(|| USAGE.to_string())?
        .parse()
        .map_err(|error| format!("frames: {error}"))?;
    // Optional host cache budget in MB. Without it the session's rule
    // applies to the detected RAM: ten percent, clamped.
    let host_cache_mb: Option<u64> = args
        .next()
        .map(|value| {
            value
                .parse()
                .map_err(|error| format!("host_cache_mb: {error}"))
        })
        .transpose()?;
    let host_cache_bytes = host_cache_mb.map_or_else(
        || blockscope_render::host_cache_budget(total_ram_bytes()),
        |mb| mb.saturating_mul(1024 * 1024),
    );

    let boot = Instant::now();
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

    let mut source = AssetSource::new();
    source
        .add_jar(std::path::Path::new(&jar))
        .map_err(|error| error.to_string())?;
    let materials = MaterialSet::open(source).map_err(|error| error.to_string())?;
    let states = scene
        .regions
        .iter()
        .flat_map(|region| region.palette.iter().cloned());
    let materials_ms = boot.elapsed().as_secs_f64() * 1000.0;
    let snapshot = materials.snapshot(states);

    let limits = MeshLimits {
        max_pages: usize::MAX,
        max_quads: usize::MAX,
        max_vertices: usize::MAX,
    };
    let mesher = PageMesher::new(&scene, &snapshot, &limits, MeshBuildOptions::default())
        .map_err(|error| error.to_string())?;
    let options = RenderOptions {
        width,
        height,
        supersample: 1,
        threads: 12,
        sphere_fit: true,
        camera_zoom: Some(zoom),
        backend: RenderBackend::Gpu,
        ..Default::default()
    };
    let max_pages = 16_384;
    let max_bytes = budget_mb.saturating_mul(1024 * 1024);
    let ram_budget = std::env::var("BLOCKSCOPE_RAM_GEOMETRY_MB")
        .ok()
        .map(|v| v.parse::<u64>().map_err(|e| e.to_string()))
        .transpose()?;
    let mesher_ms = boot.elapsed().as_secs_f64() * 1000.0;
    let mut session = PageResidencySession::new(
        mesher,
        &scene,
        &options,
        Some(snapshot.textures()),
        max_pages,
        max_bytes,
        if ram_budget.is_some() { usize::MAX } else { 32 },
    )
    .map_err(|error| error.to_string())?
    .with_host_cache_bytes(host_cache_bytes);

    if let Some(mb) = ram_budget {
        session
            .enable_ram_geometry(mb.saturating_mul(1 << 20))
            .map_err(|e| e.to_string())?;
        let start = Instant::now();
        while !session
            .prepare_ram_geometry(std::time::Duration::from_secs(1))
            .map_err(|e| e.to_string())?
        {}
        let build_ms = start.elapsed().as_secs_f64() * 1000.0;
        let mut camera = options.clone();
        let mut times = Vec::new();
        let mut traffic = Vec::new();
        let mut last = RenderStatistics::default();
        for step in 0..=max_frames.max(1) {
            camera.yaw = (options.yaw + step as f32 * 3.0) % 360.0;
            let t = Instant::now();
            let frame = session.render_frame(&camera).map_err(|e| e.to_string())?;
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            last = frame.statistics.clone();
            if last.missing_pages != 0 || last.residency_mesh_us != 0 {
                return Err(format!("incomplete RAM frame at {} degrees", camera.yaw));
            }
            if step != 0 {
                times.push(ms);
                traffic.push(last.streamed_geometry_bytes + last.cache_upload_bytes);
            }
            if step == 0 || step == max_frames.max(1) {
                let mut png = Vec::new();
                write_png(&frame, &mut png).map_err(|e| e.to_string())?;
                std::fs::write(format!("ram-orbit-{step}.png"), png).map_err(|e| e.to_string())?;
            }
        }
        times.sort_by(f64::total_cmp);
        traffic.sort_unstable();
        println!(
            "{}",
            serde_json::json!({
                "meshBuildMs": build_ms,
                "ramPages": last.ram_geometry_pages,
                "ramBytes": last.ram_geometry_bytes,
                "cacheBudgetBytes": session.effective_budget_bytes(),
                "residentPages": last.resident_pages,
                "desiredPages": last.total_regions,
                "missingPages": last.missing_pages,
                "orbitFrames": times.len(),
                "p50Ms": times[times.len()/2],
                "p95Ms": times[(times.len()*95).div_ceil(100)-1],
                "uploadBytesP50": traffic[traffic.len()/2],
            })
        );
        return Ok(());
    }

    // Diagnostic: how many pages the occlusion graph sees as walls. A page
    // whose six faces are all 256 opaque full cubes is one the search
    // cannot cross; a material catalog has few of them.
    let session_ms = boot.elapsed().as_secs_f64() * 1000.0;
    let (occupied_pages, solid_pages) = session.occlusion_walls();
    let host_cache_budget_bytes = session.host_cache_budget_bytes();

    let started = Instant::now();
    let mut statistics = None;
    let mut last_missing = u64::MAX;
    let mut stalled = 0;
    let mut frames = 0u32;
    // Load until every page is resident or the budget is full and the
    // missing count stops moving. `BLOCKSCOPE_RESIDENCY_TRACE=1` prints
    // one line per load frame so an out-of-memory failure can be placed
    // against the resident bytes at that point.
    let trace = std::env::var_os("BLOCKSCOPE_RESIDENCY_TRACE").is_some();
    for _ in 0..max_frames {
        let frame = session
            .render_frame_no_readback(&options)
            .map_err(|error| error.to_string())?;
        frames += 1;
        if trace {
            eprintln!(
                "load frame {} at {:.1}s: resident={} arenaMB={} arenaGrowths={} chargedMB={} missing={} selectMs={:.2} meshMs={:.0} uploadMs={:.0} recomputes={}",
                frames,
                boot.elapsed().as_secs_f64(),
                frame.resident_pages,
                session.arena_bytes() / (1024 * 1024),
                session.arena_growths(),
                session.resident_bytes() / (1024 * 1024),
                frame.missing_pages,
                frame.residency_select_us as f64 / 1000.0,
                frame.residency_mesh_us as f64 / 1000.0,
                frame.residency_upload_us as f64 / 1000.0,
                frame.selection_recomputes,
            );
        }
        if frame.missing_pages >= last_missing {
            stalled += 1;
        } else {
            stalled = 0;
        }
        last_missing = frame.missing_pages;
        let done = frame.missing_pages == 0;
        statistics = Some(frame);
        if done || stalled >= 2 {
            break;
        }
    }
    session.wait_for_gpu().map_err(|error| error.to_string())?;
    let load_ms = started.elapsed().as_secs_f64() * 1000.0;
    let all_resident = statistics
        .as_ref()
        .is_some_and(|frame| frame.missing_pages == 0);

    // Steady state: the load has settled (all resident, or budget-bound).
    // Each frame is submit plus a GPU wait so the number is the real frame
    // time, not just the CPU encode.
    let steady_frames = max_frames.clamp(10, 60);
    let mut steady_ms: Vec<f64> = Vec::with_capacity(steady_frames as usize);
    for _ in 0..steady_frames {
        let frame_started = Instant::now();
        let frame = session
            .render_frame_no_readback(&options)
            .map_err(|error| error.to_string())?;
        session.wait_for_gpu().map_err(|error| error.to_string())?;
        steady_ms.push(frame_started.elapsed().as_secs_f64() * 1000.0);
        frames += 1;
        statistics = Some(frame);
    }
    let bind_count = session.vertex_buffer_binds_per_frame();
    // Compact quad counts of the resident pages, as percentiles. A resident
    // page is charged one full slot whatever its count, so this is the
    // distribution slot size classes must be chosen from.
    let mut compact_counts = session.resident_compact_quads();
    compact_counts.sort_unstable();
    let percentile = |values: &[usize], percent: usize| -> usize {
        values
            .get((values.len().saturating_mul(percent).div_ceil(100)).saturating_sub(1))
            .copied()
            .unwrap_or(0)
    };
    steady_ms.sort_by(|left, right| left.total_cmp(right));
    let p50 = steady_ms.get(steady_ms.len() / 2).copied().unwrap_or(0.0);
    let p95_index = (steady_ms.len() * 95).div_ceil(100).saturating_sub(1);
    let p95 = steady_ms.get(p95_index).copied().unwrap_or(0.0);

    // Revisit: move the camera far enough that pages leave, then bring it
    // back and time how long the original view takes to be whole again.
    // With a warm host cache that is upload time; without it, mesh time.
    // The bench reports both so the ratio is the cache's worth.
    let revisit_frames = max_frames.clamp(10, 200);
    let mut away = options.clone();
    away.camera_zoom = Some(zoom * 8.0);
    let mut revisit_ms = 0.0f64;
    let mut revisit_statistics = RenderStatistics::default();
    if zoom * 8.0 <= 64.0 {
        let hits_before = statistics.as_ref().map_or(0, |frame| frame.host_cache_hits);
        let misses_before = statistics
            .as_ref()
            .map_or(0, |frame| frame.host_cache_misses);
        let mut away_frames = 0u32;
        for _ in 0..revisit_frames {
            let frame = session
                .render_frame_no_readback(&away)
                .map_err(|error| error.to_string())?;
            away_frames += 1;
            if frame.missing_pages == 0 || away_frames >= 8 {
                break;
            }
        }
        let revisit_started = Instant::now();
        let mut last_missing = u64::MAX;
        let mut stalled = 0;
        for _ in 0..revisit_frames {
            let frame = session
                .render_frame_no_readback(&options)
                .map_err(|error| error.to_string())?;
            if frame.missing_pages >= last_missing {
                stalled += 1;
            } else {
                stalled = 0;
            }
            last_missing = frame.missing_pages;
            let done = frame.missing_pages == 0 || stalled >= 2;
            revisit_statistics = frame;
            if done {
                break;
            }
        }
        session.wait_for_gpu().map_err(|error| error.to_string())?;
        revisit_ms = revisit_started.elapsed().as_secs_f64() * 1000.0;
        // Hits and misses during the revisit alone, not the session totals.
        revisit_statistics.host_cache_hits -= hits_before;
        revisit_statistics.host_cache_misses -= misses_before;
    }
    let output = session
        .readback_frame()
        .map_err(|error| error.to_string())?;
    let mut png = Vec::new();
    write_png(&output, &mut png).map_err(|error| error.to_string())?;
    // `out/` is gitignored; writing a benchmark image at the repository root
    // put an artifact in version control.
    let out_dir = std::path::Path::new("out");
    std::fs::create_dir_all(out_dir).map_err(|error| error.to_string())?;
    let out_path = out_dir.join("page-residency.png");
    std::fs::write(&out_path, &png).map_err(|error| error.to_string())?;
    let statistics = statistics.unwrap_or_default();
    println!(
        "{}",
        serde_json::json!({
            "width": width,
            "height": height,
            "zoom": zoom,
            "budgetMb": budget_mb,
            "frames": frames,
            "steadyFrames": steady_frames,
            "allResident": all_resident,
            "parseMaterialsMs": materials_ms,
            "mesherMs": mesher_ms - materials_ms,
            "sessionNewMs": session_ms - mesher_ms,
            "loadMs": load_ms,
            "revisitMs": revisit_ms,
            "revisitMissingPages": revisit_statistics.missing_pages,
            "revisitHostCacheHits": revisit_statistics.host_cache_hits,
            "revisitHostCacheMisses": revisit_statistics.host_cache_misses,
            "hostCacheBudgetBytes": host_cache_budget_bytes,
            "hostCacheBytes": statistics.host_cache_bytes,
            "hostCacheHits": statistics.host_cache_hits,
            "hostCacheMisses": statistics.host_cache_misses,
            "residencySelectUs": statistics.residency_select_us,
            "residencyMeshUs": statistics.residency_mesh_us,
            "residencyUploadUs": statistics.residency_upload_us,
            "selectionRecomputes": statistics.selection_recomputes,
            "steadyP50Ms": p50,
            "steadyP95Ms": p95,
            "setVertexBufferPerFrame": bind_count,
            "minClassBytes": PageResidencySession::min_class_bytes(),
            "maxClassBytes": PageResidencySession::slot_bytes(),
            "arenaBytes": session.arena_bytes(),
            "fallbackArenaBytes": session.fallback_arena_bytes(),
            "arenaGrowths": session.arena_growths(),
            "requestedBudgetBytes": session.requested_budget_bytes(),
            "effectiveBudgetBytes": session.effective_budget_bytes(),
            "residentBytes": session.resident_bytes(),
            "recordBytes": session.record_bytes(),
            "compactClasses": session.compact_classes(),
            "fallbackLargestFree": session.fallback_largest_free(),
            "fallbackAllocatedBytes": session.fallback_allocated_bytes(),
            "arenaPages": session.arena_pages(),
            "fallbackPages": session.fallback_pages(),
            "fallbackRecords": session.fallback_records(),
            "residentPages": statistics.resident_pages,
            "loadedPages": statistics.loaded_pages,
            "evictedPages": statistics.evicted_pages,
            "desiredPages": statistics.total_regions,
            "missingPages": statistics.missing_pages,
            "pagesTotal": statistics.pages_total,
            "pagesFrustum": statistics.pages_frustum,
            "pagesOccluded": statistics.pages_occluded,
            "pagesDrawn": statistics.pages_drawn,
            "occupiedPages": occupied_pages,
            "wallPages": solid_pages,
            "compactP10": percentile(&compact_counts, 10),
            "compactP50": percentile(&compact_counts, 50),
            "compactP90": percentile(&compact_counts, 90),
            "compactMax": compact_counts.last().copied().unwrap_or(0),
            "visibleQuads": statistics.visible_quads,
            "opaqueTriangles": statistics.opaque_triangles,
            "cutoutTriangles": statistics.cutout_triangles,
            "translucentTriangles": statistics.translucent_triangles,
            "output": out_path.display().to_string(),
        })
    );
    if std::env::var_os("BLOCKSCOPE_RESIDENCY_ORBIT").is_some() {
        let mut orbit = options.clone();
        let mut times = Vec::with_capacity(24);
        let mut selects = Vec::with_capacity(24);
        for step in 1..=24 {
            orbit.yaw = options.yaw + step as f32 * 2.0;
            let start = Instant::now();
            let frame = session
                .render_frame(&orbit)
                .map_err(|error| error.to_string())?;
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            selects.push(frame.statistics.residency_select_us);
        }
        times.sort_by(f64::total_cmp);
        selects.sort_unstable();
        eprintln!(
            "24 orbit frames including readback: p50 {:.2} ms, p95 {:.2} ms, select p50 {} us",
            times[12], times[22], selects[12]
        );
    }
    if std::env::var_os("BLOCKSCOPE_RESIDENCY_REFINE").is_some() {
        let start = Instant::now();
        let complete = loop {
            if let Some(output) = session
                .refine_preview_frame(&options)
                .map_err(|error| error.to_string())?
            {
                break output;
            }
        };
        let mut png = Vec::new();
        write_png(&complete, &mut png).map_err(|error| error.to_string())?;
        std::fs::write("out-full-preview.png", png).map_err(|error| error.to_string())?;
        eprintln!(
            "full still in {:.2} s: {} wanted, {} resident, {} missing",
            start.elapsed().as_secs_f64(),
            complete.statistics.total_regions,
            complete.statistics.resident_pages,
            complete.statistics.missing_pages
        );
    }
    Ok(())
}

/// Total physical memory, for the host cache budget when the caller does
/// not pass one. Diagnostic code: the production path detects RAM in the
/// cli's capacity module and passes the budget in.
#[cfg(feature = "gpu")]
fn total_ram_bytes() -> u64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct MemoryStatusEx {
            length: u32,
            memory_load: u32,
            total_phys: u64,
            avail_phys: u64,
            total_page_file: u64,
            avail_page_file: u64,
            total_virtual: u64,
            avail_virtual: u64,
            avail_extended_virtual: u64,
        }
        // SAFETY: the signature matches the Win32 `GlobalMemoryStatusEx` export.
        unsafe extern "system" {
            fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
        }
        let mut status = MemoryStatusEx {
            length: std::mem::size_of::<MemoryStatusEx>() as u32,
            memory_load: 0,
            total_phys: 0,
            avail_phys: 0,
            total_page_file: 0,
            avail_page_file: 0,
            total_virtual: 0,
            avail_virtual: 0,
            avail_extended_virtual: 0,
        };
        // SAFETY: `status` is a live `MemoryStatusEx` with `length` set.
        let ok = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
        if ok {
            return status.total_phys;
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(text) = std::fs::read_to_string("/proc/meminfo")
            && let Some(total) = text.lines().find(|line| line.starts_with("MemTotal:"))
            && let Some(kb) = total.split_whitespace().nth(1)
            && let Ok(kb) = kb.parse::<u64>()
        {
            return kb * 1024;
        }
    }
    // Unknown: the session's default rule assumes 8 GiB.
    8 * 1024 * 1024 * 1024
}

#[cfg(not(feature = "gpu"))]
fn main() {
    eprintln!("build with --features gpu");
}
