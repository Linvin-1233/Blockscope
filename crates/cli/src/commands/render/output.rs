use super::{
    CliError, File, Instant, PathBuf, RenderOptions, RenderOutput, TerminalOptions, ViewResult,
    encode_terminal,
};
use super::{MUTED, RenderBackend, RenderStatistics, ui};
use std::io::{BufWriter, Write};
use std::path::Path;

fn numbered(base: &Path, number: u64, yaw: Option<f32>) -> PathBuf {
    let mut stem = base.file_stem().unwrap_or_default().to_os_string();
    if number > 1 {
        stem.push(format!("-{number}"));
    }
    if let Some(angle) = yaw {
        stem.push(format!("-yaw-{angle}"));
    }
    stem.push(".png");
    base.with_file_name(stem)
}

// Reserve all views with exclusive creates. A collision drops the partial group
// before trying the next number. Keep the handles open until all writes succeed.
pub(super) fn reserve(
    base: &Path,
    views: &[f32],
) -> Result<Vec<(PathBuf, tempfile::NamedTempFile)>, CliError> {
    'group: for number in 1u64.. {
        let mut files = Vec::with_capacity(views.len());
        for &yaw in views {
            let path = numbered(base, number, (views.len() > 1).then_some(yaw));
            match File::create_new(&path) {
                Ok(file) => {
                    let cleanup = tempfile::TempPath::try_from_path(&path)
                        .map_err(|e| write_error(&path, e))?;
                    files.push((path, tempfile::NamedTempFile::from_parts(file, cleanup)));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue 'group,
                Err(e) => return Err(write_error(&path, e)),
            }
        }
        return Ok(files);
    }
    unreachable!()
}

pub(super) fn atomic_output<T>(
    path: &Path,
    overwrite: bool,
    produce: impl FnOnce(&mut BufWriter<&mut std::fs::File>) -> Result<T, CliError>,
) -> Result<(T, PathBuf), CliError> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staging = |e: std::io::Error| {
        CliError::input(format!("TEMP_STORAGE_FAILED: {}: {e}", path.display()))
    };
    let mut stage = tempfile::NamedTempFile::new_in(dir).map_err(staging)?;
    let result = {
        let mut writer = BufWriter::new(stage.as_file_mut());
        let result = produce(&mut writer)?;
        writer.flush().map_err(staging)?;
        result
    };
    if overwrite {
        stage
            .persist(path)
            .map_err(|e| write_error(path, e.error))?;
        return Ok((result, path.to_owned()));
    }
    // Band output must remain invisible until encoding succeeds.
    for number in 1u64.. {
        let candidate = numbered(path, number, None);
        match stage.persist_noclobber(&candidate) {
            Ok(_) => return Ok((result, candidate)),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => stage = e.file,
            Err(e) => return Err(write_error(&candidate, e.error)),
        }
    }
    unreachable!()
}

fn write_error(path: &Path, error: std::io::Error) -> CliError {
    CliError::input(format!("IO_ERROR: {}: {error}", path.display()))
}

pub(super) fn write_batches(
    path: PathBuf,
    options: &RenderOptions,
    prepared: &blockscope_entity_mesh::PreparedSceneStream,
    progress: blockscope_mesh::PageProgress<'_>,
) -> Result<ViewResult, CliError> {
    use blockscope_render::{StreamingRenderer, band::RowSink};
    use std::io::Seek;

    // Rendering can still fail after emitting rows. Rename only regular
    // files; opening a link or device must keep the destination itself.
    let direct = path.symlink_metadata().is_ok_and(|m| !m.is_file());
    let io = |e| write_error(&path, e);
    let mut stage = if direct {
        tempfile::NamedTempFile::new()
    } else {
        let dir = path.parent().unwrap_or(Path::new("."));
        tempfile::Builder::new().make_in(dir, |p| File::create_new(p))
    }
    .map_err(io)?;
    let start = Instant::now();
    let mut encode = std::time::Duration::ZERO;
    let mut writer = BufWriter::with_capacity(128 * 1024, stage.as_file_mut());
    let mut sink = crate::still_png::Bands::new(&mut writer, options.width, options.height)
        .map_err(crate::still_png::staging)?;
    let (statistics, _) =
        StreamingRenderer::pull_rows(options, prepared, Some(progress), |rows: &[u8]| {
            let t = Instant::now();
            crate::still_png::write_batch(&mut sink, rows, options.threads)?;
            encode += t.elapsed();
            Ok(())
        })?;
    let render_ms = (start.elapsed() - encode).as_secs_f64() * 1000.;
    sink.finish()?;
    writer.flush().map_err(io)?;
    drop(writer);
    if direct {
        stage.rewind().map_err(io)?;
        std::io::copy(&mut stage, &mut File::create(&path).map_err(io)?).map_err(io)?;
    } else {
        stage.persist(&path).map_err(|e| io(e.error))?;
    }
    Ok(ViewResult {
        path,
        statistics,
        width: options.width,
        height: options.height,
        yaw: options.yaw,
        elevation: options.elevation,
        lighting: options.lighting,
        background: options.background,
        render_ms,
        png_ms: start.elapsed().as_secs_f64() * 1000. - render_ms,
        terminal: None,
    })
}

/// Emit one view to the terminal and/or PNG and drop its RGBA buffer.
pub(super) fn write_view_output(
    output: RenderOutput,
    options: &RenderOptions,
    output_path: PathBuf,
    reserved: Option<&File>,
    render_ms: f64,
    args: &super::RenderArgs,
    term_options: Option<&TerminalOptions>,
) -> Result<ViewResult, CliError> {
    let terminal = match term_options {
        // JSON and quiet mode keep stdout machine-readable, so graphics go to stderr immediately.
        Some(term_options) if args.json || args.quiet => {
            let bytes = encode_terminal(&output, term_options).map_err(CliError::from)?;
            let mut stderr = std::io::stderr();
            stderr
                .write_all(&bytes)
                .and_then(|()| stderr.flush())
                .map_err(|error| CliError::input(format!("IO_ERROR: stderr: {error}")))?;
            None
        }
        Some(term_options) => Some(encode_terminal(&output, term_options).map_err(CliError::from)?),
        None => None,
    };

    let mut png_ms = 0.0;
    if !args.no_file {
        let png_started = Instant::now();
        let explicit;
        let file = match reserved {
            Some(file) => file,
            None => {
                explicit = File::create(&output_path).map_err(|e| write_error(&output_path, e))?;
                &explicit
            }
        };
        // Buffer whole IDAT chunks, including their lengths and CRCs.
        let mut writer = BufWriter::with_capacity(128 * 1024, file);
        crate::still_png::write(&output, &mut writer, options.threads)?;
        writer.flush().map_err(|error| {
            CliError::input(format!("IO_ERROR: {}: {error}", output_path.display()))
        })?;
        png_ms = png_started.elapsed().as_secs_f64() * 1000.0;
    }

    Ok(ViewResult {
        path: output_path,
        statistics: output.statistics,
        width: output.width,
        height: output.height,
        yaw: options.yaw,
        elevation: options.elevation,
        lighting: options.lighting,
        background: options.background,
        render_ms,
        png_ms,
        terminal,
    })
}

pub(super) fn view_output_path(output: &Path, view_count: usize, yaw: f32) -> PathBuf {
    if view_count == 1 {
        output.to_path_buf()
    } else {
        output_path_for_yaw(output, yaw)
    }
}

fn output_path_for_yaw(path: &Path, yaw: f32) -> PathBuf {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("render");
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("png");
    path.with_file_name(format!("{stem}-{yaw}.{extension}"))
}

pub(super) fn print_render_stats(statistics: &RenderStatistics) {
    ui::outln!(
        "{MUTED}backend:{MUTED:#} {}",
        statistics.backend_used.as_str()
    );
    if statistics.backend_used != RenderBackend::Cpu {
        ui::outln!("{MUTED}triangles:{MUTED:#} {}", statistics.triangles);
        ui::outln!(
            "{MUTED}layer triangles:{MUTED:#} opaque {} cutout {} translucent {}",
            statistics.opaque_triangles,
            statistics.cutout_triangles,
            statistics.translucent_triangles
        );
        return;
    }
    ui::outln!("{MUTED}tiles:{MUTED:#} {}", statistics.tiles);
    ui::outln!("{MUTED}triangles:{MUTED:#} {}", statistics.triangles);
    ui::outln!(
        "{MUTED}culled backfaces:{MUTED:#} {}",
        statistics.culled_backfaces
    );
    ui::outln!(
        "{MUTED}layer triangles:{MUTED:#} opaque {} cutout {} translucent {}",
        statistics.opaque_triangles,
        statistics.cutout_triangles,
        statistics.translucent_triangles
    );
    ui::outln!(
        "{MUTED}pixels tested:{MUTED:#} {}",
        statistics.pixels_tested
    );
    ui::outln!(
        "{MUTED}pixels written:{MUTED:#} {}",
        statistics.pixels_written
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn band_output_is_committed_only_on_success() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("output.png");
        for exists in [false, true] {
            if exists {
                std::fs::write(&path, b"old").unwrap();
            }
            let result = atomic_output(&path, true, |file| {
                file.write_all(b"partial").unwrap();
                Err::<(), _>(CliError::input("PNG_ENCODE_FAILED: injected"))
            });
            assert_eq!(result.unwrap_err().exit_code, 2);
            assert_eq!(path.exists(), exists);
            if exists {
                assert_eq!(std::fs::read(&path).unwrap(), b"old");
            }
            assert_eq!(
                std::fs::read_dir(dir.path()).unwrap().count(),
                usize::from(exists)
            );
        }
        atomic_output(&path, true, |file| {
            file.write_all(b"new").unwrap();
            Ok(())
        })
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        let dest = dir.path().join("directory");
        std::fs::create_dir(&dest).unwrap();
        assert!(
            atomic_output(&dest, true, |_| Ok(()))
                .unwrap_err()
                .message
                .starts_with("IO_ERROR")
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        assert!(
            atomic_output(&dest.join("missing/out.png"), true, |_| Ok(()))
                .unwrap_err()
                .message
                .starts_with("TEMP_STORAGE_FAILED")
        );
    }
}
