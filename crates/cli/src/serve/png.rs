use super::cache::{cache_insert, load_full_mesh, load_input};
use super::{CachedScene, RenderRequest, ServeContext};
use crate::CliError;
use blockscope_entity_mesh::PreparedSceneStream;
use blockscope_render::{RenderOptions, RenderOutput};
use serde_json::{Value, json};
use std::io::{BufWriter, Write};
use std::time::Instant;

pub(super) fn render(
    request: &RenderRequest,
    cache: &mut Vec<CachedScene>,
    context: &mut ServeContext,
    mut view_options: Vec<RenderOptions>,
    started: Instant,
) -> Result<Value, CliError> {
    let stream = match request.stream_mesh.as_deref() {
        None | Some("auto" | "on") => true,
        Some("off") => false,
        Some(other) => {
            return Err(CliError::input(format!(
                "INVALID_RENDER_OPTIONS: unknown streamMesh '{other}'"
            )));
        }
    };
    let (mut entry, parse_ms, cache_hit) = load_input(request, cache, context)?;
    let threads = request.threads.unwrap_or(context.default_threads);
    let view_count = view_options.len();
    let mut outputs = Vec::with_capacity(view_count);
    let mut staged = Vec::with_capacity(view_count);
    let mut png_total = 0.0;
    let mut last_statistics = None;
    let staging_dir = match &request.png_stage {
        Some(name) if name.starts_with(".blockscope-png-") && !name.contains(['/', '\\']) => {
            request.output_dir.join(name)
        }
        _ => request.output_dir.clone(),
    };

    // Write each view as it finishes so neither path retains multiple RGBA buffers.
    let mut write_view = |output: RenderOutput, render_ms: f64, options: &RenderOptions| {
        let name = if view_count == 1 {
            format!("{}.png", request.id)
        } else {
            format!("{}-{}.png", request.id, options.yaw)
        };
        let path = request.output_dir.join(name);
        let io_error = |error| CliError::input(format!("IO_ERROR: {}: {error}", path.display()));
        if path.is_dir() {
            return Err(io_error(std::io::Error::new(
                std::io::ErrorKind::IsADirectory,
                "PNG destination is a directory",
            )));
        }
        let png_started = Instant::now();
        let mut builder = tempfile::Builder::new();
        builder.prefix(".blockscope-png-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Published PNGs retain ordinary file creation permissions and the caller's umask.
            builder.permissions(std::fs::Permissions::from_mode(0o666));
        }
        let mut file = builder.tempfile_in(&staging_dir).map_err(io_error)?;
        {
            let mut writer = BufWriter::new(file.as_file_mut());
            crate::still_png::write(&output, &mut writer, threads)?;
            writer.flush().map_err(io_error)?;
        }
        let png_ms = png_started.elapsed().as_secs_f64() * 1000.0;
        png_total += png_ms;

        let bytes = file.as_file().metadata().map_err(io_error)?.len();
        last_statistics = Some(output.statistics);
        outputs.push(json!({
            "kind": "image",
            "path": path.display().to_string(),
            "yaw": options.yaw,
            "width": output.width,
            "height": output.height,
            "bytes": bytes,
            "renderMs": render_ms,
            "pngMs": png_ms,
        }));
        staged.push((file.into_temp_path(), path));
        Ok(())
    };

    let mut updated = false;
    let full_mesh;
    let (mesh_ms, render_total, report, texture_count) = if stream {
        let mesh_started = Instant::now();
        if entry.stream.as_ref().is_none_or(|s| s.threads() != threads) {
            let mut prepared_stream = context
                .with_request_materials(|context, materials| {
                    PreparedSceneStream::shared(
                        entry.scene.clone(),
                        materials,
                        &context.mesh_limits,
                        entry.preparation_options(context, threads),
                    )
                })
                .map_err(|error| CliError::input(error.to_string()))?;
            crate::note_ignored_block_entity_nbt(
                &mut prepared_stream.report,
                context.ignore_block_entity_nbt,
            );
            entry.stream = Some(std::sync::Arc::new(prepared_stream));
            updated = true;
        }
        let prepared_stream = entry.stream.as_deref().unwrap();
        for options in &mut view_options {
            options.render_bounds = Some(prepared_stream.render_bounds);
        }
        let backend = crate::runtime::stream_backend(
            &entry.scene,
            prepared_stream,
            &view_options[0],
            view_count,
            &context.mesh_limits,
            context.mesh_options,
        )?;
        let mut mesh_total = mesh_started.elapsed().as_secs_f64() * 1000.0;
        let mut render_total = 0.0;
        for options in &view_options {
            let (output, mesh_ms, render_ms, _) =
                crate::stream_view(&entry.scene, prepared_stream, options, backend, None, false)?;
            mesh_total += mesh_ms;
            render_total += render_ms;
            write_view(output, render_ms, options)?;
        }
        (
            mesh_total,
            render_total,
            &prepared_stream.report,
            prepared_stream.textures.len(),
        )
    } else {
        let mesh_ms;
        (full_mesh, mesh_ms) = load_full_mesh(&mut entry, cache, context, threads)?;
        for options in &mut view_options {
            options.render_bounds = Some(full_mesh.render_bounds);
        }
        let (_, render_total) = crate::render_views_with(
            &entry.scene,
            &full_mesh.mesh,
            Some(&full_mesh.textures),
            &view_options,
            threads,
            None,
            write_view,
        )?;
        (
            mesh_ms,
            render_total,
            full_mesh.report.as_ref(),
            full_mesh.textures.len(),
        )
    };

    let statistics = last_statistics.expect("views are never empty");
    let report = crate::render_report_json(report, statistics.backend_used.as_str())?;
    for (file, path) in staged {
        file.persist(&path).map_err(|error| {
            CliError::input(format!("IO_ERROR: {}: {}", path.display(), error.error))
        })?;
    }
    if updated {
        cache_insert(cache, &entry, context);
    }
    Ok(json!({
        "type": "result",
        "id": request.id,
        "ok": true,
        "inputHash": entry.hash,
        "sceneHash": entry.scene.scene_hash().to_hex(),
        "cacheHit": cache_hit,
        "outputs": outputs,
        "renderReport": report,
        "timings": {
            "parseMs": parse_ms,
            "meshMs": mesh_ms,
            "renderMs": render_total,
            "pngMs": png_total,
            "totalMs": started.elapsed().as_secs_f64() * 1000.0,
        },
        "statistics": {
            "triangles": statistics.triangles,
            "culledBackfaces": statistics.culled_backfaces,
            "textures": texture_count,
            "backendUsed": statistics.backend_used.as_str(),
        },
    }))
}
