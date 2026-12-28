use crate::{EntityVariant, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use md5::{Digest, Md5};
use std::sync::Arc;

const NAMES: [&str; 9] = [
    "alex", "ari", "efe", "kai", "makena", "noor", "steve", "sunny", "zuri",
];

/// Resolve only local resource references. ResolvableProfile's texture/model
/// patch is stored alongside id/name/properties, not inside a `skin` object.
/// Remote properties and unresolved identities remain explicit diagnostics;
/// none of their contents are URLs that this code can fetch.
pub(crate) fn prepare_mannequin(
    entity: &Entity,
    variant: &mut Arc<EntityVariant>,
) -> Option<&'static str> {
    if entity.id != "minecraft:mannequin" {
        return None;
    }
    let profile = entity.data.get("profile");
    // The catalog already carries the NIL_UUID skin; avoid cloning its
    // variant or allocating a texture path for the common default case.
    profile?;
    let compound = match profile {
        Some(NbtValue::Compound(compound)) => Some(compound),
        _ => None,
    };
    let mut diagnostic = None;
    let uuid = compound.and_then(|value| value.get("id"));
    let name = compound
        .and_then(|value| string(value, "name"))
        .or(match profile {
            Some(NbtValue::String(name)) => Some(name.as_str()),
            _ => None,
        });
    let hash = match uuid {
        Some(value) => match uuid_hash(value) {
            Some(hash) => hash,
            None => {
                diagnostic = Some("invalid-profile-id");
                0
            }
        },
        None => name.map_or(0, |name| {
            offline_uuid(name)
                .as_chunks::<4>()
                .0
                .iter()
                .fold(0, |hash, word| hash ^ i32::from_be_bytes(*word))
        }),
    };
    if profile.is_some() && compound.is_none() && name.is_none() {
        diagnostic = Some("invalid-profile");
    }
    let index = hash.rem_euclid(18) as usize;
    let mut slim = index < 9;
    let mut texture = format!(
        "entity/player/{}/{}",
        if slim { "slim" } else { "wide" },
        NAMES[index % 9]
    );
    let mut local_texture = false;
    if let Some(compound) = compound {
        if let Some(value) = compound.get("model") {
            match value {
                NbtValue::String(model) if model == "slim" => slim = true,
                NbtValue::String(model) if model == "wide" => slim = false,
                _ => diagnostic = Some("invalid-profile-model"),
            }
        }
        if let Some(value) = compound.get("texture") {
            match value {
                NbtValue::String(path) if resource_path(path) => {
                    texture.clone_from(path);
                    local_texture = true;
                }
                _ => diagnostic = Some("invalid-profile-texture"),
            }
        }
        if !local_texture
            && (uuid.is_some() || name.is_some() || compound.get("properties").is_some())
        {
            diagnostic.get_or_insert("profile-unavailable-offline");
        }
    } else if name.is_some() {
        diagnostic.get_or_insert("profile-unavailable-offline");
    }
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return diagnostic;
    };
    parts.family = if slim {
        "mannequin_slim"
    } else {
        "mannequin_wide"
    }
    .into();
    if let Some(slot) = parts.textures.first_mut() {
        *slot = texture;
    }
    diagnostic
}

fn string<'a>(compound: &'a NbtCompound, key: &str) -> Option<&'a str> {
    match compound.get(key)? {
        NbtValue::String(value) => Some(value),
        _ => None,
    }
}

/// java.util.UUID.hashCode folds its four big-endian words with XOR.
fn uuid_hash(value: &NbtValue) -> Option<i32> {
    match value {
        NbtValue::IntArray(words) if words.len() == 4 => {
            Some(words.iter().fold(0, |hash, word| hash ^ word))
        }
        NbtValue::String(value) => {
            if value.len() != 36
                || ![8, 13, 18, 23]
                    .into_iter()
                    .all(|index| value.as_bytes()[index] == b'-')
            {
                return None;
            }
            let mut words = [0u32; 4];
            let mut digits = 0;
            for (index, byte) in value.bytes().enumerate() {
                if [8, 13, 18, 23].contains(&index) {
                    continue;
                }
                let nibble = match byte {
                    b'0'..=b'9' => byte - b'0',
                    b'a'..=b'f' => byte - b'a' + 10,
                    b'A'..=b'F' => byte - b'A' + 10,
                    _ => return None,
                };
                words[digits / 8] = (words[digits / 8] << 4) | u32::from(nibble);
                digits += 1;
            }
            Some(words.into_iter().fold(0, |hash, word| hash ^ word) as i32)
        }
        _ => None,
    }
}

/// UUIDUtil.createOfflinePlayerUUID -> UUID.nameUUIDFromBytes, as used by
/// ResolvableProfile.createPartialProfile in both supplied modern clients.
/// MD5 is used solely for required legacy identity interoperability, not
/// security. RustCrypto's streaming Digest API avoids joining the two strings:
/// https://docs.rs/md-5/0.11.0/md5/
fn offline_uuid(name: &str) -> [u8; 16] {
    let mut hasher = Md5::new();
    hasher.update(b"OfflinePlayer:");
    hasher.update(name.as_bytes());
    let mut bytes: [u8; 16] = hasher.finalize().into();
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn resource_path(path: &str) -> bool {
    let (namespace, path) = path.split_once(':').unwrap_or(("minecraft", path));
    !namespace.is_empty()
        && namespace.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
        })
        && !path.is_empty()
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
        && path.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'_' | b'-' | b'.' | b'/')
        })
}

#[cfg(test)]
mod tests {
    use super::offline_uuid;

    #[test]
    fn offline_player_uuid_matches_independent_v3_vectors() {
        for (name, words) in [
            ("Steve", [0x5627dd98u32, 0xe6be3c21, 0xb8a8e923, 0x44183641]),
            ("Alex", [0x36532b5e, 0xc4423dbb, 0xa24cc7e5, 0x5d0f979a]),
            ("Notch", [0xb50ad385, 0x829d3141, 0xa2167e7d, 0x7539ba7f]),
            ("steve", [0x53909932, 0xf79433c0, 0x93299480, 0x45a4c1ce]),
            ("玩家", [0x511a6918, 0xf6693b23, 0xba72decf, 0x60a9cb59]),
        ] {
            let expected: Vec<_> = words.into_iter().flat_map(u32::to_be_bytes).collect();
            assert_eq!(offline_uuid(name).as_slice(), expected, "{name}");
        }
    }
}
