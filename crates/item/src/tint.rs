use crate::stack::ItemStack;
use blockscope_mesh::Rgba;

const WHITE: Rgba = Rgba::WHITE;
const GRASS: Rgba = Rgba::rgb(0x91, 0xBD, 0x59);
const FOLIAGE: Rgba = Rgba::rgb(0x77, 0xAB, 0x2F);
const LEATHER: Rgba = Rgba::rgb(0xA0, 0x65, 0x40);
const POTION: Rgba = Rgba::rgb(0x38, 0x5D, 0xC6);
const FIREWORK: Rgba = Rgba::rgb(0x8A, 0x8A, 0x8A);
const MAP: Rgba = Rgba::rgb(0x46, 0x3F, 0x2E);

/// Legacy item color rules registered by item id and tint index.
pub fn legacy_tint(stack: &ItemStack, index: Option<i32>) -> Rgba {
    let Some(index) = index else {
        return WHITE;
    };
    let path = stack.id.strip_prefix("minecraft:").unwrap_or(&stack.id);

    if is_leather(path) {
        return if index == 0 {
            stack.dyed_color().map(rgba).unwrap_or(LEATHER)
        } else {
            WHITE
        };
    }
    if is_potion(path) {
        return if index == 0 {
            potion_color(stack).unwrap_or(POTION)
        } else {
            WHITE
        };
    }
    if path == "firework_star" {
        return if index == 1 {
            firework_color(stack).unwrap_or(FIREWORK)
        } else {
            WHITE
        };
    }
    if path == "filled_map" {
        return if index == 0 { MAP } else { WHITE };
    }
    if path.contains("leaves") || path == "vine" {
        return if index == 0 { FOLIAGE } else { WHITE };
    }
    if path.contains("grass") || path.contains("fern") {
        return if index == 0 { GRASS } else { WHITE };
    }
    WHITE
}

fn is_leather(path: &str) -> bool {
    path.starts_with("leather_") || path == "wolf_armor"
}

fn is_potion(path: &str) -> bool {
    matches!(
        path,
        "potion" | "splash_potion" | "lingering_potion" | "tipped_arrow"
    )
}

pub fn potion_color(stack: &ItemStack) -> Option<Rgba> {
    let contents = stack.component("minecraft:potion_contents")?;
    let NbtValueLike::Compound(compound) = NbtValueLike::from(contents) else {
        return None;
    };
    if let Some(color) = compound.get("custom_color").and_then(integer) {
        return Some(rgba(color as u32));
    }
    let potion = compound.get("potion").and_then(string_value)?;
    let potion = potion.strip_prefix("minecraft:").unwrap_or(potion);
    Some(potion_color_by_id(potion).unwrap_or(POTION))
}

fn potion_color_by_id(potion: &str) -> Option<Rgba> {
    let color = match potion {
        "water" | "mundane" | "thick" | "awkward" => 0x3F76E4,
        "night_vision" | "long_night_vision" => 0x98DCA8,
        "invisibility" | "long_invisibility" => 0x7F8392,
        "leaping" | "long_leaping" | "strong_leaping" => 0x87D64B,
        "fire_resistance" | "long_fire_resistance" => 0xFF9900,
        "swiftness" | "long_swiftness" | "strong_swiftness" => 0x7CAFC6,
        "slowness" | "long_slowness" | "strong_slowness" => 0x5A6C81,
        "turtle_master" | "long_turtle_master" | "strong_turtle_master" => 0x6BA6A6,
        "water_breathing" | "long_water_breathing" => 0x98DCA8,
        "healing" | "strong_healing" => 0xF82423,
        "harming" | "strong_harming" => 0x430A09,
        "poison" | "long_poison" | "strong_poison" => 0x4E9331,
        "regeneration" | "long_regeneration" | "strong_regeneration" => 0xCD5CAB,
        "strength" | "long_strength" | "strong_strength" => 0x932423,
        "weakness" | "long_weakness" => 0x484D48,
        "luck" => 0x59C940,
        "slow_falling" | "long_slow_falling" => 0xF7F7D4,
        "wind_charged" => 0xBDC9FF,
        "weaving" => 0x78695A,
        "oozing" => 0x99FFA3,
        "infested" => 0x8C8A7B,
        _ => return None,
    };
    Some(rgba(color))
}

pub fn firework_color(stack: &ItemStack) -> Option<Rgba> {
    let explosion = stack.component("minecraft:firework_explosion")?;
    let NbtValueLike::Compound(compound) = NbtValueLike::from(explosion) else {
        return None;
    };
    let colors = compound
        .get("colors")
        .or_else(|| compound.get("Colors"))
        .map(int_values)
        .unwrap_or_default();
    if colors.is_empty() {
        return None;
    }
    if colors.len() == 1 {
        return Some(rgba(colors[0] as u32));
    }
    let count = colors.len() as u32;
    let red = colors.iter().map(|color| (color >> 16) & 0xFF).sum::<i32>() as u32 / count;
    let green = colors.iter().map(|color| (color >> 8) & 0xFF).sum::<i32>() as u32 / count;
    let blue = colors.iter().map(|color| color & 0xFF).sum::<i32>() as u32 / count;
    Some(Rgba::rgb(red as u8, green as u8, blue as u8))
}

#[derive(Debug, Clone, PartialEq)]
pub enum TintSource {
    Constant(i32),
    Dye { default: i32 },
    Grass { temperature: f32, downfall: f32 },
    Potion { default: i32 },
    MapColor { default: i32 },
    Firework { default: i32 },
    Team { default: i32 },
    CustomModelData { index: usize, default: i32 },
}

impl TintSource {
    pub fn parse(value: &serde_json::Value) -> Option<Self> {
        let type_name = value.get("type")?.as_str()?.strip_prefix("minecraft:")?;
        Some(match type_name {
            "constant" => Self::Constant(value.get("value")?.as_i64()? as i32),
            "dye" => Self::Dye {
                default: value.get("default").and_then(serde_json::Value::as_i64)? as i32,
            },
            "grass" => Self::Grass {
                temperature: value
                    .get("temperature")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.5) as f32,
                downfall: value
                    .get("downfall")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(1.0) as f32,
            },
            "potion" => Self::Potion {
                default: value
                    .get("default")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(0xFF38_5DC6u32 as i64) as i32,
            },
            "map_color" => Self::MapColor {
                default: value.get("default").and_then(serde_json::Value::as_i64)? as i32,
            },
            "firework" => Self::Firework {
                default: value
                    .get("default")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(0xFF8A_8A8Au32 as i64) as i32,
            },
            "team" => Self::Team {
                default: value.get("default").and_then(serde_json::Value::as_i64)? as i32,
            },
            "custom_model_data" => Self::CustomModelData {
                index: value
                    .get("index")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as usize,
                default: value.get("default").and_then(serde_json::Value::as_i64)? as i32,
            },
            _ => return None,
        })
    }

    pub fn resolve(&self, stack: &ItemStack) -> Rgba {
        match self {
            Self::Constant(value) => rgba(*value as u32),
            Self::Dye { default } => stack
                .dyed_color()
                .map(rgba)
                .unwrap_or_else(|| rgba(*default as u32)),
            Self::Grass { .. } => GRASS,
            Self::Potion { default } => {
                potion_color(stack).unwrap_or_else(|| rgba(*default as u32))
            }
            Self::MapColor { default } => rgba(*default as u32),
            Self::Firework { default } => {
                firework_color(stack).unwrap_or_else(|| rgba(*default as u32))
            }
            Self::Team { default } => rgba(*default as u32),
            Self::CustomModelData { index, default } => stack
                .custom_model_data()
                .color(*index)
                .map(|value| rgba(value as u32))
                .unwrap_or_else(|| rgba(*default as u32)),
        }
    }
}

fn rgba(value: u32) -> Rgba {
    Rgba::rgb(
        ((value >> 16) & 0xFF) as u8,
        ((value >> 8) & 0xFF) as u8,
        (value & 0xFF) as u8,
    )
}

fn integer(value: &blockscope_nbt::NbtValue) -> Option<i64> {
    use blockscope_nbt::NbtValue;
    match value {
        NbtValue::Byte(value) => Some(i64::from(*value)),
        NbtValue::Short(value) => Some(i64::from(*value)),
        NbtValue::Int(value) => Some(i64::from(*value)),
        NbtValue::Long(value) => Some(*value),
        _ => None,
    }
}

fn string_value(value: &blockscope_nbt::NbtValue) -> Option<&str> {
    match value {
        blockscope_nbt::NbtValue::String(value) => Some(value),
        _ => None,
    }
}

fn int_values(value: &blockscope_nbt::NbtValue) -> Vec<i32> {
    use blockscope_nbt::NbtValue;
    match value {
        NbtValue::List(list) => list
            .values
            .iter()
            .filter_map(integer)
            .map(|value| value as i32)
            .collect(),
        NbtValue::IntArray(values) => values.clone(),
        _ => Vec::new(),
    }
}

enum NbtValueLike<'a> {
    Compound(&'a blockscope_nbt::NbtCompound),
    Other,
}

impl<'a> From<&'a blockscope_nbt::NbtValue> for NbtValueLike<'a> {
    fn from(value: &'a blockscope_nbt::NbtValue) -> Self {
        match value {
            blockscope_nbt::NbtValue::Compound(compound) => Self::Compound(compound),
            _ => Self::Other,
        }
    }
}
