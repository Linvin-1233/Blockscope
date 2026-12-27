use super::{CliError, RenderArgs};
use blockscope_render::{
    TerminalOptions, TerminalProtocol, detect_terminal_pixels, detect_terminal_protocol,
    detect_terminal_size, fit_terminal_cells,
};
use std::env;

/// Rows kept free below the image so the shell prompt cannot push it off-screen.
const TERMINAL_PROMPT_ROWS: u16 = 2;

/// Smallest cell size assumed when the terminal reports no pixel dimensions
/// (common for ptys and some wrappers). It is a lower bound, so the resulting
/// cell footprint is an upper bound and the image is never left unbounded.
const MIN_CELL_PX: (u32, u32) = (8, 16);

/// Build terminal options, fitting the image to the viewport unless the user
/// pinned the cell size with `--terminal-width` / `--terminal-height`.
pub(super) fn terminal_options(args: &RenderArgs) -> Result<TerminalOptions, CliError> {
    let protocol = match args.terminal_protocol.as_deref() {
        Some(p) if p.eq_ignore_ascii_case("auto") => detect_display_protocol(),
        Some(p) => TerminalProtocol::parse(p).ok_or_else(|| {
            CliError::input(format!(
                "INVALID_TERMINAL_PROTOCOL: unknown protocol '{p}', expected one of: auto, kitty, iterm2, sixel, halfblocks"
            ))
        })?,
        None => detect_display_protocol(),
    };
    let mut options = TerminalOptions {
        protocol,
        width: args.terminal_width,
        height: args.terminal_height,
        ..Default::default()
    };
    if options.width.is_none() && options.height.is_none() {
        fit_to_viewport(&mut options, args.width, args.height);
    }
    Ok(options)
}

/// Multiplexers drop graphics sequences unless passthrough is enabled, so draw
/// with half blocks there instead of emitting an invisible image.
fn detect_display_protocol() -> TerminalProtocol {
    if env::var_os("TMUX").is_some() || env::var_os("STY").is_some() {
        TerminalProtocol::Halfblocks
    } else {
        detect_terminal_protocol()
    }
}

/// Constrain the encoded image to the visible grid. Only one axis is limited so
/// the terminal keeps the aspect ratio from the unconstrained side.
fn fit_to_viewport(options: &mut TerminalOptions, image_w: u32, image_h: u32) {
    if options.protocol == TerminalProtocol::Halfblocks {
        return; // The half-block encoder already fits itself to the detected grid.
    }
    let Some((cols, rows)) = detect_terminal_size() else {
        return;
    };
    let avail_cols = u32::from(cols.saturating_sub(1).max(1));
    let avail_rows = u32::from(rows.saturating_sub(TERMINAL_PROMPT_ROWS).max(1));
    // Without pixel metrics the exact cell footprint is unknown; the minimum
    // assumed cell keeps the bound conservative instead of sending native pixels.
    let (cell_w, cell_h) = cell_pixels(cols, rows).unwrap_or(MIN_CELL_PX);

    if options.protocol == TerminalProtocol::Sixel {
        options.pixel_width = Some(avail_cols * cell_w);
        options.pixel_height = Some(avail_rows * cell_h);
        return;
    }
    let (width, height) =
        fit_terminal_cells(image_w, image_h, avail_cols, avail_rows, cell_w, cell_h);
    options.width = width;
    options.height = height;
}

/// Cell size in pixels, which cell-addressed protocols need to count cells.
fn cell_pixels(cols: u16, rows: u16) -> Option<(u32, u32)> {
    let (px_w, px_h) = detect_terminal_pixels()?;
    Some((
        (px_w / u32::from(cols)).max(1),
        (px_h / u32::from(rows)).max(1),
    ))
}
