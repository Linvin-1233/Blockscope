use super::{CliError, Instant, Path, RenderOptions, ViewResult, output::atomic_output};
use blockscope_render::band::{BandLayout, BandRenderer};

pub(super) fn parse_rows(value: &str) -> Result<u32, String> {
    value
        .parse()
        .map_err(|_| "INVALID_RENDER_OPTIONS: band-rows must be a positive integer".to_owned())
}

pub(super) fn write(
    renderer: BandRenderer<'_>,
    options: &RenderOptions,
    rows: u32,
    path: &Path,
    overwrite: bool,
    start: Instant,
    mesh_ms: f64,
) -> Result<ViewResult, CliError> {
    let layout = BandLayout::new(options, rows)?;
    let result = atomic_output(path, overwrite, |file| {
        let sink = crate::still_png::band_rows(file, layout, options.width, options.height)?;
        Ok(renderer.finish(sink)?)
    })?;
    let png_ms = result.encode_time.as_secs_f64() * 1000.;
    if std::env::var_os("BLOCKSCOPE_STREAM_TIMING").is_some() {
        eprintln!(
            "band rows={rows} pixel_bytes={} spool_bytes={} replayed_quads={} replay_ms={:.3} png_ms={png_ms:.3} translucent_spilled={} opaque_capacity={} translucent_written={} translucent_read={}",
            result.peak_pixel_bytes,
            result.spool_bytes,
            result.replayed_quads,
            result.replay_time.as_secs_f64() * 1000.,
            result.translucent_spilled,
            result.opaque_capacity,
            result.translucent_written,
            result.translucent_read
        );
    }
    Ok(ViewResult {
        path: path.to_owned(),
        statistics: result.statistics,
        width: options.width,
        height: options.height,
        yaw: options.yaw,
        elevation: options.elevation,
        lighting: options.lighting,
        background: options.background,
        render_ms: (start.elapsed().as_secs_f64() * 1000. - mesh_ms - png_ms).max(0.),
        png_ms,
        terminal: None,
    })
}
