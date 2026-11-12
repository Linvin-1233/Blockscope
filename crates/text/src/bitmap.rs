use crate::font::Glyph;
use crate::util::strip_namespace;
use blockscope_material::{AssetSource, TextureSet};
use serde_json::Value;
use std::collections::HashMap;

pub(crate) fn load_bitmap_provider(
    entry: &Value,
    source: &AssetSource,
    textures: &mut TextureSet,
) -> Option<HashMap<char, Glyph>> {
    let file = entry.get("file")?.as_str()?;
    let ascent = entry.get("ascent").and_then(Value::as_i64).unwrap_or(7) as f32;
    let height = entry.get("height").and_then(Value::as_i64).unwrap_or(8) as f32;
    let rows = entry
        .get("chars")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    if rows.is_empty() {
        return Some(HashMap::new());
    }

    let path = strip_namespace(file);
    let path = path.strip_suffix(".png").unwrap_or(path);
    let Some(texture_id) = textures.load(source, path) else {
        // TextureSet counts the missing texture; the renderer adds that
        // counter to the font diagnostics.
        return Some(HashMap::new());
    };
    let texture = textures.get(texture_id)?;
    let columns = rows
        .iter()
        .map(|row| row.chars().count())
        .max()
        .unwrap_or(0);
    if columns == 0 {
        return Some(HashMap::new());
    }
    let cell_width = texture.width as f32 / columns as f32;
    let cell_height = texture.height as f32 / rows.len() as f32;
    if cell_width <= 0.0 || cell_height <= 0.0 {
        return Some(HashMap::new());
    }
    let scale = height / cell_height;

    let mut glyphs = HashMap::new();
    for (row, chars) in rows.iter().enumerate() {
        for (column, character) in chars.chars().enumerate() {
            if character == '\0' {
                continue;
            }
            let Some(actual_width) = glyph_width(texture, column, row, cell_width, cell_height)
            else {
                continue;
            };
            if actual_width == 0 {
                continue;
            }
            let width = actual_width as f32 * scale;
            // Vanilla rounds the source width after scaling, then adds one
            // pixel of tracking before converting to an integer advance.
            let advance = (0.5 + actual_width as f32 * scale).floor() + 1.0;
            let u0 = (column as f32 * cell_width) / texture.width as f32;
            let u1 = (column as f32 * cell_width + actual_width as f32) / texture.width as f32;
            let v0 = (row as f32 * cell_height) / texture.height as f32;
            let v1 = (row as f32 * cell_height + cell_height) / texture.height as f32;
            glyphs.insert(
                character,
                Glyph {
                    advance,
                    ascent,
                    width,
                    height,
                    scale: 1.0,
                    texture: Some(texture_id),
                    uv: [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
                    runs: Vec::new(),
                    bold_offset: 1.0,
                    shadow_offset: 1.0,
                    translucent: false,
                },
            );
        }
    }
    Some(glyphs)
}

fn glyph_width(
    texture: &blockscope_material::Texture,
    column: usize,
    row: usize,
    cell_width: f32,
    cell_height: f32,
) -> Option<usize> {
    let start_x = (column as f32 * cell_width) as usize;
    let start_y = (row as f32 * cell_height) as usize;
    let width = cell_width as usize;
    let height = cell_height as usize;
    let image_width = texture.width as usize;

    for x in (0..width).rev() {
        for y in 0..height {
            let index = ((start_y + y) * image_width + start_x + x) * 4;
            if texture.rgba.get(index + 3).copied().unwrap_or(0) > 0 {
                return Some(x + 1);
            }
        }
    }
    Some(0)
}
