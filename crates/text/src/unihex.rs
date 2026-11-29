use crate::diagnostics::TextDiagnostics;
use crate::font::{Glyph, GlyphRun};
use crate::util::strip_namespace;
use blockscope_material::AssetSource;
use std::collections::HashMap;
use std::io::{Cursor, Read};
use zip::ZipArchive;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnihexOverride {
    pub from: char,
    pub to: char,
    pub left: i32,
    pub right: i32,
}

pub(crate) fn load_unihex_provider(
    source: &AssetSource,
    hex_file: &str,
    overrides: &[UnihexOverride],
    diagnostics: &mut TextDiagnostics,
) -> HashMap<char, Glyph> {
    let path = format!("assets/minecraft/{}", strip_namespace(hex_file));
    let bytes = match source.read(&path) {
        Ok(Some(bytes)) => bytes,
        _ => {
            diagnostics.missing_textures += 1;
            return HashMap::new();
        }
    };
    let mut archive = match ZipArchive::new(Cursor::new(bytes)) {
        Ok(archive) => archive,
        Err(_) => {
            diagnostics.font_errors += 1;
            return HashMap::new();
        }
    };

    let mut glyphs = HashMap::new();
    for index in 0..archive.len() {
        let mut file = match archive.by_index(index) {
            Ok(file) => file,
            Err(_) => continue,
        };
        let name = match file.name() {
            Ok(name) => name.to_string(),
            Err(_) => continue,
        };
        if !name.ends_with(".hex") || name.contains('/') {
            continue;
        }
        let mut text = String::new();
        if file.read_to_string(&mut text).is_err() {
            diagnostics.font_errors += 1;
            continue;
        }
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((codepoint, data)) = line.split_once(':') else {
                diagnostics.font_errors += 1;
                continue;
            };
            let Ok(codepoint) = u32::from_str_radix(codepoint, 16) else {
                diagnostics.font_errors += 1;
                continue;
            };
            let Some(character) = char::from_u32(codepoint) else {
                continue;
            };
            let Some(glyph) = parse_glyph(character, data, overrides) else {
                diagnostics.font_errors += 1;
                continue;
            };
            glyphs.insert(character, glyph);
        }
    }

    glyphs
}

fn parse_glyph(character: char, data: &str, overrides: &[UnihexOverride]) -> Option<Glyph> {
    if data.is_empty() || !data.chars().all(|value| value.is_ascii_hexdigit()) {
        return None;
    }
    let width = data.len() / 4;
    if width == 0 || !data.len().is_multiple_of(4) {
        return None;
    }

    let mut bits = Vec::with_capacity(width * 16);
    for value in data.chars() {
        let value = value.to_digit(16)? as u8;
        for bit in (0..4).rev() {
            bits.push((value >> bit) & 1 == 1);
        }
    }
    if bits.len() != width * 16 {
        return None;
    }

    let (left, right) = overrides
        .iter()
        .find(|range| character >= range.from && character <= range.to)
        .map(|range| {
            (
                range.left.clamp(0, width as i32 - 1) as usize,
                range.right.clamp(0, width as i32 - 1) as usize,
            )
        })
        .unwrap_or((0, width - 1));

    let clipped_width = right - left + 1;
    let mut runs = Vec::new();
    for y in 0..16 {
        let mut x = left;
        while x <= right {
            if !bits[y * width + x] {
                x += 1;
                continue;
            }
            let start = x;
            while x <= right && bits[y * width + x] {
                x += 1;
            }
            runs.push(GlyphRun {
                x: (start - left) as f32,
                y: y as f32,
                width: (x - start) as f32,
                height: 1.0,
            });
        }
    }

    Some(Glyph {
        advance: clipped_width as f32 / 2.0 + 1.0,
        ascent: 7.0,
        width: clipped_width as f32 / 2.0,
        height: 8.0,
        scale: 0.5,
        texture: None,
        uv: [[0.0; 2]; 4],
        runs,
        bold_offset: 0.5,
        shadow_offset: 0.5,
        translucent: false,
    })
}
