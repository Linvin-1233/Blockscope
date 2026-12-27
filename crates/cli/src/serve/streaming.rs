use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn process_streaming(
    request: &RenderRequest,
    context: &ServeContext<'_>,
    view_options: &[RenderOptions],
    started: Instant,
) -> Result<Value, CliError> {
    let options = view_options
        .first()
        .ok_or_else(|| CliError::input("INVALID_RENDER_OPTIONS: views must not be empty"))?;
    if view_options.len() != 1 {
        return Err(CliError::input(
            "INVALID_RENDER_OPTIONS: streamMesh supports a single view",
        ));
    }

    let limits = crate::decode_limits(context.force_limits, context.ignore_block_entity_nbt);
    let input = crate::read_file_limited(&request.input.path, limits.max_input_bytes)?;
    let input_hash = sha256(&input).to_hex();
    if let Some(expected) = &request.input.hash
        && !input_hash.eq_ignore_ascii_case(expected)
    {
        return Err(CliError::input(format!(
            "INPUT_HASH_MISMATCH: expected {expected}, got {input_hash}"
        )));
    }

    let parse_started = Instant::now();
    let file =
        LitematicFile::parse_bytes(&input, &limits, &crate::scene_limits(context.force_limits))
            .map_err(CliError::from)?;
    let scene = file.into_scene().map_err(CliError::from)?;
    let parse_ms = parse_started.elapsed().as_secs_f64() * 1000.0;
    let content = request.content(context);
    if blockscope_entity_mesh::has_supplemental_geometry(&scene, content) {
        return Err(CliError::input(
            "STREAM_MESH_UNSUPPORTED: streamMesh is not supported for scenes with supplemental entity or block-entity geometry",
        ));
    }

    let snapshot = context
        .materials
        .map(|materials| crate::material_snapshot(&scene, materials, content));
    let threads = request.threads.unwrap_or(context.default_threads);
    let mut options = options.clone();
    let bounds_started = Instant::now();
    let render_bounds = crate::runtime::stream_render_bounds(
        &scene,
        snapshot.as_ref(),
        &context.mesh_limits,
        context.mesh_options,
    )?;
    let bounds_ms = bounds_started.elapsed().as_secs_f64() * 1000.0;
    options.render_bounds = Some(render_bounds);
    let auto_backend = options.backend == RenderBackend::Auto;
    if auto_backend {
        let estimate = crate::estimate_scene_quads(
            &scene,
            snapshot.as_ref(),
            &context.mesh_limits,
            threads,
            context.mesh_options,
        )?;
        options.backend = crate::backend_decision(
            &scene,
            &options,
            estimate,
            true,
            snapshot.as_ref().map(|snapshot| snapshot.textures()),
            1,
        )
        .backend;
    } else if options.backend == RenderBackend::Gpu
        && crate::stream_requires_portal_cpu(
            &scene,
            snapshot.as_ref(),
            &context.mesh_limits,
            threads,
            context.mesh_options,
        )?
    {
        options.backend = RenderBackend::Cpu;
    }

    let mut renderer = match crate::stream_target(
        options.backend,
        &scene,
        &options,
        snapshot.as_ref().map(|snapshot| snapshot.textures()),
    ) {
        Ok(renderer) => renderer,
        Err(error) if auto_backend && error.is_backend_unavailable() => {
            crate::ui::errln!(
                "{}warning:{:#} GPU setup failed, falling back to CPU streaming: {}",
                crate::ui::WARNING,
                crate::ui::WARNING,
                error.message
            );
            options.backend = RenderBackend::Cpu;
            crate::stream_target(
                RenderBackend::Cpu,
                &scene,
                &options,
                snapshot.as_ref().map(|snapshot| snapshot.textures()),
            )?
        }
        Err(error) => return Err(error),
    };
    let batch_stream = renderer.is_cpu();
    let mut render_chunk_ms = 0.0;
    let mut render_error = None;
    let mut pending: Vec<MeshPage> = Vec::new();
    let mut pending_quads = 0usize;
    let mesh_started = Instant::now();
    crate::build_scene_mesh_streaming_owned(
        &scene,
        snapshot.as_ref(),
        &context.mesh_limits,
        threads,
        context.mesh_options,
        None,
        |pages| {
            if !batch_stream {
                let chunk_started = Instant::now();
                if render_error.is_none()
                    && let Err(error) = renderer.render_pages(&pages)
                {
                    render_error = Some(error);
                }
                render_chunk_ms += chunk_started.elapsed().as_secs_f64() * 1000.0;
                return;
            }

            for page in pages {
                pending_quads += page.quads.len();
                pending.push(page);
            }
            if pending_quads < crate::STREAM_RENDER_QUADS {
                return;
            }
            let chunk_started = Instant::now();
            if render_error.is_none()
                && let Err(error) = renderer.render_pages(&pending)
            {
                render_error = Some(error);
            }
            render_chunk_ms += chunk_started.elapsed().as_secs_f64() * 1000.0;
            pending.clear();
            pending_quads = 0;
        },
    )?;
    let mesh_total_ms = mesh_started.elapsed().as_secs_f64() * 1000.0;
    if batch_stream && render_error.is_none() && !pending.is_empty() {
        let chunk_started = Instant::now();
        if let Err(error) = renderer.render_pages(&pending) {
            render_error = Some(error);
        }
        render_chunk_ms += chunk_started.elapsed().as_secs_f64() * 1000.0;
    }
    pending.clear();
    if let Some(error) = render_error {
        return Err(CliError::from(error));
    }
    let finish_started = Instant::now();
    let output = renderer.finish().map_err(CliError::from)?;
    let render_ms = render_chunk_ms + finish_started.elapsed().as_secs_f64() * 1000.0;

    let name = format!("{}.png", request.id);
    let path = request.output_dir.join(name);
    let png_started = Instant::now();
    let file = File::create(&path)
        .map_err(|error| CliError::input(format!("IO_ERROR: {}: {error}", path.display())))?;
    let mut writer = BufWriter::new(file);
    write_png(&output, &mut writer).map_err(CliError::from)?;
    writer
        .flush()
        .map_err(|error| CliError::input(format!("IO_ERROR: {}: {error}", path.display())))?;
    let png_ms = png_started.elapsed().as_secs_f64() * 1000.0;
    let bytes = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);

    let statistics = output.statistics;
    let mut report = crate::empty_render_report(&scene, content);
    report.render_bounds = render_bounds.into();
    if let Some(snapshot) = &snapshot {
        report.resources.materials = snapshot.diagnostics().clone();
        report.resources.missing_texture_paths = snapshot.textures().missing_paths().to_vec();
    }
    crate::note_ignored_block_entity_nbt(&mut report, context.ignore_block_entity_nbt);
    Ok(json!({
        "type": "result",
        "id": request.id,
        "ok": true,
        "inputHash": input_hash,
        "sceneHash": scene.scene_hash().to_hex(),
        "cacheHit": false,
        "renderReport": crate::render_report_json(&report, statistics.backend_used.as_str())?,
        "outputs": [{
            "kind": "image",
            "path": path.display().to_string(),
            "yaw": options.yaw,
            "width": output.width,
            "height": output.height,
            "bytes": bytes,
            "renderMs": render_ms,
            "pngMs": png_ms,
        }],
        "timings": {
            "parseMs": parse_ms,
            "meshMs": bounds_ms + (mesh_total_ms - render_chunk_ms).max(0.0),
            "renderMs": render_ms,
            "pngMs": png_ms,
            "totalMs": started.elapsed().as_secs_f64() * 1000.0,
        },
        "statistics": {
            "triangles": statistics.triangles,
            "culledBackfaces": statistics.culled_backfaces,
            "textures": snapshot
                .as_ref()
                .map(|snapshot| snapshot.textures().len())
                .unwrap_or(0),
            "backendUsed": statistics.backend_used.as_str(),
        },
    }))
}
