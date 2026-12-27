use blockscope_material::{AssetSource, TextureSet};
use serde_json::Value;
use std::collections::HashMap;

const MASKS: [&str; 4] = [
    "trims/items/helmet_trim",
    "trims/items/chestplate_trim",
    "trims/items/leggings_trim",
    "trims/items/boots_trim",
];
const MAX_ATLAS_BYTES: usize = 256 * 1024;
const MAX_PALETTE_COLORS: usize = 256;
const MAX_TRIM_DIMENSION: u32 = 256;

#[derive(Default)]
pub(crate) struct TrimTextures {
    atlas: Option<HashMap<String, Recipe>>,
    inputs: TextureSet,
    ids: HashMap<String, Option<u16>>,
}

struct Recipe {
    mask: &'static str,
    key: String,
    palette: String,
}

impl TrimTextures {
    pub(crate) fn load(
        &mut self,
        source: &AssetSource,
        textures: &mut TextureSet,
        path: &str,
    ) -> Option<u16> {
        let name = texture_name(path);
        if !name.starts_with("trims/items/") {
            return textures.load(source, path);
        }
        source.check_texture_budget().ok()?;
        if let Some(id) = self.ids.get(name) {
            return *id;
        }
        let atlas = self.atlas.get_or_insert_with(|| read_atlas(source));
        let Some(recipe) = atlas.get(name) else {
            return textures.load(source, path);
        };
        // A literal sprite from any layer wins, including an invalid override
        // that must still produce the ordinary missing-texture diagnostic.
        let generated = if matches!(
            source.read(&format!("assets/minecraft/textures/{name}.png")),
            Ok(None)
        ) {
            generate(source, &mut self.inputs, textures, recipe)
        } else {
            None
        };
        let id = generated.or_else(|| textures.load(source, path));
        // A scoped budget failure must not poison a later preparation.
        if source.check_texture_budget().is_ok() {
            self.ids.insert(name.to_string(), id);
        }
        id
    }
}

fn read_atlas(source: &AssetSource) -> HashMap<String, Recipe> {
    let mut recipes = HashMap::new();
    // Item sprites lived in the blocks atlas before the separate items atlas.
    for atlas in ["blocks", "items"] {
        let Ok(Some(bytes)) = source.read(&format!("assets/minecraft/atlases/{atlas}.json")) else {
            continue;
        };
        if bytes.len() > MAX_ATLAS_BYTES {
            continue;
        }
        let Ok(json) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        let Some(sources) = json.get("sources").and_then(Value::as_array) else {
            continue;
        };
        for entry in sources {
            let kind = entry.get("type").and_then(Value::as_str).map(texture_name);
            if kind != Some("paletted_permutations")
                || entry
                    .get("separator")
                    .is_some_and(|value| value.as_str() != Some("_"))
            {
                continue;
            }
            let Some(key) = entry.get("palette_key").and_then(palette_path) else {
                continue;
            };
            let Some(permutations) = entry.get("permutations").and_then(Value::as_object) else {
                continue;
            };
            let Some(textures) = entry.get("textures").and_then(Value::as_array) else {
                continue;
            };
            for mask in MASKS {
                if !textures
                    .iter()
                    .filter_map(Value::as_str)
                    .map(texture_name)
                    .any(|candidate| candidate == mask)
                {
                    continue;
                }
                for (suffix, palette) in permutations {
                    let Some(palette) = palette_path(palette) else {
                        continue;
                    };
                    if !valid_name(suffix) {
                        continue;
                    }
                    recipes.insert(
                        format!("{mask}_{suffix}"),
                        Recipe {
                            mask,
                            key: key.clone(),
                            palette,
                        },
                    );
                }
            }
        }
    }
    recipes
}

fn texture_name(path: &str) -> &str {
    let path = path.strip_prefix("minecraft:").unwrap_or(path);
    path.strip_prefix("textures/").unwrap_or(path)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

fn palette_path(value: &Value) -> Option<String> {
    let id = value.as_str()?;
    let legacy = texture_name(id);
    if legacy
        .strip_prefix("trims/color_palettes/")
        .is_some_and(valid_name)
    {
        return Some(legacy.to_string());
    }

    // Legacy atlases name texture paths directly. The 26.3 palette loader
    // resolves palette IDs under textures/palettes in their own namespace.
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    Some(format!("{namespace}:palettes/{path}"))
}

fn generate(
    source: &AssetSource,
    inputs: &mut TextureSet,
    textures: &mut TextureSet,
    recipe: &Recipe,
) -> Option<u16> {
    let key = inputs.load(source, &recipe.key)?;
    let palette = inputs.load(source, &recipe.palette)?;
    let mask = inputs.load(source, recipe.mask)?;
    let keys = inputs.get(key)?.rgba.as_chunks::<4>().0;
    let colors = inputs.get(palette)?.rgba.as_chunks::<4>().0;
    let mask = inputs.get(mask)?;
    if keys.len() != colors.len()
        || keys.len() > MAX_PALETTE_COLORS
        || mask.width > MAX_TRIM_DIMENSION
        || mask.height > MAX_TRIM_DIMENSION
    {
        return None;
    }

    let mapping: HashMap<_, _> = keys
        .iter()
        .zip(colors)
        .filter(|(key, _)| key[3] != 0)
        .map(|(&[r, g, b, _], &color)| ([r, g, b], color))
        .collect();
    // A public item model builder can supply an unbound destination set.
    // Charge this allocation to the given source before sharing its pixels.
    let mut generated = TextureSet::for_source(source);
    let id = generated.insert_generated_rgba(mask.width, mask.height, || {
        let mut rgba = mask.rgba.clone();
        for pixel in rgba.as_chunks_mut::<4>().0 {
            let [r, g, b, alpha] = *pixel;
            if alpha != 0
                && let Some(&[red, green, blue, opacity]) = mapping.get(&[r, g, b])
            {
                *pixel = [
                    red,
                    green,
                    blue,
                    (u16::from(alpha) * u16::from(opacity) / 255) as u8,
                ];
            }
        }
        rgba
    })?;
    textures.append_texture(&generated, id)
}
