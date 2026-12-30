use crate::{BlockStateKey, Scene};
use blockscope_nbt::{NbtCompound, NbtTagType, NbtValue};
use sha2::{Digest, Sha256};

/// A SHA-256 digest with stable hexadecimal formatting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sha256Digest([u8; 32]);

impl Sha256Digest {
    pub fn to_hex(self) -> String {
        let mut output = String::with_capacity(64);
        for byte in self.0 {
            use std::fmt::Write;
            write!(&mut output, "{byte:02x}").expect("writing to String cannot fail");
        }
        output
    }
}

pub fn sha256(bytes: &[u8]) -> Sha256Digest {
    let digest = Sha256::digest(bytes);
    let mut output = [0u8; 32];
    output.copy_from_slice(&digest);
    Sha256Digest(output)
}

impl Scene {
    /// Hash the render-relevant scene contents. Metadata text is excluded.
    pub fn scene_hash(&self) -> Sha256Digest {
        let mut hasher = Sha256::new();
        hasher.update(b"blockscope-scene-v1");
        hash_i32(&mut hasher, self.metadata.litematic_version);
        hash_i32(&mut hasher, self.metadata.minecraft_data_version);

        for axis in 0..3 {
            hash_i64(&mut hasher, self.bounds.min[axis]);
            hash_i64(&mut hasher, self.bounds.max_exclusive[axis]);
        }

        hash_u64(&mut hasher, self.regions.len() as u64);
        for region in &self.regions {
            hash_string(&mut hasher, &region.name);
            for axis in 0..3 {
                hash_i64(&mut hasher, region.origin[axis]);
                hash_u32(&mut hasher, region.size[axis]);
            }
            hash_i32(&mut hasher, region.data_version);

            hash_u64(&mut hasher, region.palette.len() as u64);
            for state in &region.palette {
                hash_block_state(&mut hasher, state);
            }

            hash_u8(&mut hasher, region.states.bits());
            hash_u64(&mut hasher, region.states.volume());
            let (pattern, repeats) = region.states.word_pattern();
            hash_words(&mut hasher, pattern, repeats);

            hash_u64(&mut hasher, region.block_entities.len() as u64);
            for entity in &region.block_entities {
                for &position in &entity.local_pos {
                    hash_u32(&mut hasher, position);
                }
                hash_string(&mut hasher, &entity.id);
                hash_nbt_compound(&mut hasher, &entity.data);
            }

            hash_u64(&mut hasher, region.entities.len() as u64);
            for entity in &region.entities {
                hash_string(&mut hasher, &entity.id);
                for value in &entity.local_pos {
                    hash_u64(&mut hasher, value.to_bits());
                }
                for value in &entity.rotation {
                    hash_u32(&mut hasher, value.to_bits());
                }
                match entity.motion {
                    Some(motion) => {
                        hash_u8(&mut hasher, 1);
                        for value in &motion {
                            hash_u64(&mut hasher, value.to_bits());
                        }
                    }
                    None => hash_u8(&mut hasher, 0),
                }
                hash_nbt_compound(&mut hasher, &entity.data);
            }
            hash_u64(&mut hasher, region.pending_block_tick_count as u64);
            hash_u64(&mut hasher, region.pending_fluid_tick_count as u64);
        }

        let digest = hasher.finalize();
        let mut output = [0u8; 32];
        output.copy_from_slice(&digest);
        Sha256Digest(output)
    }
}

fn hash_block_state(hasher: &mut Sha256, state: &BlockStateKey) {
    hash_string(hasher, &state.name);
    hash_u64(hasher, state.properties.len() as u64);
    for (key, value) in &state.properties {
        hash_string(hasher, key);
        hash_string(hasher, value);
    }
}

fn hash_nbt(hasher: &mut Sha256, value: &NbtValue) {
    hash_u8(hasher, value.tag_type().as_u8());

    match value {
        NbtValue::Byte(value) => hasher.update([*value as u8]),
        NbtValue::Short(value) => hasher.update(value.to_be_bytes()),
        NbtValue::Int(value) => hasher.update(value.to_be_bytes()),
        NbtValue::Long(value) => hasher.update(value.to_be_bytes()),
        NbtValue::Float(value) => hasher.update(value.to_bits().to_be_bytes()),
        NbtValue::Double(value) => hasher.update(value.to_bits().to_be_bytes()),
        NbtValue::ByteArray(values) => {
            hash_u64(hasher, values.len() as u64);
            hasher.update(values);
        }
        NbtValue::String(value) => hash_string(hasher, value),
        NbtValue::List(list) => {
            hash_u8(hasher, list.element_type.as_u8());
            let elements = list.elements();
            hash_u64(hasher, elements.len() as u64);
            for value in elements {
                hash_nbt(hasher, value);
            }
        }
        NbtValue::Compound(compound) => hash_compound_entries(hasher, compound),
        NbtValue::IntArray(values) => {
            hash_u64(hasher, values.len() as u64);
            for value in values {
                hasher.update(value.to_be_bytes());
            }
        }
        NbtValue::LongArray(values) => hash_words(hasher, values, 1),
        NbtValue::RepeatedLongArray(values, repeats) => hash_words(hasher, values, *repeats),
    }
}

fn hash_nbt_compound(hasher: &mut Sha256, compound: &NbtCompound) {
    hash_u8(hasher, NbtTagType::Compound.as_u8());
    hash_compound_entries(hasher, compound);
}

fn hash_compound_entries(hasher: &mut Sha256, compound: &NbtCompound) {
    hash_u64(hasher, compound.entries.len() as u64);
    for (key, value) in &compound.entries {
        hash_string(hasher, key);
        hash_nbt(hasher, value);
    }
}

fn hash_string(hasher: &mut Sha256, value: &str) {
    hash_u64(hasher, value.len() as u64);
    hasher.update(value.as_bytes());
}

fn hash_u8(hasher: &mut Sha256, value: u8) {
    hasher.update([value]);
}

fn hash_u32(hasher: &mut Sha256, value: u32) {
    hasher.update(value.to_be_bytes());
}

fn hash_u64(hasher: &mut Sha256, value: u64) {
    hasher.update(value.to_be_bytes());
}

fn hash_words(hasher: &mut Sha256, words: &[i64], repeats: usize) {
    hash_u64(hasher, words.len() as u64 * repeats as u64);
    if repeats == 1 {
        for &word in words {
            hasher.update(word.to_be_bytes());
        }
    } else {
        let bytes: Vec<_> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
        for _ in 0..repeats {
            hasher.update(&bytes);
        }
    }
}

fn hash_i32(hasher: &mut Sha256, value: i32) {
    hasher.update(value.to_be_bytes());
}

fn hash_i64(hasher: &mut Sha256, value: i64) {
    hasher.update(value.to_be_bytes());
}
