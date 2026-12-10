use crate::util::strip_namespace;
use blockscope_entity::Tint;
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtValue};

const GRASS: Rgba = Rgba::rgb(0x91, 0xBD, 0x59);
const FOLIAGE: Rgba = Rgba::rgb(0x77, 0xAB, 0x2F);
const WATER: Rgba = Rgba::rgb(0x3F, 0x76, 0xE4);
const WHITE: Rgba = Rgba::WHITE;

// DyeColor.getTextureDiffuseColor, also used by TropicalFishRenderer.
const TEXTURE_DYE_COLORS: [u32; 16] = [
    0xf9fffe, 0xf9801d, 0xc74ebd, 0x3ab3da, 0xfed83d, 0x80c71f, 0xf38baa, 0x474f52, 0x9d9d97,
    0x169c9c, 0x8932b8, 0x3c44aa, 0x835432, 0x5e7c16, 0xb02e26, 0x1d1d21,
];

/// Minecraft entity/wool dye colors, indexed by the NBT `Color` byte.
pub const DYE_COLORS: [(&str, Rgba); 16] = [
    ("white", Rgba::rgb(0xE9, 0xEC, 0xEC)),
    ("orange", Rgba::rgb(0xF0, 0x76, 0x13)),
    ("magenta", Rgba::rgb(0xBD, 0x44, 0xB3)),
    ("light_blue", Rgba::rgb(0x3A, 0xAF, 0xD9)),
    ("yellow", Rgba::rgb(0xF8, 0xC6, 0x27)),
    ("lime", Rgba::rgb(0x70, 0xB9, 0x19)),
    ("pink", Rgba::rgb(0xED, 0x8D, 0xAC)),
    ("gray", Rgba::rgb(0x3E, 0x44, 0x47)),
    ("light_gray", Rgba::rgb(0x8E, 0x8E, 0x86)),
    ("cyan", Rgba::rgb(0x15, 0x89, 0x91)),
    ("purple", Rgba::rgb(0x79, 0x2A, 0xAC)),
    ("blue", Rgba::rgb(0x35, 0x39, 0x9D)),
    ("brown", Rgba::rgb(0x72, 0x47, 0x28)),
    ("green", Rgba::rgb(0x54, 0x6D, 0x1B)),
    ("red", Rgba::rgb(0xA1, 0x27, 0x22)),
    ("black", Rgba::rgb(0x14, 0x15, 0x19)),
];

/// Resolve one tint specification. The boolean is false when the tint was
/// present but invalid and therefore fell back to white.
pub fn resolve_tint(tint: Option<&Tint>, data: &NbtCompound) -> (Rgba, bool) {
    match tint {
        None => (WHITE, true),
        Some(Tint::Fixed { color }) => match Rgba::from_hex(color) {
            Ok(color) => (color, true),
            Err(_) => (WHITE, false),
        },
        Some(Tint::Dye { path }) => match path.get(data).and_then(dye_color) {
            Some(color) => (color, true),
            None => (WHITE, false),
        },
        Some(Tint::PackedDye { path, shift }) => {
            let value = path.get(data).and_then(|value| match value {
                NbtValue::Byte(value) => Some(i64::from(*value)),
                NbtValue::Short(value) => Some(i64::from(*value)),
                NbtValue::Int(value) => Some(i64::from(*value)),
                NbtValue::Long(value) => Some(*value),
                _ => None,
            });
            let index = value.and_then(|value| (value as u64).checked_shr(*shift));
            let color = index
                .and_then(|index| TEXTURE_DYE_COLORS.get((index & 255) as usize))
                .copied()
                .unwrap_or(TEXTURE_DYE_COLORS[0]);
            (
                Rgba::rgb((color >> 16) as u8, (color >> 8) as u8, color as u8),
                true,
            )
        }
        Some(Tint::Grass) => (GRASS, true),
        Some(Tint::Foliage) => (FOLIAGE, true),
        Some(Tint::Water) => (WATER, true),
    }
}

pub fn dye_color(value: &NbtValue) -> Option<Rgba> {
    match value {
        NbtValue::Byte(value) => dye_index(i64::from(*value)),
        NbtValue::Short(value) => dye_index(i64::from(*value)),
        NbtValue::Int(value) => dye_index(i64::from(*value)),
        NbtValue::Long(value) => dye_index(*value),
        NbtValue::String(value) => dye_name(value),
        _ => None,
    }
}

fn dye_index(value: i64) -> Option<Rgba> {
    usize::try_from(value)
        .ok()
        .and_then(|index| DYE_COLORS.get(index))
        .map(|(_, color)| *color)
}

fn dye_name(value: &str) -> Option<Rgba> {
    let value = strip_namespace(value)
        .to_ascii_lowercase()
        .replace('-', "_");
    let value = match value.as_str() {
        "lightblue" => "light_blue",
        "lightgray" => "light_gray",
        _ => value.as_str(),
    };
    DYE_COLORS
        .iter()
        .find(|(name, _)| *name == value)
        .map(|(_, color)| *color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_entity::NbtPath;

    #[test]
    fn resolves_all_numeric_dye_colors() {
        for (index, (_, expected)) in DYE_COLORS.iter().enumerate() {
            assert_eq!(dye_color(&NbtValue::Byte(index as i8)), Some(*expected));
        }
    }

    #[test]
    fn resolves_named_dye_colors() {
        for (name, expected) in DYE_COLORS {
            assert_eq!(
                dye_color(&NbtValue::String(format!("minecraft:{name}"))),
                Some(expected)
            );
            assert_eq!(
                dye_color(&NbtValue::String(name.to_string())),
                Some(expected)
            );
        }
        assert_eq!(
            dye_color(&NbtValue::String("lightBlue".to_string())),
            dye_color(&NbtValue::Byte(3))
        );
    }

    #[test]
    fn resolves_fixed_and_environment_tints() {
        let (color, valid) = resolve_tint(
            Some(&Tint::Fixed {
                color: "112233".to_string(),
            }),
            &NbtCompound::default(),
        );
        assert!(valid);
        assert_eq!(color, Rgba::rgb(0x11, 0x22, 0x33));

        let (color, valid) = resolve_tint(
            Some(&Tint::Fixed {
                color: "not-a-color".to_string(),
            }),
            &NbtCompound::default(),
        );
        assert!(!valid);
        assert_eq!(color, Rgba::WHITE);

        assert_eq!(
            resolve_tint(Some(&Tint::Grass), &NbtCompound::default()).0,
            GRASS
        );
        assert_eq!(
            resolve_tint(Some(&Tint::Foliage), &NbtCompound::default()).0,
            FOLIAGE
        );
        assert_eq!(
            resolve_tint(Some(&Tint::Water), &NbtCompound::default()).0,
            WATER
        );
    }

    #[test]
    fn resolves_dye_paths_and_invalid_paths() {
        let mut data = NbtCompound::default();
        data.insert("Color".to_string(), NbtValue::Byte(14));
        let path = NbtPath::parse("Color").unwrap();
        let (color, valid) = resolve_tint(Some(&Tint::Dye { path }), &data);
        assert!(valid);
        assert_eq!(color, Rgba::rgb(0xA1, 0x27, 0x22));

        let missing = NbtPath::parse("Missing").unwrap();
        let (color, valid) = resolve_tint(Some(&Tint::Dye { path: missing }), &data);
        assert!(!valid);
        assert_eq!(color, Rgba::WHITE);
    }
}
