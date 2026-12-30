//! NBT decoding with explicit resource limits.

#[cfg(test)]
mod bench;
mod decode;
mod endian;
mod error;
mod limits;
mod value;

pub use decode::{
    Compression, EntityInstance, NbtFilter, decode, decode_filtered, detect_compression,
};
pub use error::{NbtError, NbtErrorCode};
pub use limits::DecodeLimits;
pub use value::{NbtCompound, NbtList, NbtRoot, NbtTagType, NbtValue};

pub const CRATE_NAME: &str = "blockscope-nbt";
