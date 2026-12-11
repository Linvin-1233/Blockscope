use super::{
    CliError, File, Instant, PathBuf, RenderOptions, RenderOutput, TerminalOptions, ViewResult,
    encode_terminal, write_png,
};
use std::io::{BufWriter, Write};
use std::path::Path;

pub(super) fn atomic_output<T>(
    path: &Path,
    produce: impl FnOnce(&mut BufWriter<&mut std::fs::File>) -> Result<T, CliError>,
) -> Result<T, CliError> {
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
    stage
        .persist(path)
        .map_err(|e| CliError::input(format!("IO_ERROR: {}: {}", path.display(), e.error)))?;
    Ok(result)
}

/// Emit one view to the terminal and/or PNG and drop its RGBA buffer.
#[allow(clippy::too_many_arguments)]
pub(super) fn write_view_output(
    output: RenderOutput,
    options: &RenderOptions,
    output_path: PathBuf,
    render_ms: f64,
    json: bool,
    no_file: bool,
    term_options: Option<&TerminalOptions>,
) -> Result<ViewResult, CliError> {
    let terminal = match term_options {
        // JSON keeps stdout machine-readable, so graphics go to stderr immediately.
        Some(term_options) if json => {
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
    if !no_file {
        let png_started = Instant::now();
        let file = File::create(&output_path).map_err(|error| {
            CliError::input(format!("IO_ERROR: {}: {error}", output_path.display()))
        })?;
        let mut writer = BufWriter::new(file);
        write_png(&output, &mut writer).map_err(CliError::from)?;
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
            let result = atomic_output(&path, |file| {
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
        atomic_output(&path, |file| {
            file.write_all(b"new").unwrap();
            Ok(())
        })
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        let dest = dir.path().join("directory");
        std::fs::create_dir(&dest).unwrap();
        assert!(
            atomic_output(&dest, |_| Ok(()))
                .unwrap_err()
                .message
                .starts_with("IO_ERROR")
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        assert!(
            atomic_output(&dest.join("missing/out.png"), |_| Ok(()))
                .unwrap_err()
                .message
                .starts_with("TEMP_STORAGE_FAILED")
        );
    }
}
