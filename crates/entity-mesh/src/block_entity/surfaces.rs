use super::*;
use blockscope_material::{MaterialErrorCode, MaterialKind, MaterialSnapshot};
use blockscope_mesh::{EndPortalSurface, Rgba};

// Keep the resolved slots, not a copy of the model's faces or an open asset source.
#[derive(Clone, Copy)]
pub(super) enum Layer {
    Banner {
        index: usize,
        texture: u16,
        color: Rgba,
    },
    Pot {
        index: usize,
        texture: u16,
    },
    Skull {
        texture: u16,
        translucent: bool,
    },
}

pub(super) fn emit(output: &mut DetailOutput, state: &BlockStateKey, layers: &[Layer]) {
    if layers.is_empty() {
        return;
    }
    let Some(geometry) = blockscope_mesh::block_entity_geometry(state) else {
        return;
    };
    for &layer in layers {
        let (slot, texture, separation, color) = match layer {
            Layer::Banner {
                index,
                texture,
                color,
            } => {
                // Ordered decals need a nonzero separation in the CPU depth buffer.
                (1, texture, (index as f64 + 1.0) / 65536.0, Some(color))
            }
            Layer::Pot { index, texture } => ((index + 1) as u16, texture, 1.0 / 65536.0, None),
            Layer::Skull {
                texture,
                translucent,
            } => {
                let mut quads = model_quads(&geometry.model, texture, Transform::IDENTITY);
                if translucent {
                    for quad in &mut quads {
                        quad.layer = RenderLayer::Translucent;
                    }
                }
                output.quads.extend(quads);
                output.replaces_base = !geometry.model.quads.is_empty();
                continue;
            }
        };
        for model in geometry.model.quads.iter().filter(|q| q.texture == slot) {
            let mut q = EntityQuad::from_model_quad(model, 1.0 / 16.0, RenderLayer::Cutout);
            q.texture = texture;
            if let Some(color) = color {
                q.color = color.to_array();
                q.layer = RenderLayer::Cutout;
                q.shade = false;
            }
            for p in &mut q.positions {
                for (axis, coordinate) in p.iter_mut().enumerate() {
                    *coordinate += q.normal[axis] * separation;
                }
            }
            output.quads.push(q);
        }
    }
}

pub(super) fn prepare(
    source: &AssetSource,
    textures: &mut TextureSet,
    state: &BlockStateKey,
    data: &NbtCompound,
    version: i32,
    visible: bool,
) -> (DetailOutput, Vec<Layer>) {
    let mut output = DetailOutput::new(visible);
    let mut layers = Vec::new();
    let n = name(state);
    if n == "beacon" {
        output.diagnostic(
            MISSING_CONTEXT,
            "Levels: beacon beam requires pyramid and sky visibility from the source world",
        );
    }
    if n.ends_with("_banner") {
        banner(&mut output, source, textures, &mut layers, data, version);
    }
    if n == "decorated_pot" {
        pot(&mut output, source, textures, &mut layers, data, version);
    }
    if matches!(n, "player_head" | "player_wall_head") {
        skull(&mut output, source, textures, &mut layers, data, version);
    }
    if n == "lectern" {
        let saved = compound(data.get("Book"));
        let has_book = saved.and_then(|b| string(b.get("id"))).is_some_and(|id| {
            matches!(
                id,
                "minecraft:written_book"
                    | "minecraft:writable_book"
                    | "written_book"
                    | "writable_book"
            )
        }) && saved
            .and_then(|b| integer(b.get("count").or_else(|| b.get("Count"))))
            .is_none_or(|n| n > 0);
        let visible = state
            .properties
            .get("has_book")
            .is_some_and(|b| b == "true");
        if visible != has_book {
            output.diagnostic(INVALID_STATE, "Book: saved stack and has_book block state disagree; renderer follows the saved block state");
        }
    }
    if EndPortalSurface::from_state(state) == Some(EndPortalSurface::Gateway) {
        diagnose_gateway_beam(&mut output, data, version);
    }
    emit(&mut output, state, &layers);
    (output, layers)
}

fn diagnose_gateway_beam(output: &mut DetailOutput, data: &NbtCompound, version: i32) {
    // In these releases vanilla saves Age as a long, spawns for 200 ticks,
    // and starts a newly loaded gateway with no persisted cooldown.
    const VERIFIED_VERSIONS: &[i32] = &[
        3463, 3465, 3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438,
        4440, 4554, 4556, 4671, 4786, 4788, 4790, 4903, 5023,
    ];
    let (code, message) = match data.get("Age") {
        None => (MISSING_CONTEXT, "gateway beam: saved Age is missing"),
        Some(NbtValue::Long(_)) if !VERIFIED_VERSIONS.contains(&version) => (
            MISSING_CONTEXT,
            "gateway beam: saved Age semantics are unverified for this data version",
        ),
        Some(NbtValue::Long(age)) if *age < 200 => (
            MISSING_CONTEXT,
            "gateway beam: spawn effect requires live world timing and height",
        ),
        Some(NbtValue::Long(_)) => return,
        Some(_) => (INVALID_STATE, "gateway beam: Age must be an NBT long"),
    };
    output.diagnostic(code, message);
}

pub(super) fn diagnose_portal(
    output: &mut DetailOutput,
    source: &AssetSource,
    textures: &mut TextureSet,
    state: &BlockStateKey,
) -> Result<(), EntityMeshError> {
    let Some(portal) = EndPortalSurface::from_state(state) else {
        return Ok(());
    };
    let gateway = portal == EndPortalSurface::Gateway;
    // Base textures are already in this set. Reuse their IDs and cached misses.
    if let Err(error) = textures.load_portal_effect(source, gateway) {
        if error.code == MaterialErrorCode::AssetLimit {
            return Err(EntityMeshError::limit(error.message));
        }
        output.diagnostic(
            MISSING_TEXTURE,
            format!("portal surface: {}", error.message),
        );
    }
    Ok(())
}

pub(super) fn missing_static_skull_atlas(
    state: &BlockStateKey,
    materials: &MaterialSnapshot,
) -> Option<String> {
    let n = name(state);
    if matches!(n, "player_head" | "player_wall_head")
        || !(n.ends_with("_head") || n.ends_with("_skull"))
    {
        return None;
    }
    let info = materials.info_for(state)?;
    if info.kind != MaterialKind::Fallback || info.textured {
        return None;
    }
    let atlas = blockscope_mesh::block_entity_geometry(state)?
        .textures
        .into_iter()
        .next()?
        .path;
    materials
        .textures()
        .missing_paths()
        .contains(&atlas)
        .then_some(atlas)
}

fn banner(
    output: &mut DetailOutput,
    source: &AssetSource,
    textures: &mut TextureSet,
    layers: &mut Vec<Layer>,
    data: &NbtCompound,
    version: i32,
) {
    let modern = data.get("patterns");
    let value = modern.or_else(|| data.get("Patterns"));
    let Some(value) = value else {
        return;
    };
    let NbtValue::List(list) = value else {
        output.diagnostic(INVALID_STATE, "patterns: expected an ordered list");
        return;
    };
    for (index, value) in list.values.iter().take(16).enumerate() {
        let Some(layer) = compound(Some(value)) else {
            output.diagnostic(
                INVALID_STATE,
                format!("patterns[{index}]: expected compound"),
            );
            continue;
        };
        let pattern = string(layer.get("pattern").or_else(|| layer.get("Pattern")));
        let Some(pattern) = pattern else {
            output.diagnostic(
                INVALID_STATE,
                format!("patterns[{index}].pattern: missing identifier"),
            );
            continue;
        };
        let pattern = if modern.is_some() {
            Some(pattern)
        } else {
            legacy_pattern(pattern)
        };
        let Some(pattern) = pattern else {
            output.diagnostic(
                UNKNOWN_PATTERN,
                format!("patterns[{index}].Pattern: unknown legacy pattern"),
            );
            continue;
        };
        let color = layer.get("color").or_else(|| layer.get("Color"));
        let color = string(color)
            .and_then(dye_index)
            .or_else(|| {
                integer(color)
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|n| *n < 16)
            })
            .or_else(|| (modern.is_none() && color.is_none()).then_some(0));
        let Some(color) = color else {
            output.diagnostic(
                INVALID_STATE,
                format!("patterns[{index}].color: invalid dye"),
            );
            continue;
        };
        let Some(path) = pattern_texture(source, pattern, version) else {
            output.diagnostic(
                UNKNOWN_PATTERN,
                format!("patterns[{index}].pattern: unavailable pattern registry entry"),
            );
            continue;
        };
        let Some(texture) = textures.load(source, &path) else {
            output.missing_texture(&format!("patterns[{index}]"));
            continue;
        };
        if !output.visible {
            continue;
        }
        layers.push(Layer::Banner {
            index,
            texture,
            color: dye_color(color),
        });
    }
}
fn valid_id(id: &str) -> Option<(&str, &str)> {
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    (!namespace.is_empty()
        && !path.is_empty()
        && namespace
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c))
        && path
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
        && path
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"/_.-".contains(&c)))
    .then_some((namespace, path))
}
fn pattern_texture(source: &AssetSource, pattern: &str, version: i32) -> Option<String> {
    let (namespace, path) = valid_id(pattern)?;
    // Registry asset_id is authoritative in modern jars and resource overlays.
    let registry = source
        .read(&format!("data/{namespace}/banner_pattern/{path}.json"))
        .ok()
        .flatten();
    if let Some(bytes) = registry {
        let json: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        let asset = json.get("asset_id")?.as_str()?;
        let (namespace, path) = valid_id(asset)?;
        return Some(format!("{namespace}:entity/banner/{path}"));
    }
    // The pre-registry version used a closed set of texture names.
    if namespace == "minecraft" && (version < 3837 || builtin_pattern(path)) {
        return builtin_pattern(path).then(|| format!("minecraft:entity/banner/{path}"));
    }
    None
}
fn legacy_pattern(p: &str) -> Option<&'static str> {
    Some(match p {
        "b" => "base",
        "bl" => "square_bottom_left",
        "br" => "square_bottom_right",
        "tl" => "square_top_left",
        "tr" => "square_top_right",
        "bs" => "stripe_bottom",
        "ts" => "stripe_top",
        "ls" => "stripe_left",
        "rs" => "stripe_right",
        "cs" => "stripe_center",
        "ms" => "stripe_middle",
        "drs" => "stripe_downright",
        "dls" => "stripe_downleft",
        "ss" => "small_stripes",
        "cr" => "cross",
        "sc" => "straight_cross",
        "bt" => "triangle_bottom",
        "tt" => "triangle_top",
        "bts" => "triangles_bottom",
        "tts" => "triangles_top",
        "ld" => "diagonal_left",
        "rd" => "diagonal_up_right",
        "lud" => "diagonal_up_left",
        "rud" => "diagonal_right",
        "mc" => "circle",
        "mr" => "rhombus",
        "vh" => "half_vertical",
        "hh" => "half_horizontal",
        "vhr" => "half_vertical_right",
        "hhb" => "half_horizontal_bottom",
        "bo" => "border",
        "cbo" => "curly_border",
        "cre" => "creeper",
        "gra" => "gradient",
        "gru" => "gradient_up",
        "bri" => "bricks",
        "sku" => "skull",
        "flo" => "flower",
        "moj" => "mojang",
        "glb" => "globe",
        "pig" => "piglin",
        _ => return None,
    })
}
fn builtin_pattern(p: &str) -> bool {
    matches!(
        p,
        "base"
            | "square_bottom_left"
            | "square_bottom_right"
            | "square_top_left"
            | "square_top_right"
            | "stripe_bottom"
            | "stripe_top"
            | "stripe_left"
            | "stripe_right"
            | "stripe_center"
            | "stripe_middle"
            | "stripe_downright"
            | "stripe_downleft"
            | "small_stripes"
            | "cross"
            | "straight_cross"
            | "triangle_bottom"
            | "triangle_top"
            | "triangles_bottom"
            | "triangles_top"
            | "diagonal_left"
            | "diagonal_up_right"
            | "diagonal_up_left"
            | "diagonal_right"
            | "circle"
            | "rhombus"
            | "half_vertical"
            | "half_horizontal"
            | "half_vertical_right"
            | "half_horizontal_bottom"
            | "border"
            | "curly_border"
            | "creeper"
            | "gradient"
            | "gradient_up"
            | "bricks"
            | "skull"
            | "flower"
            | "mojang"
            | "globe"
            | "piglin"
            | "flow"
            | "guster"
    )
}
fn dye_index(name: &str) -> Option<usize> {
    [
        "white",
        "orange",
        "magenta",
        "light_blue",
        "yellow",
        "lime",
        "pink",
        "gray",
        "light_gray",
        "cyan",
        "purple",
        "blue",
        "brown",
        "green",
        "red",
        "black",
    ]
    .iter()
    .position(|v| *v == name)
}
fn dye_color(index: usize) -> Rgba {
    // DyeColor textureDiffuseColor, not map colors or the sign text palette.
    let rgb = [
        0xF9FFFEu32,
        0xF9801D,
        0xC74EBD,
        0x3AB3DA,
        0xFED83D,
        0x80C71F,
        0xF38BAA,
        0x474F52,
        0x9D9D97,
        0x169C9C,
        0x8932B8,
        0x3C44AA,
        0x835432,
        0x5E7C16,
        0xB02E26,
        0x1D1D21,
    ][index];
    Rgba::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}
fn pot(
    output: &mut DetailOutput,
    source: &AssetSource,
    textures: &mut TextureSet,
    layers: &mut Vec<Layer>,
    data: &NbtCompound,
    version: i32,
) {
    let Some(value) = data.get("sherds") else {
        return;
    };
    let NbtValue::List(sherds) = value else {
        output.diagnostic(INVALID_STATE, "sherds: expected a four-slot list");
        return;
    };
    // Saved order: back, left, right, front. C's side slots use this same order.
    for (index, value) in sherds.values.iter().take(4).enumerate() {
        let Some(id) = string(Some(value)) else {
            output.diagnostic(
                INVALID_STATE,
                format!("sherds[{index}]: expected item identifier"),
            );
            continue;
        };
        if matches!(id, "minecraft:brick" | "brick") {
            continue;
        }
        let Some(pattern) = sherd_pattern(id, version) else {
            output.diagnostic(
                INVALID_STATE,
                format!("sherds[{index}]: unknown pottery sherd"),
            );
            continue;
        };
        let path = format!("entity/decorated_pot/{pattern}_pottery_pattern");
        let Some(texture) = textures.load(source, &path) else {
            output.missing_texture(&format!("sherds[{index}]"));
            continue;
        };
        if !output.visible {
            continue;
        }
        layers.push(Layer::Pot { index, texture });
    }
}
fn sherd_pattern(id: &str, version: i32) -> Option<&str> {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    let pattern = id.strip_suffix("_pottery_sherd").or_else(|| {
        (version < 3463)
            .then(|| id.strip_suffix("_pottery_shard"))
            .flatten()
    })?;
    matches!(
        pattern,
        "angler"
            | "archer"
            | "arms_up"
            | "blade"
            | "brewer"
            | "burn"
            | "danger"
            | "explorer"
            | "friend"
            | "heart"
            | "heartbreak"
            | "howl"
            | "miner"
            | "mourner"
            | "plenty"
            | "prize"
            | "sheaf"
            | "shelter"
            | "skull"
            | "snort"
            | "flow"
            | "guster"
            | "scrape"
    )
    .then_some(pattern)
}
fn skull(
    output: &mut DetailOutput,
    source: &AssetSource,
    textures: &mut TextureSet,
    layers: &mut Vec<Layer>,
    data: &NbtCompound,
    _version: i32,
) {
    let profile = compound(data.get("profile").or_else(|| data.get("SkullOwner")));
    let owner = data.get("profile").or_else(|| data.get("SkullOwner"));
    let custom = profile.and_then(|p| string(p.get("texture")));
    let texture = custom
        .and_then(|id| valid_id(id).map(|(ns, path)| format!("{ns}:{path}")))
        .and_then(|path| textures.load(source, &path));
    let texture = if let Some(texture) = texture {
        Some(texture)
    } else {
        if owner.is_some() {
            output.diagnostic(UNAVAILABLE_PROFILE, "profile: custom skin is unavailable offline; deterministic vanilla default selected (no network lookup)");
        }
        let hash = owner.and_then(super::profile::profile_hash);
        let names = [
            "alex", "ari", "efe", "kai", "makena", "noor", "steve", "sunny", "zuri",
        ];
        let index = hash.map_or(6, |h| h.rem_euclid(18) as usize);
        textures.load(
            source,
            &format!(
                "entity/player/{}/{}",
                if index < 9 { "slim" } else { "wide" },
                names[index % 9]
            ),
        )
    };
    let Some(texture) = texture else {
        output.missing_texture("profile.default_skin");
        return;
    };
    if !output.visible {
        return;
    }
    layers.push(Layer::Skull {
        texture,
        translucent: owner.is_some(),
    });
}
