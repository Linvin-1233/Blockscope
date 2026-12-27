//! Offline identity selection only; no skin service or network resolution.
use blockscope_nbt::{NbtCompound, NbtValue};
use md5::{Digest, Md5};

pub(crate) fn profile_hash(owner: &NbtValue) -> Option<i32> {
    let profile = match owner {
        NbtValue::Compound(value) => Some(value),
        _ => None,
    };
    if let Some(value) = profile.and_then(|p| p.get("id").or_else(|| p.get("Id"))) {
        match value {
            NbtValue::IntArray(v) if v.len() == 4 => return Some(v.iter().fold(0, |h, v| h ^ v)),
            NbtValue::String(v) => {
                let bytes: Vec<_> = v.bytes().filter(|c| *c != b'-').collect();
                if bytes.len() == 32 && bytes.iter().all(u8::is_ascii_hexdigit) {
                    return bytes
                        .as_chunks::<8>()
                        .0
                        .iter()
                        .try_fold(0i32, |hash, part| {
                            Some(
                                hash ^ u32::from_str_radix(std::str::from_utf8(part).ok()?, 16)
                                    .ok()? as i32,
                            )
                        });
                }
            }
            _ => (),
        }
    }
    fn profile_name(p: &NbtCompound) -> Option<&str> {
        p.get("name")
            .or_else(|| p.get("Name"))
            .and_then(|v| match v {
                NbtValue::String(v) => Some(v.as_str()),
                _ => None,
            })
    }
    let name = match owner {
        NbtValue::String(value) => value.as_str(),
        _ => profile.and_then(profile_name).unwrap_or(""),
    };
    if name.len() > 16 {
        return None;
    }
    if name.is_empty() {
        return Some(0);
    }
    let mut hasher = Md5::new();
    hasher.update(b"OfflinePlayer:");
    hasher.update(name.as_bytes());
    let mut digest: [u8; 16] = hasher.finalize().into();
    digest[6] = (digest[6] & 15) | 48;
    digest[8] = (digest[8] & 63) | 128;
    Some(
        digest
            .as_chunks::<4>()
            .0
            .iter()
            .fold(0i32, |hash, bytes| hash ^ i32::from_be_bytes(*bytes)),
    )
}
