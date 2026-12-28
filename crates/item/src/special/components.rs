use crate::{ItemDiagnostics, ItemStack, SpecialItemModel};
use blockscope_material::{AssetSource, BlockEntityGeometry, BlockEntityTexture};
use blockscope_mesh::{RenderLayer, Rgba};
use blockscope_nbt::{NbtCompound, NbtValue};

pub(crate) const DYES: [&str; 16] = [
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
];
pub(crate) fn dye(name: &str) -> Option<Rgba> {
    let rgb: u32 = [
        0xf9fffe, 0xf9801d, 0xc74ebd, 0x3ab3da, 0xfed83d, 0x80c71f, 0xf38baa, 0x474f52, 0x9d9d97,
        0x169c9c, 0x8932b8, 0x3c44aa, 0x835432, 0x5e7c16, 0xb02e26, 0x1d1d21,
    ][DYES.iter().position(|v| *v == name)?];
    Some(Rgba::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
}
fn compound(value: Option<&NbtValue>) -> Option<&NbtCompound> {
    match value? {
        NbtValue::Compound(v) => Some(v),
        _ => None,
    }
}
fn string(value: Option<&NbtValue>) -> Option<&str> {
    match value? {
        NbtValue::String(v) => Some(v),
        _ => None,
    }
}
fn integer(value: Option<&NbtValue>) -> Option<i64> {
    match value? {
        NbtValue::Byte(v) => Some(i64::from(*v)),
        NbtValue::Short(v) => Some(i64::from(*v)),
        NbtValue::Int(v) => Some(i64::from(*v)),
        NbtValue::Long(v) => Some(*v),
        _ => None,
    }
}
fn color(value: Option<&NbtValue>) -> Option<Rgba> {
    string(value).and_then(dye).or_else(|| {
        integer(value)
            .and_then(|v| usize::try_from(v).ok())
            .and_then(|i| DYES.get(i))
            .and_then(|v| dye(v))
    })
}
fn legacy_block(stack: &ItemStack) -> Option<&NbtCompound> {
    compound(stack.legacy_tag.as_ref()?.get("BlockEntityTag"))
}

pub(crate) fn apply(
    geometry: &mut BlockEntityGeometry,
    special: &SpecialItemModel,
    stack: &ItemStack,
    version: i32,
    source: &AssetSource,
    diagnostics: &mut ItemDiagnostics,
) -> Result<(), String> {
    match special.kind.as_str() {
        "banner" | "shield" => patterns(geometry, special, stack, version, source, diagnostics),
        "decorated_pot" => pot(geometry, stack, version),
        "player_head" => {
            profile(geometry, stack, diagnostics);
            Ok(())
        }
        "head" if crate::special_shapes::option(special, "kind") == Some("player") => {
            profile(geometry, stack, diagnostics);
            Ok(())
        }
        _ => Ok(()),
    }
}
fn patterns(
    geometry: &mut BlockEntityGeometry,
    special: &SpecialItemModel,
    stack: &ItemStack,
    version: i32,
    source: &AssetSource,
    _diagnostics: &mut ItemDiagnostics,
) -> Result<(), String> {
    let legacy = legacy_block(stack);
    let modern = stack.component("minecraft:banner_patterns");
    let patterns = modern.or_else(|| legacy.and_then(|v| v.get("Patterns")));
    let patterns = match patterns {
        Some(NbtValue::List(v)) => v.values.as_slice(),
        None => &[],
        Some(_) => return Err("banner_patterns: expected ordered list".into()),
    };
    let shield = special.kind == "shield";
    let base = stack
        .component("minecraft:base_color")
        .or_else(|| legacy.and_then(|v| v.get("Base")));
    let template: Vec<_> = if shield {
        if patterns.is_empty() && base.is_none() {
            return Ok(());
        }
        geometry.textures[0].path = if version >= 4786 {
            "entity/shield/shield_base"
        } else {
            "entity/shield_base"
        }
        .into();
        geometry.model.quads.iter().skip(6).cloned().collect()
    } else {
        geometry
            .model
            .quads
            .iter()
            .filter(|q| q.texture == 1)
            .cloned()
            .collect()
    };
    if shield {
        let tint = color(base).unwrap_or_else(|| dye("white").unwrap());
        let slot = geometry.textures.len() as u16;
        geometry.textures.push(BlockEntityTexture {
            path: "entity/shield/base".into(),
            tint,
        });
        for mut q in template.iter().cloned() {
            q.texture = slot;
            q.layer = Some(RenderLayer::Cutout);
            geometry.model.quads.push(q);
        }
    }
    for (index, value) in patterns.iter().take(16).enumerate() {
        let layer = compound(Some(value))
            .ok_or_else(|| format!("banner_patterns[{index}]: expected compound"))?;
        let old = layer.get("Pattern").is_some();
        let name = string(layer.get("pattern").or_else(|| layer.get("Pattern")))
            .ok_or_else(|| format!("banner_patterns[{index}].pattern: missing identifier"))?;
        let name = if old {
            legacy_pattern(name)
                .ok_or_else(|| format!("banner_patterns[{index}]: unknown legacy pattern {name}"))?
        } else {
            name
        };
        let tint = color(layer.get("color").or_else(|| layer.get("Color")))
            .ok_or_else(|| format!("banner_patterns[{index}].color: invalid dye"))?;
        let path = pattern_texture(source, name, version, shield)
            .ok_or_else(|| format!("banner_patterns[{index}]: unavailable pattern {name}"))?;
        let slot = u16::try_from(geometry.textures.len())
            .map_err(|_| "pattern texture slots exhausted")?;
        geometry.textures.push(BlockEntityTexture { path, tint });
        for mut q in template.iter().cloned() {
            q.texture = slot;
            q.layer = Some(RenderLayer::Cutout);
            // Ordered decals need a nonzero separation in a CPU depth buffer.
            let distance = (index as f32 + if shield { 2.0 } else { 1.0 }) / 4096.0;
            for vertex in &mut q.vertices {
                for (axis, v) in vertex.iter_mut().enumerate() {
                    *v += q.normal[axis] * distance;
                }
            }
            geometry.model.quads.push(q);
        }
    }
    Ok(())
}
fn valid_id(id: &str) -> Option<(&str, &str)> {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    (!ns.is_empty()
        && !path.is_empty()
        && ns
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c))
        && path
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..")
        && path
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"/_.-".contains(&c)))
    .then_some((ns, path))
}
fn pattern_texture(source: &AssetSource, name: &str, version: i32, shield: bool) -> Option<String> {
    let (ns, path) = valid_id(name)?;
    let registry = source
        .read(&format!("data/{ns}/banner_pattern/{path}.json"))
        .ok()
        .flatten();
    let (ns, path) = if let Some(bytes) = registry {
        let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        let (ns, path) = valid_id(value.get("asset_id")?.as_str()?)?;
        return Some(format!(
            "{ns}:entity/{}/{path}",
            if shield { "shield" } else { "banner" }
        ));
    } else {
        (ns, path)
    };
    if ns != "minecraft" || (!builtin_pattern(path) && version >= 3837) {
        return None;
    }
    builtin_pattern(path).then(|| {
        format!(
            "{ns}:entity/{}/{path}",
            if shield { "shield" } else { "banner" }
        )
    })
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
fn pot(geometry: &mut BlockEntityGeometry, stack: &ItemStack, version: i32) -> Result<(), String> {
    let value = stack
        .component("minecraft:pot_decorations")
        .or_else(|| legacy_block(stack).and_then(|v| v.get("sherds")));
    let Some(value) = value else { return Ok(()) };
    let NbtValue::List(list) = value else {
        return Err("pot_decorations: expected four-slot list".into());
    };
    if list.values.len() != 4 {
        return Err("pot_decorations: expected exactly back,left,right,front".into());
    }
    for (index, value) in list.values.iter().enumerate() {
        let id = string(Some(value))
            .ok_or_else(|| format!("pot_decorations[{index}]: expected item id"))?;
        if matches!(id, "minecraft:brick" | "brick") {
            continue;
        }
        let Some(id) = id
            .strip_prefix("minecraft:")
            .or_else(|| (!id.contains(':')).then_some(id))
        else {
            return Err(format!(
                "pot_decorations[{index}]: unsupported sherd namespace"
            ));
        };
        let pattern = id.strip_suffix("_pottery_sherd").or_else(|| {
            (version < 3463)
                .then(|| id.strip_suffix("_pottery_shard"))
                .flatten()
        });
        let Some(pattern) = pattern.filter(|p| {
            matches!(
                *p,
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
        }) else {
            return Err(format!("pot_decorations[{index}]: unknown pottery sherd"));
        };
        geometry.textures[index + 1].path =
            format!("entity/decorated_pot/{pattern}_pottery_pattern");
    }
    Ok(())
}
fn profile(
    geometry: &mut BlockEntityGeometry,
    stack: &ItemStack,
    diagnostics: &mut ItemDiagnostics,
) {
    let owner = stack.component("minecraft:profile");
    let profile = compound(owner);
    if let Some(texture) = profile
        .and_then(|p| string(p.get("texture")))
        .filter(|id| valid_id(id).is_some())
    {
        geometry.textures[0].path = crate::special_shapes::texture_path(texture, "");
        return;
    }
    geometry.textures[0].path = default_profile_texture(stack);
    if owner.is_some() {
        diagnostics.special_model_issues.push("player_head profile: custom/remote skin unavailable offline; vanilla deterministic default used, no network lookup".into());
    }
}
pub(crate) fn default_profile_texture(stack: &ItemStack) -> String {
    let hash = stack
        .component("minecraft:profile")
        .and_then(crate::special_profile::profile_hash);
    let names = [
        "alex", "ari", "efe", "kai", "makena", "noor", "steve", "sunny", "zuri",
    ];
    let index = hash.map_or(6, |v| v.rem_euclid(18) as usize);
    format!(
        "entity/player/{}/{}",
        if index < 9 { "slim" } else { "wide" },
        names[index % 9]
    )
}
