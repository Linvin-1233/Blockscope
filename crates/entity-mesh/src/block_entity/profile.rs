use super::{compound, string};
use blockscope_nbt::NbtValue;
use md5::{Digest, Md5};

// UUID.nameUUIDFromBytes("OfflinePlayer:" + name), used by the local vanilla
// ResolvableProfile partial-profile fallback. This is identity hashing only.
pub(super) fn profile_hash(owner: &NbtValue) -> Option<i32> {
    if let Some(profile) = compound(Some(owner)) {
        if let Some(hash) = uuid_hash(profile.get("id").or_else(|| profile.get("Id"))) {
            return Some(hash);
        }
        let name = string(profile.get("name").or_else(|| profile.get("Name"))).unwrap_or("");
        return (name.len() <= 16).then(|| if name.is_empty() { 0 } else { name_hash(name) });
    }
    string(Some(owner)).filter(|n| n.len() <= 16).map(name_hash)
}
fn uuid_hash(value: Option<&NbtValue>) -> Option<i32> {
    match value? {
        NbtValue::IntArray(v) if v.len() == 4 => Some(v[0] ^ v[1] ^ v[2] ^ v[3]),
        NbtValue::String(v) => {
            let compact: String = v.chars().filter(|c| *c != '-').collect();
            if compact.len() != 32 || !compact.bytes().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let mut hash = 0u32;
            for chunk in compact.as_bytes().as_chunks::<8>().0 {
                hash ^= u32::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
            }
            Some(hash as i32)
        }
        _ => None,
    }
}
fn name_hash(name: &str) -> i32 {
    let mut hasher = Md5::new();
    hasher.update(b"OfflinePlayer:");
    hasher.update(name.as_bytes());
    let mut digest: [u8; 16] = hasher.finalize().into();
    digest[6] = (digest[6] & 15) | 48;
    digest[8] = (digest[8] & 63) | 128;
    digest
        .as_chunks::<4>()
        .0
        .iter()
        .fold(0i32, |hash, bytes| hash ^ i32::from_be_bytes(*bytes))
}
#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_nbt::NbtCompound;
    #[test]
    fn block_entity_offline_name_matches_vanilla_uuid_vector() {
        // OfflinePlayer:Notch -> b50ad385-829d-3141-a216-7e7d7539ba7f.
        let expected = 0xb50ad385u32 ^ 0x829d3141 ^ 0xa2167e7d ^ 0x7539ba7f;
        assert_eq!(
            profile_hash(&NbtValue::String("Notch".into())),
            Some(expected as i32)
        );
    }
    #[test]
    fn block_entity_uuid_array_and_text_have_identical_default_skin() {
        let mut a = NbtCompound::default();
        a.insert("id".into(), NbtValue::IntArray(vec![1, -2, 3, -4]));
        let mut b = NbtCompound::default();
        b.insert(
            "id".into(),
            NbtValue::String("00000001-ffff-fffe-0000-0003fffffffc".into()),
        );
        assert_eq!(
            profile_hash(&NbtValue::Compound(a)),
            profile_hash(&NbtValue::Compound(b))
        );
    }
}
