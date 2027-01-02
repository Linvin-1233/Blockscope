use crate::util::strip_namespace;
use blockscope_mesh::{Rgba, redstone_color};
use blockscope_scene::BlockStateKey;

const GRASS: Rgba = Rgba::rgb(0x91, 0xBD, 0x59);
const FOLIAGE: Rgba = Rgba::rgb(0x77, 0xAB, 0x2F);
const WATER: Rgba = Rgba::rgb(0x3F, 0x76, 0xE4);
const WHITE: Rgba = Rgba::WHITE;

/// Vanilla block color registrations shared with legacy block items.
/// A model can inherit a tint index without a registered color.
pub fn foliage_tint(path: &str) -> Option<Rgba> {
    match path {
        "birch_leaves" => Some(Rgba::rgb(0x80, 0xA7, 0x55)),
        "spruce_leaves" => Some(Rgba::rgb(0x61, 0x99, 0x61)),
        "oak_leaves" | "jungle_leaves" | "acacia_leaves" | "dark_oak_leaves"
        | "mangrove_leaves" | "vine" => Some(FOLIAGE),
        _ => None,
    }
}

/// Fixed tint for the first textured release. Biome colormaps are a later
/// additive feature, so renders stay deterministic without world data.
pub fn tint_for(state: &BlockStateKey, tintindex: Option<i32>) -> Rgba {
    if tintindex.is_none() {
        return WHITE;
    }

    let path = strip_namespace(&state.name);

    if path == "water" || path == "flowing_water" || path == "bubble_column" {
        return WATER;
    }
    if path == "redstone_wire" {
        return redstone_tint(state);
    }
    if let Some(color) = foliage_tint(path) {
        return color;
    }
    if path.contains("grass") || path.contains("fern") {
        return GRASS;
    }

    WHITE
}

fn redstone_tint(state: &BlockStateKey) -> Rgba {
    let power = state
        .properties
        .get("power")
        .and_then(|value| value.parse::<u8>().ok())
        .unwrap_or(0)
        .min(15);

    redstone_color(power)
}

#[test]
fn indexed_leaf_faces_use_only_registered_colors() {
    for (name, expected) in [
        ("cherry_leaves", WHITE),
        ("azalea_leaves", WHITE),
        ("flowering_azalea_leaves", WHITE),
        ("pale_oak_leaves", WHITE),
        ("red_poplar_leaves", WHITE),
        ("oak_leaves", FOLIAGE),
        ("vine", FOLIAGE),
        ("spruce_leaves", Rgba::rgb(0x61, 0x99, 0x61)),
        ("birch_leaves", Rgba::rgb(0x80, 0xA7, 0x55)),
    ] {
        let state = BlockStateKey::simple(format!("minecraft:{name}"));
        assert_eq!(tint_for(&state, Some(0)), expected, "{name}");
        assert_eq!(tint_for(&state, None), WHITE, "{name}");
    }
}
