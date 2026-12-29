use crate::component::{StyledRun, TextComponent, flatten};
use crate::diagnostics::TextDiagnostics;
use crate::font::{FontSet, Glyph};
use crate::style::{DEFAULT_FONT, TextAlignment, TextOptions, TextStyle};
use blockscope_mesh::{RenderLayer, Rgba};
use std::collections::HashMap;
use std::sync::Arc;

const LINE_HEIGHT: f32 = 9.0;

#[derive(Debug, Clone, PartialEq)]
pub struct TextQuad {
    /// Top-left, top-right, bottom-right, bottom-left in text-local pixels.
    pub vertices: [[f32; 2]; 4],
    pub uv: [[f32; 2]; 4],
    pub texture: u16,
    pub tint: Rgba,
    pub layer: RenderLayer,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    pub x: f32,
    pub y: f32,
    pub width: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextLayout {
    pub width: f32,
    pub height: f32,
    pub lines: Vec<TextLine>,
    pub quads: Vec<TextQuad>,
    pub diagnostics: TextDiagnostics,
}

pub(crate) fn layout<E>(
    fonts: &HashMap<String, Arc<FontSet>>,
    white_texture: u16,
    missing_texture: u16,
    component: &TextComponent,
    options: &TextOptions,
    line_limit: Option<usize>,
    mut emit: impl FnMut(&mut TextLayout, TextQuad) -> Result<(), E>,
) -> Result<TextLayout, E> {
    let mut diagnostics = TextDiagnostics::default();
    let mut runs = Vec::new();
    flatten(component, &mut runs, &mut diagnostics);

    let fallback = missing_glyph(missing_texture);
    let placements = build_placements(fonts, &fallback, &runs, options, &mut diagnostics);
    let mut wrapped = wrap(placements, options.line_width);
    if let Some(limit) = line_limit {
        wrapped.truncate(limit);
    }
    // Vanilla aligns each line against the widest line of the block, not the
    // wrap width, so the widths are measured before any line is placed.
    let widths: Vec<f32> = wrapped
        .iter()
        .map(|placements| line_width(placements))
        .collect();
    let max_width = widths.iter().copied().fold(0.0f32, f32::max);
    let mut lines = Vec::with_capacity(wrapped.len());

    for (line_index, width) in widths.into_iter().enumerate() {
        let line_x = match options.alignment {
            TextAlignment::Left => 0.0,
            TextAlignment::Center => (max_width - width).max(0.0) / 2.0,
            TextAlignment::Right => (max_width - width).max(0.0),
        };
        let line_y = line_index as f32 * LINE_HEIGHT;
        lines.push(TextLine {
            x: line_x,
            y: line_y,
            width,
        });
    }

    let height = lines.len() as f32 * LINE_HEIGHT;
    let mut layout = TextLayout {
        width: max_width,
        height,
        lines,
        quads: Vec::new(),
        diagnostics,
    };
    if let Some(background) = options.background
        && background.a > 0
    {
        let background = with_opacity(background, options.opacity);
        let left = layout
            .lines
            .iter()
            .filter(|line| line.width > 0.0)
            .map(|line| line.x)
            .fold(f32::INFINITY, f32::min);
        let right = layout
            .lines
            .iter()
            .filter(|line| line.width > 0.0)
            .map(|line| line.x + line.width)
            .fold(f32::NEG_INFINITY, f32::max);
        if right > left && height > 0.0 && background.a > 0 {
            // Vanilla pads the background one pixel past the glyph bounds on
            // every side.
            emit(
                &mut layout,
                rect_quad(
                    left - 1.0,
                    -1.0,
                    right - left + 2.0,
                    height + 1.0,
                    white_texture,
                    background,
                    RenderLayer::Translucent,
                    0.0,
                ),
            )?;
        }
    }

    for (index, placements) in wrapped.into_iter().enumerate() {
        let TextLine {
            x: mut cursor, y, ..
        } = layout.lines[index];
        for placement in placements {
            if !placement.glyph.is_empty() {
                emit_placement(
                    &mut |quad| emit(&mut layout, quad),
                    white_texture,
                    placement.glyph,
                    placement.style,
                    cursor,
                    y,
                    options,
                )?;
                layout.diagnostics.glyphs_rendered += 1;
            }
            cursor += placement.advance;
        }
    }
    Ok(layout)
}

pub(crate) fn uses_unavailable_font(
    fonts: &HashMap<String, Arc<FontSet>>,
    component: &TextComponent,
    options: &TextOptions,
) -> bool {
    let mut runs = Vec::new();
    flatten(component, &mut runs, &mut TextDiagnostics::default());
    let option_font = crate::font::normalize_font_id(&options.font);
    runs.iter().any(|run| {
        !fonts.contains_key(requested_font(&run.style, &option_font))
            && run.text.chars().any(|character| character != '\n')
    })
}

fn requested_font<'a>(style: &'a TextStyle, option_font: &'a str) -> &'a str {
    // The base option only replaces the implicit default.
    if style.font == DEFAULT_FONT {
        option_font
    } else {
        &style.font
    }
}

struct Placement<'a> {
    glyph: &'a Glyph,
    style: &'a TextStyle,
    advance: f32,
    space: bool,
    newline: bool,
}

fn build_placements<'a>(
    fonts: &'a HashMap<String, Arc<FontSet>>,
    fallback: &'a Glyph,
    runs: &'a [StyledRun],
    options: &TextOptions,
    diagnostics: &mut TextDiagnostics,
) -> Vec<Placement<'a>> {
    let default_font = fonts.get(DEFAULT_FONT);
    let option_font = crate::font::normalize_font_id(&options.font);
    let mut placements = Vec::new();

    for run in runs {
        let font = fonts
            .get(requested_font(&run.style, &option_font))
            .or_else(|| fonts.get(&run.style.font))
            .or(default_font);
        for character in run.text.chars() {
            if character == '\n' {
                placements.push(Placement {
                    glyph: fallback,
                    style: &run.style,
                    advance: 0.0,
                    space: false,
                    newline: true,
                });
                continue;
            }
            let character = if run.style.obfuscated && !character.is_whitespace() {
                diagnostics.obfuscated_replacements += 1;
                '?'
            } else {
                character
            };
            let direct = font.and_then(|font| font.glyph(character));
            if direct.is_none() {
                diagnostics.missing_glyphs += 1;
            }
            let glyph = direct
                .or_else(|| default_font.and_then(|font| font.glyph('?')))
                .unwrap_or(fallback);
            placements.push(Placement {
                advance: glyph.advance,
                glyph,
                style: &run.style,
                space: character.is_whitespace(),
                newline: false,
            });
        }
    }
    placements
}

fn line_width(placements: &[Placement<'_>]) -> f32 {
    placements
        .iter()
        .rev()
        .skip_while(|placement| placement.space)
        .map(|placement| placement.advance)
        .sum()
}

fn wrap(placements: Vec<Placement<'_>>, line_width: f32) -> Vec<Vec<Placement<'_>>> {
    let line_width = line_width.max(1.0);
    let mut lines = Vec::new();
    let mut line: Vec<Placement<'_>> = Vec::new();
    let mut width = 0.0f32;
    let mut last_space = None;

    for placement in placements {
        if placement.newline {
            lines.push(std::mem::take(&mut line));
            width = 0.0;
            last_space = None;
            continue;
        }

        if width + placement.advance > line_width && !line.is_empty() {
            if let Some(index) = last_space {
                let rest = line.split_off(index + 1);
                lines.push(line);
                line = rest;
                width = line.iter().map(|item| item.advance).sum();
                last_space = line.iter().rposition(|item| item.space);
            } else {
                lines.push(std::mem::take(&mut line));
                width = 0.0;
                last_space = None;
            }
        }

        width += placement.advance;
        if placement.space {
            last_space = Some(line.len());
        }
        line.push(placement);
    }

    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

fn emit_placement<E>(
    emit: &mut impl FnMut(TextQuad) -> Result<(), E>,
    white_texture: u16,
    glyph: &Glyph,
    style: &TextStyle,
    x: f32,
    line_y: f32,
    options: &TextOptions,
) -> Result<(), E> {
    let y = line_y + (7.0 - glyph.ascent);
    let tint = with_opacity(style.color, options.opacity);
    let layer = if options.see_through || glyph.translucent || tint.a < 255 {
        RenderLayer::Translucent
    } else {
        RenderLayer::Cutout
    };
    let shear = if style.italic {
        glyph.height * 0.25
    } else {
        0.0
    };
    let shadow_tint = Rgba::new(tint.r / 4, tint.g / 4, tint.b / 4, tint.a);

    emit_glyph(emit, white_texture, glyph, x, y, shear, tint, layer)?;

    if options.shadow {
        emit_glyph(
            emit,
            white_texture,
            glyph,
            x + glyph.shadow_offset,
            y + glyph.shadow_offset,
            shear,
            shadow_tint,
            layer,
        )?;
    }
    if style.bold {
        emit_glyph(
            emit,
            white_texture,
            glyph,
            x + glyph.bold_offset,
            y,
            shear,
            tint,
            layer,
        )?;
    }
    if style.underlined {
        emit(rect_quad(
            x,
            line_y + 8.0,
            glyph.advance,
            1.0,
            white_texture,
            tint,
            layer,
            0.0,
        ))?;
    }
    if style.strikethrough {
        emit(rect_quad(
            x,
            line_y + 3.5,
            glyph.advance,
            1.0,
            white_texture,
            tint,
            layer,
            0.0,
        ))?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_glyph<E>(
    emit: &mut impl FnMut(TextQuad) -> Result<(), E>,
    white_texture: u16,
    glyph: &Glyph,
    x: f32,
    y: f32,
    shear: f32,
    tint: Rgba,
    layer: RenderLayer,
) -> Result<(), E> {
    if let Some(texture) = glyph.texture {
        return emit(TextQuad {
            vertices: [
                [x + shear, y],
                [x + glyph.width + shear, y],
                [x + glyph.width, y + glyph.height],
                [x, y + glyph.height],
            ],
            uv: glyph.uv,
            texture,
            tint,
            layer,
        });
    }

    for run in &glyph.runs {
        let left = x + run.x * glyph.scale;
        let top = y + run.y * glyph.scale;
        let width = run.width * glyph.scale;
        let height = run.height * glyph.scale;
        emit(TextQuad {
            vertices: [
                [left + shear, top],
                [left + width + shear, top],
                [left + width, top + height],
                [left, top + height],
            ],
            uv: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            texture: white_texture,
            tint,
            layer,
        })?;
    }
    Ok(())
}

fn missing_glyph(texture: u16) -> Glyph {
    Glyph {
        advance: 6.0,
        ascent: 7.0,
        width: 5.0,
        height: 8.0,
        scale: 1.0,
        texture: Some(texture),
        uv: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        runs: Vec::new(),
        bold_offset: 1.0,
        shadow_offset: 1.0,
        translucent: true,
    }
}

#[allow(clippy::too_many_arguments)]
fn rect_quad(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    texture: u16,
    tint: Rgba,
    layer: RenderLayer,
    shear: f32,
) -> TextQuad {
    TextQuad {
        vertices: [
            [x + shear, y],
            [x + width + shear, y],
            [x + width, y + height],
            [x, y + height],
        ],
        uv: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        texture,
        tint,
        layer,
    }
}

fn with_opacity(color: Rgba, opacity: f32) -> Rgba {
    let opacity = opacity.clamp(0.0, 1.0);
    Rgba::new(
        color.r,
        color.g,
        color.b,
        (f32::from(color.a) * opacity).round() as u8,
    )
}
