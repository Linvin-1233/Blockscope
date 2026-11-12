use crate::bitmap::load_bitmap_provider;
use crate::diagnostics::TextDiagnostics;
use crate::error::{TextError, TextErrorCode};
use crate::style::DEFAULT_FONT;
use crate::unihex::{UnihexOverride, load_unihex_provider};
use crate::util::strip_namespace;
use blockscope_material::{AssetSource, TextureSet};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FontOptions {
    pub uniform: bool,
    pub jp: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GlyphRun {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    pub advance: f32,
    pub ascent: f32,
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub texture: Option<u16>,
    pub uv: [[f32; 2]; 4],
    pub runs: Vec<GlyphRun>,
    pub bold_offset: f32,
    pub shadow_offset: f32,
    /// Generated placeholder glyphs need blending even when the text is cutout.
    pub translucent: bool,
}

impl Glyph {
    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || (self.texture.is_none() && self.runs.is_empty())
    }
}

#[derive(Debug, Clone)]
pub struct FontSet {
    pub id: String,
    providers: Vec<Provider>,
}

#[derive(Debug, Clone)]
enum Provider {
    Space(HashMap<char, Glyph>),
    Bitmap(HashMap<char, Glyph>),
    Unihex(HashMap<char, Glyph>),
}

impl FontSet {
    pub fn glyph(&self, character: char) -> Option<&Glyph> {
        self.providers.iter().find_map(|provider| match provider {
            Provider::Space(glyphs) | Provider::Bitmap(glyphs) | Provider::Unihex(glyphs) => {
                glyphs.get(&character)
            }
        })
    }

    pub fn has_glyph(&self, character: char) -> bool {
        self.glyph(character).is_some()
    }
}

pub fn load_font(
    id: &str,
    options: FontOptions,
    source: &AssetSource,
    textures: &mut TextureSet,
    diagnostics: &mut TextDiagnostics,
) -> Result<FontSet, TextError> {
    let id = normalize_font_id(id);
    let mut visited = HashSet::new();
    let providers = load_providers(&id, options, source, textures, diagnostics, &mut visited)?;
    diagnostics.fonts_loaded += 1;
    Ok(FontSet { id, providers })
}

fn load_providers(
    id: &str,
    options: FontOptions,
    source: &AssetSource,
    textures: &mut TextureSet,
    diagnostics: &mut TextDiagnostics,
    visited: &mut HashSet<String>,
) -> Result<Vec<Provider>, TextError> {
    let id = normalize_font_id(id);
    if !visited.insert(id.clone()) {
        diagnostics.font_errors += 1;
        return Ok(Vec::new());
    }

    let path = format!("assets/minecraft/font/{}.json", strip_namespace(&id));
    let bytes = source
        .read(&path)
        .map_err(|error| TextError::new(TextErrorCode::AssetRead, format!("{path}: {error}")))?;
    let Some(bytes) = bytes else {
        return Err(TextError::new(
            TextErrorCode::FontNotFound,
            format!("font '{id}' was not found at {path}"),
        ));
    };
    let json: Value = serde_json::from_slice(&bytes)
        .map_err(|error| TextError::new(TextErrorCode::FontInvalid, format!("{path}: {error}")))?;

    let mut providers = Vec::new();
    let Some(entries) = json.get("providers").and_then(Value::as_array) else {
        return Err(TextError::new(
            TextErrorCode::FontInvalid,
            format!("{path} has no providers array"),
        ));
    };

    for entry in entries {
        if !filter_allows(entry, options) {
            continue;
        }
        let provider_type = entry.get("type").and_then(Value::as_str).unwrap_or("");
        match provider_type {
            "reference" => {
                let Some(reference) = entry.get("id").and_then(Value::as_str) else {
                    diagnostics.font_errors += 1;
                    continue;
                };
                match load_providers(reference, options, source, textures, diagnostics, visited) {
                    Ok(mut referenced) => providers.append(&mut referenced),
                    Err(_) => diagnostics.font_errors += 1,
                }
            }
            "space" => {
                if let Some(glyphs) = load_space_provider(entry) {
                    providers.push(Provider::Space(glyphs));
                } else {
                    diagnostics.font_errors += 1;
                }
            }
            "bitmap" => {
                if let Some(glyphs) = load_bitmap_provider(entry, source, textures) {
                    providers.push(Provider::Bitmap(glyphs));
                } else {
                    diagnostics.font_errors += 1;
                }
            }
            "unihex" => {
                if let Some(glyphs) = load_unihex(entry, source, diagnostics) {
                    providers.push(Provider::Unihex(glyphs));
                } else {
                    diagnostics.font_errors += 1;
                }
            }
            _ => diagnostics.unsupported_providers += 1,
        }
    }

    Ok(providers)
}

fn load_space_provider(entry: &Value) -> Option<HashMap<char, Glyph>> {
    let advances = entry.get("advances")?.as_object()?;
    let mut glyphs = HashMap::new();
    for (key, value) in advances {
        let character = key.chars().next()?;
        let advance = value.as_f64()?.max(0.0) as f32;
        glyphs.insert(
            character,
            Glyph {
                advance,
                ascent: 7.0,
                width: 0.0,
                height: 0.0,
                scale: 1.0,
                texture: None,
                uv: [[0.0; 2]; 4],
                runs: Vec::new(),
                bold_offset: 1.0,
                shadow_offset: 1.0,
                translucent: false,
            },
        );
    }
    Some(glyphs)
}

fn load_unihex(
    entry: &Value,
    source: &AssetSource,
    diagnostics: &mut TextDiagnostics,
) -> Option<HashMap<char, Glyph>> {
    let hex_file = entry.get("hex_file")?.as_str()?;
    let overrides = entry
        .get("size_overrides")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let from = item.get("from")?.as_str()?.chars().next()?;
                    let to = item.get("to")?.as_str()?.chars().next()?;
                    let left = item.get("left")?.as_i64()? as i32;
                    let right = item.get("right")?.as_i64()? as i32;
                    Some(UnihexOverride {
                        from,
                        to,
                        left,
                        right,
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Some(load_unihex_provider(
        source,
        hex_file,
        &overrides,
        diagnostics,
    ))
}

fn filter_allows(entry: &Value, options: FontOptions) -> bool {
    let Some(filter) = entry.get("filter").and_then(Value::as_object) else {
        return true;
    };
    if let Some(uniform) = filter.get("uniform").and_then(Value::as_bool)
        && uniform != options.uniform
    {
        return false;
    }
    if let Some(jp) = filter.get("jp").and_then(Value::as_bool)
        && jp != options.jp
    {
        return false;
    }
    true
}

pub fn normalize_font_id(id: &str) -> String {
    if id.contains(':') {
        id.to_string()
    } else if id == "default" {
        DEFAULT_FONT.to_string()
    } else {
        format!("minecraft:{id}")
    }
}
