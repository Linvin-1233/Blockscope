use super::{CliError, RenderArgs, RenderBackend, RenderOptions, StreamMeshMode};

// The parser wraps NBT errors in INVALID_NBT. Depth and string limits stay
// active even with --force-limits, as do image dimension and texture limits.
pub(super) fn is_size_limit(message: &str) -> bool {
    if let Some(reason) = message.strip_prefix("INVALID_NBT: NBT_LIMIT_EXCEEDED: ") {
        return reason.contains("exceeds limit") && !reason.starts_with("string length");
    }
    if let Some(reason) = message.strip_prefix("RESOURCE_LIMIT: ") {
        return reason.starts_with("region count")
            || reason.contains("volume")
            || reason.contains("entity count")
            || reason.contains(" entities ");
    }
    message.starts_with("INPUT_TOO_LARGE:")
        || message.starts_with("PAGE_LIMIT_EXCEEDED:")
        || message.starts_with("MESH_LIMIT_EXCEEDED:")
        || message.starts_with("ENTITY_MESH_LIMIT: entity mesh exceeds ")
        || message.starts_with("ENTITY_MESH_LIMIT: PAGE_LIMIT_EXCEEDED:")
}

pub(super) fn buffer_limit(mode: &str) -> CliError {
    CliError::input(format!(
        "OUTPUT_TOO_LARGE: {mode} needs a full image in memory (limit 33,554,432 samples). Use --size 8k --supersample 1 or default CPU PNG output (--backend cpu --stream-mesh on without --quantize-mesh, --terminal or --no-file)."
    ))
}

pub(super) fn large(options: &RenderOptions) -> bool {
    (options.max_supersampled_pixels != u64::MAX
        || options.width.max(options.height) > RenderOptions::MAX_DIMENSION)
        && u64::from(options.internal_width()) * u64::from(options.internal_height())
            > RenderOptions::default().max_supersampled_pixels
}

pub(super) fn batch_output(options: &RenderOptions) -> bool {
    u64::from(options.width) * u64::from(options.height)
        > RenderOptions::default().max_supersampled_pixels
}

pub(super) fn check_band(options: &RenderOptions, rows: u32) -> Result<(), CliError> {
    if large(options) {
        let per_row = u64::from(options.internal_width()) * u64::from(options.supersample);
        let max = RenderOptions::default().max_supersampled_pixels / per_row;
        if u64::from(rows) > max {
            return Err(CliError::input(format!(
                "OUTPUT_TOO_LARGE: this band needs too much memory. Use --band-rows 1 to {max} or --supersample 1."
            )));
        }
    }
    Ok(())
}

pub(super) fn validate(
    options: &mut RenderOptions,
    args: &mut RenderArgs,
    single_png: bool,
    terminal: bool,
) -> Result<(), CliError> {
    let min = 2 * options.padding as u32 + 1;
    let max = RenderOptions::MAX_STILL_DIMENSION;
    if !(min..=max).contains(&options.width) || !(min..=max).contains(&options.height) {
        let code = if options.width > max || options.height > max {
            "OUTPUT_TOO_LARGE"
        } else {
            "INVALID_RENDER_OPTIONS"
        };
        return Err(CliError::input(format!(
            "{code}: requested {}x{}; each side must be {min} to {max} pixels. Try --size 1024 or --size 8k.",
            options.width, options.height
        )));
    }
    if !args.limits.force_limits {
        // Pull and band output only retain active rows.
        options.max_pixels = u64::from(max).pow(2);
        options.max_supersampled_pixels = (u64::from(max) * 4).pow(2);
    }
    options.validate()?;
    if large(options) {
        if batch_output(options) && (terminal || args.no_file) {
            return Err(buffer_limit("Terminal or --no-file output"));
        }
        if options.backend == RenderBackend::Gpu {
            return Err(buffer_limit("The GPU backend"));
        }
        if args.stream_mesh == StreamMeshMode::Off && args.band_rows.is_none() {
            if !single_png || options.width.max(options.height) <= RenderOptions::MAX_DIMENSION {
                return Err(buffer_limit("--stream-mesh off"));
            }
            // Keep the requested mesh, but only one band of samples.
            args.band_rows = Some(64);
        }
        if args.mesh.quantize_mesh
            && args.band_rows.is_none()
            && args.selection.pixel_budget_mib.is_none()
        {
            return Err(buffer_limit("--quantize-mesh"));
        }
        options.backend = RenderBackend::Cpu;
    }
    Ok(())
}
