use crate::error::{NbtError, NbtErrorCode};
use crate::limits::DecodeLimits;
use crate::value::{NbtCompound, NbtList, NbtRoot, NbtTagType, NbtValue};
use std::borrow::Cow;
use std::io::Read;
mod instances;
pub use instances::EntityInstance;

mod repeated;

/// Compression formats accepted for NBT containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    Gzip,
    Zlib,
    Uncompressed,
}

impl Compression {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gzip => "gzip",
            Self::Zlib => "zlib",
            Self::Uncompressed => "uncompressed",
        }
    }
}

/// Detect the compression format from the first bytes of the input.
pub fn detect_compression(data: &[u8]) -> Compression {
    if data.len() >= 2 && data[0] == 0x1f && data[1] == 0x8b {
        Compression::Gzip
    } else if data.len() >= 2 && is_zlib_header(data[0], data[1]) {
        Compression::Zlib
    } else {
        Compression::Uncompressed
    }
}

fn is_zlib_header(cmf: u8, flg: u8) -> bool {
    cmf & 0x0f == 8 && cmf >> 4 <= 7 && (u16::from(cmf) << 8 | u16::from(flg)) % 31 == 0
}

/// Decode an NBT root tag, accepting gzip, zlib, or uncompressed input.
pub fn decode(input: &[u8], limits: &DecodeLimits) -> Result<NbtRoot, NbtError> {
    decode_filtered(input, limits, ())
}

/// Select fields of a compound. List elements inherit the list's selection.
/// Returning `None` validates and consumes the entire field without storing it.
pub trait NbtFilter: Copy {
    /// Render-only projection of a list of positioned compounds.
    fn instance_entities(self) -> bool {
        false
    }
    fn instances(self, _instances: Vec<EntityInstance>) {}

    fn field(&mut self, parent: &NbtCompound, name: &str, offset: usize) -> Option<Self>;

    /// Hint `(words per copy, copies)` for a named long array. Every
    /// repetition is verified on the wire.
    fn repetitions(&self, _parent: &NbtCompound, _name: &str) -> Option<(usize, usize)> {
        None
    }

    /// Called once the compound's fields are known, regardless of wire order.
    fn finish(self, _compound: &NbtCompound) {}
}

impl NbtFilter for () {
    fn field(&mut self, _: &NbtCompound, _: &str, _: usize) -> Option<Self> {
        Some(())
    }
}

pub fn decode_filtered(
    input: &[u8],
    limits: &DecodeLimits,
    filter: impl NbtFilter,
) -> Result<NbtRoot, NbtError> {
    let data = decompress(input, limits)?;
    let mut decoder = Decoder::with_input(data, limits);
    let root = decoder.read_root(filter)?;

    // The read past the root verifies the final gzip trailer as well.
    if decoder.data.ensure(decoder.pos, 1)? != 0 {
        return Err(NbtError::new(
            NbtErrorCode::TrailingBytes,
            decoder.pos,
            "trailing bytes after root tag",
        ));
    }

    Ok(root)
}

fn decompress<'a>(input: &'a [u8], limits: &DecodeLimits) -> Result<Input<'a>, NbtError> {
    if input.len() > limits.max_input_bytes {
        return Err(limit_error(
            0,
            format!(
                "input size {} exceeds limit {}",
                input.len(),
                limits.max_input_bytes
            ),
        ));
    }

    match detect_compression(input) {
        Compression::Uncompressed => {
            if input.len() > limits.max_decompressed_bytes {
                return Err(limit_error(
                    0,
                    format!(
                        "uncompressed size {} exceeds limit {}",
                        input.len(),
                        limits.max_decompressed_bytes
                    ),
                ));
            }
            Ok(Input::borrowed(input))
        }
        Compression::Gzip => Input::stream(
            flate2::bufread::MultiGzDecoder::new(input),
            limits.max_decompressed_bytes,
        ),
        Compression::Zlib => Input::stream(
            flate2::bufread::ZlibDecoder::new(input),
            limits.max_decompressed_bytes,
        ),
    }
}

// A complete NBT string fits even when it straddles two reads. Larger arrays
// are converted in batches; no read depends on a gzip member's boundaries.
const CHUNK: usize = 128 << 10;

struct Input<'a> {
    current: Cow<'a, [u8]>,
    reader: Option<Box<dyn Read + 'a>>,
    base: usize,
    limit: usize,
}

impl<'a> Input<'a> {
    fn borrowed(bytes: &'a [u8]) -> Self {
        Self {
            current: Cow::Borrowed(bytes),
            reader: None,
            base: 0,
            limit: bytes.len(),
        }
    }

    fn stream(reader: impl Read + 'a, limit: usize) -> Result<Self, NbtError> {
        let mut input = Self {
            current: Cow::Owned(Vec::with_capacity(CHUNK)),
            reader: Some(Box::new(reader)),
            base: 0,
            limit,
        };
        input.refill(0)?;
        Ok(input)
    }

    #[inline]
    fn available(&self, pos: usize) -> usize {
        self.current.len() - (pos - self.base)
    }

    #[inline]
    fn ensure(&mut self, pos: usize, len: usize) -> Result<usize, NbtError> {
        if self.available(pos) < len && self.reader.is_some() {
            self.refill(pos)?;
        }
        Ok(self.available(pos))
    }

    fn refill(&mut self, pos: usize) -> Result<(), NbtError> {
        let mut filled = self.available(pos);
        let buf = self.current.to_mut();
        buf.copy_within(pos - self.base.., 0);
        self.base = pos;
        buf.resize(CHUNK, 0);
        let reader = self.reader.as_mut().unwrap();
        while filled < CHUNK {
            let read = reader.read(&mut buf[filled..]).map_err(|error| {
                NbtError::new(
                    NbtErrorCode::InvalidCompression,
                    pos + filled,
                    error.to_string(),
                )
            })?;
            if read == 0 {
                self.reader = None;
                buf.truncate(filled);
                break;
            }
            filled += read;
            if filled > self.limit - pos {
                return Err(limit_error(
                    pos,
                    format!("decompressed size exceeds limit {}", self.limit),
                ));
            }
        }
        Ok(())
    }
}

struct Decoder<'a> {
    data: Input<'a>,
    pos: usize,
    limits: &'a DecodeLimits,
    tag_count: usize,
    total_bytes: usize,
    instance_bytes: usize,
}

impl<'a> Decoder<'a> {
    #[cfg(test)]
    fn new(data: &'a [u8], limits: &'a DecodeLimits) -> Self {
        Self::with_input(Input::borrowed(data), limits)
    }

    fn with_input(data: Input<'a>, limits: &'a DecodeLimits) -> Self {
        Self {
            data,
            pos: 0,
            limits,
            tag_count: 0,
            total_bytes: 0,
            instance_bytes: 0,
        }
    }

    fn read_root(&mut self, filter: impl NbtFilter) -> Result<NbtRoot, NbtError> {
        let tag_type = self.read_tag_type()?;
        if tag_type == NbtTagType::End {
            return Err(NbtError::new(
                NbtErrorCode::InvalidTag,
                self.pos.saturating_sub(1),
                "root tag cannot be end",
            ));
        }

        let name = self.read_string()?;
        let value = self.read_payload(tag_type, 0, filter)?;
        Ok(NbtRoot { name, value })
    }

    #[inline]
    fn check_tags(&mut self, depth: usize, count: usize) -> Result<(), NbtError> {
        if depth > self.limits.max_depth {
            return Err(limit_error(
                self.pos,
                format!("maximum NBT depth {} exceeded", self.limits.max_depth),
            ));
        }

        self.tag_count = self
            .tag_count
            .checked_add(count)
            .ok_or_else(|| limit_error(self.pos, "tag count overflow"))?;
        if self.tag_count > self.limits.max_tags {
            return Err(limit_error(
                self.pos,
                format!("tag count exceeds limit {}", self.limits.max_tags),
            ));
        }

        Ok(())
    }

    fn read_payload(
        &mut self,
        tag_type: NbtTagType,
        depth: usize,
        filter: impl NbtFilter,
    ) -> Result<NbtValue, NbtError> {
        self.check_tags(depth, 1)?;
        match tag_type {
            NbtTagType::End => Err(NbtError::new(
                NbtErrorCode::InvalidTag,
                self.pos,
                "end tag has no payload",
            )),
            NbtTagType::Byte => Ok(NbtValue::Byte(self.read_i8()?)),
            NbtTagType::Short => Ok(NbtValue::Short(self.read_i16()?)),
            NbtTagType::Int => Ok(NbtValue::Int(self.read_i32()?)),
            NbtTagType::Long => Ok(NbtValue::Long(self.read_i64()?)),
            NbtTagType::Float => Ok(NbtValue::Float(self.read_f32()?)),
            NbtTagType::Double => Ok(NbtValue::Double(self.read_f64()?)),
            NbtTagType::ByteArray => self.read_byte_array(),
            NbtTagType::String => Ok(NbtValue::String(self.read_string()?)),
            NbtTagType::List => self.read_list(depth, filter),
            NbtTagType::Compound => self.read_compound(depth, filter),
            NbtTagType::IntArray => self.read_int_array(),
            NbtTagType::LongArray => self.read_long_array(),
        }
    }

    fn read_compound(
        &mut self,
        depth: usize,
        mut filter: impl NbtFilter,
    ) -> Result<NbtValue, NbtError> {
        let mut compound = NbtCompound::default();

        loop {
            let tag_type = self.read_tag_type()?;
            if tag_type == NbtTagType::End {
                break;
            }

            let offset = self.pos;
            let len = self.string_len()?;
            let bytes = self.read_exact(len)?;
            let name = match std::str::from_utf8(bytes) {
                Ok(name) => Cow::Borrowed(name),
                Err(_) => java_utf8(bytes, offset, true)?,
            };
            let Some(child) = filter.field(&compound, &name, offset) else {
                self.skip_payload(tag_type, depth + 1)?;
                continue;
            };
            let name = name.into_owned();
            self.add_allocation(len, offset)?;
            let value = if self.limits.ignore_block_entity_nbt
                && name == "TileEntities"
                && tag_type == NbtTagType::List
            {
                self.skip_payload(tag_type, depth + 1)?;
                NbtValue::List(empty_list())
            } else if tag_type == NbtTagType::LongArray {
                self.check_tags(depth + 1, 1)?;
                self.long_array(filter.repetitions(&compound, &name))?
            } else {
                self.read_payload(tag_type, depth + 1, child)?
            };
            self.add_allocation(64usize.saturating_add(name.len()), self.pos)?;
            compound.insert(name, value);
        }

        filter.finish(&compound);
        Ok(NbtValue::Compound(compound))
    }

    fn read_list(&mut self, depth: usize, filter: impl NbtFilter) -> Result<NbtValue, NbtError> {
        let offset = self.pos;
        let (element_type, len) = self.list_header()?;
        if element_type == NbtTagType::Compound
            && depth == 3
            && len >= 1024
            && filter.instance_entities()
        {
            return self.read_instances(depth + 1, len, filter);
        }
        let reserved = len
            .checked_mul(std::mem::size_of::<NbtValue>())
            .ok_or_else(|| limit_error(offset, "list allocation overflow"))?;
        self.add_allocation(reserved, offset)?;

        // Position, rotation and transform lists are contiguous words. Check
        // their depth and tag count once, then convert directly from the window.
        let values = match element_type {
            NbtTagType::Float if len > 0 => {
                self.check_tags(depth + 1, len)?;
                self.words(len, |word| NbtValue::Float(f32::from_be_bytes(word)))?
            }
            NbtTagType::Double if len > 0 => {
                self.check_tags(depth + 1, len)?;
                self.words(len, |word| NbtValue::Double(f64::from_be_bytes(word)))?
            }
            _ => {
                let mut values =
                    Vec::with_capacity(len.min(self.data.available(self.pos)).min(4096));
                for _ in 0..len {
                    values.push(self.read_payload(element_type, depth + 1, filter)?);
                }
                values
            }
        };
        Ok(NbtValue::List(NbtList::new(element_type, values)))
    }

    fn list_header(&mut self) -> Result<(NbtTagType, usize), NbtError> {
        let element_type = self.read_tag_type()?;
        let offset = self.pos;
        let len = self.read_len(self.limits.max_list_len)?;

        if element_type == NbtTagType::End && len != 0 {
            return Err(NbtError::new(
                NbtErrorCode::InvalidTag,
                offset,
                "non-empty list cannot use end as its element type",
            ));
        }

        // Every element consumes at least one byte (a compound needs its end
        // tag, a scalar its payload). Reject impossible lengths before
        // reserving the element table, so a tiny truncated input cannot force a
        // large allocation.
        let remaining = self.remaining();
        if len > remaining {
            return Err(NbtError::new(
                NbtErrorCode::TruncatedInput,
                offset,
                format!("list declares {len} elements, only {remaining} bytes remain"),
            ));
        }

        Ok((element_type, len))
    }

    /// Advance past a tag payload without building it. Used for block entity
    /// data, which can be orders of magnitude larger than the block array.
    fn skip_payload(&mut self, tag_type: NbtTagType, depth: usize) -> Result<(), NbtError> {
        self.check_tags(depth, 1)?;
        match tag_type {
            NbtTagType::End => Err(NbtError::new(
                NbtErrorCode::InvalidTag,
                self.pos,
                "end tag has no payload",
            )),
            NbtTagType::Byte => self.skip_bytes(1),
            NbtTagType::Short => self.skip_bytes(2),
            NbtTagType::Int | NbtTagType::Float => self.skip_bytes(4),
            NbtTagType::Long | NbtTagType::Double => self.skip_bytes(8),
            NbtTagType::ByteArray => {
                let len = self.read_len(self.limits.max_array_len)?;
                self.skip_bytes(len)
            }
            NbtTagType::String => self.skip_string(),
            NbtTagType::List => {
                let (element_type, len) = self.list_header()?;
                if len != 0 && matches!(element_type, NbtTagType::Float | NbtTagType::Double) {
                    self.check_tags(depth + 1, len)?;
                    let width = if element_type == NbtTagType::Float {
                        4
                    } else {
                        8
                    };
                    return self.skip_bytes(
                        len.checked_mul(width)
                            .ok_or_else(|| limit_error(self.pos, "list size overflow"))?,
                    );
                }
                for _ in 0..len {
                    self.skip_payload(element_type, depth.saturating_add(1))?;
                }
                Ok(())
            }
            NbtTagType::Compound => loop {
                let child = self.read_tag_type()?;
                if child == NbtTagType::End {
                    break Ok(());
                }
                self.skip_string()?;
                self.skip_payload(child, depth.saturating_add(1))?;
            },
            NbtTagType::IntArray => {
                let len = self.read_len(self.limits.max_array_len)?;
                let size = len
                    .checked_mul(4)
                    .ok_or_else(|| limit_error(self.pos, "int array size overflow"))?;
                self.skip_bytes(size)
            }
            NbtTagType::LongArray => {
                let len = self.read_len(self.limits.max_array_len)?;
                let size = len
                    .checked_mul(8)
                    .ok_or_else(|| limit_error(self.pos, "long array size overflow"))?;
                self.skip_bytes(size)
            }
        }
    }

    fn skip_bytes(&mut self, len: usize) -> Result<(), NbtError> {
        let end = self.checked_end(len)?;
        while self.pos < end {
            let count = (end - self.pos).min(CHUNK);
            self.read_exact(count)?;
        }
        Ok(())
    }

    fn read_byte_array(&mut self) -> Result<NbtValue, NbtError> {
        let offset = self.pos;
        let len = self.read_len(self.limits.max_array_len)?;
        self.add_allocation(len, offset)?;
        self.checked_end(len)?;
        Ok(NbtValue::ByteArray(self.words(len, |[v]| v)?))
    }

    fn read_int_array(&mut self) -> Result<NbtValue, NbtError> {
        let offset = self.pos;
        let len = self.read_len(self.limits.max_array_len)?;
        let size = len
            .checked_mul(4)
            .ok_or_else(|| limit_error(offset, "int array allocation overflow"))?;
        self.ensure_available(size, offset, "int array")?;
        self.add_allocation(size, offset)?;

        Ok(NbtValue::IntArray(
            if self.data.available(self.pos) >= size {
                crate::endian::read_i32s(self.read_exact(size)?)
            } else {
                self.words(len, i32::from_be_bytes)?
            },
        ))
    }

    fn read_long_array(&mut self) -> Result<NbtValue, NbtError> {
        self.long_array(None)
    }

    fn long_array(&mut self, pattern: Option<(usize, usize)>) -> Result<NbtValue, NbtError> {
        let offset = self.pos;
        let len = self.read_len(self.limits.max_array_len)?;
        let size = len
            .checked_mul(8)
            .ok_or_else(|| limit_error(offset, "long array allocation overflow"))?;
        self.ensure_available(size, offset, "long array")?;
        if let Some((words, repeats)) = pattern
            && repeats > 1
            && size >= CHUNK
            && words.checked_mul(repeats) == Some(len)
            && size / repeats <= CHUNK
        {
            return self.repeated_longs(offset, size, repeats);
        }
        self.add_allocation(size, offset)?;

        Ok(NbtValue::LongArray(
            if self.data.available(self.pos) >= size {
                crate::endian::read_i64s(self.read_exact(size)?)
            } else {
                self.words(len, i64::from_be_bytes)?
            },
        ))
    }

    // For streams the remaining length is unknown. Grow with actual input,
    // never reserving a whole array on the strength of its length prefix.
    fn words<const N: usize, T>(
        &mut self,
        len: usize,
        convert: impl Fn([u8; N]) -> T,
    ) -> Result<Vec<T>, NbtError> {
        let available = self.data.available(self.pos) / N;
        if len <= available {
            let bytes = self.read_exact(len * N)?;
            return Ok(bytes
                .as_chunks::<N>()
                .0
                .iter()
                .copied()
                .map(convert)
                .collect());
        }
        self.append_words(Vec::with_capacity(available), len, convert)
    }

    fn append_words<const N: usize, T>(
        &mut self,
        mut dst: Vec<T>,
        len: usize,
        convert: impl Fn([u8; N]) -> T,
    ) -> Result<Vec<T>, NbtError> {
        while dst.len() < len {
            let count = (self.data.ensure(self.pos, N)? / N)
                .max(1)
                .min(len - dst.len());
            let bytes = self.read_exact(count * N)?;
            if dst.len() + count > dst.capacity() && dst.capacity() > len / 2 {
                dst.reserve_exact(len - dst.len());
            }
            dst.extend(bytes.as_chunks::<N>().0.iter().copied().map(&convert));
        }
        Ok(dst)
    }

    #[inline]
    fn string_len(&mut self) -> Result<usize, NbtError> {
        let offset = self.pos;
        let len = usize::from(self.read_u16()?);
        if len > self.limits.max_string_bytes {
            return Err(limit_error(
                offset,
                format!(
                    "string length {len} exceeds limit {}",
                    self.limits.max_string_bytes
                ),
            ));
        }

        Ok(len)
    }

    #[inline]
    fn read_string(&mut self) -> Result<String, NbtError> {
        let offset = self.pos;
        let len = self.string_len()?;
        self.add_allocation(len, offset)?;
        Ok(java_utf8(self.read_exact(len)?, offset, true)?.into_owned())
    }

    fn skip_string(&mut self) -> Result<(), NbtError> {
        let offset = self.pos;
        let len = self.string_len()?;
        java_utf8(self.read_exact(len)?, offset, false)?;
        Ok(())
    }

    #[inline]
    fn read_len(&mut self, max: usize) -> Result<usize, NbtError> {
        let offset = self.pos;
        let value = self.read_i32()?;
        if value < 0 {
            return Err(NbtError::new(
                NbtErrorCode::InvalidTag,
                offset,
                format!("negative length {value}"),
            ));
        }

        let len = usize::try_from(value)
            .map_err(|_| limit_error(offset, "length does not fit in usize"))?;
        if len > max {
            return Err(limit_error(
                offset,
                format!("length {len} exceeds limit {max}"),
            ));
        }
        Ok(len)
    }

    #[inline]
    fn read_tag_type(&mut self) -> Result<NbtTagType, NbtError> {
        let offset = self.pos;
        let byte = self.read_u8()?;
        NbtTagType::from_u8(byte).ok_or_else(|| {
            NbtError::new(
                NbtErrorCode::InvalidTag,
                offset,
                format!("unknown tag type {byte}"),
            )
        })
    }

    fn checked_end(&self, len: usize) -> Result<usize, NbtError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| limit_error(self.pos, "read offset overflow"))?;
        if len > self.remaining() {
            return Err(NbtError::new(
                NbtErrorCode::TruncatedInput,
                self.pos,
                format!("need {len} bytes, have {}", self.remaining()),
            ));
        }

        Ok(end)
    }

    #[inline]
    fn read_exact(&mut self, len: usize) -> Result<&[u8], NbtError> {
        if self.data.ensure(self.pos, len)? < len {
            return Err(NbtError::new(
                NbtErrorCode::TruncatedInput,
                self.pos,
                format!("need {len} bytes, have {}", self.data.available(self.pos)),
            ));
        }
        let start = self.pos - self.data.base;
        self.pos += len;
        Ok(&self.data.current[start..start + len])
    }

    #[inline]
    fn read_u8(&mut self) -> Result<u8, NbtError> {
        Ok(self.read_exact(1)?[0])
    }

    fn read_i8(&mut self) -> Result<i8, NbtError> {
        Ok(self.read_u8()? as i8)
    }

    #[inline]
    fn read_u16(&mut self) -> Result<u16, NbtError> {
        let bytes = self.read_exact(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn read_i16(&mut self) -> Result<i16, NbtError> {
        let bytes = self.read_exact(2)?;
        Ok(i16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn read_i32(&mut self) -> Result<i32, NbtError> {
        let bytes = self.read_exact(4)?;
        Ok(i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn read_i64(&mut self) -> Result<i64, NbtError> {
        let bytes = self.read_exact(8)?;
        Ok(i64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    fn read_f32(&mut self) -> Result<f32, NbtError> {
        Ok(f32::from_bits(self.read_i32()? as u32))
    }

    fn read_f64(&mut self) -> Result<f64, NbtError> {
        Ok(f64::from_bits(self.read_i64()? as u64))
    }

    fn remaining(&self) -> usize {
        if self.data.reader.is_some() {
            self.data.limit - self.pos
        } else {
            self.data.available(self.pos)
        }
    }

    /// Reject a declared payload that cannot possibly fit in the remaining
    /// input before reserving memory for it.
    fn ensure_available(&self, bytes: usize, offset: usize, label: &str) -> Result<(), NbtError> {
        let remaining = self.remaining();
        if bytes > remaining {
            return Err(NbtError::new(
                NbtErrorCode::TruncatedInput,
                offset,
                format!("{label} needs {bytes} bytes, only {remaining} bytes remain"),
            ));
        }
        Ok(())
    }

    #[inline]
    fn add_allocation(&mut self, bytes: usize, offset: usize) -> Result<(), NbtError> {
        self.total_bytes = self
            .total_bytes
            .checked_add(bytes)
            .ok_or_else(|| limit_error(offset, "allocation budget overflow"))?;
        if self.total_bytes > self.limits.max_total_bytes {
            return Err(limit_error(
                offset,
                format!(
                    "decoded allocation {} exceeds limit {}",
                    self.total_bytes, self.limits.max_total_bytes
                ),
            ));
        }
        Ok(())
    }
}

fn limit_error(offset: usize, message: impl Into<String>) -> NbtError {
    NbtError::new(NbtErrorCode::LimitExceeded, offset, message)
}

fn empty_list() -> NbtList {
    NbtList::new(NbtTagType::End, Vec::new())
}

// Java modified UTF-8 adds encoded NUL and UTF-16 surrogate pairs to the
// standard sequences accepted here. Validate skipped text without allocating.
fn java_utf8(mut bytes: &[u8], offset: usize, retain: bool) -> Result<Cow<'_, str>, NbtError> {
    let mut decoded = String::new();
    loop {
        let error = match std::str::from_utf8(bytes) {
            Ok(text) if decoded.is_empty() => return Ok(Cow::Borrowed(text)),
            Ok(text) => {
                decoded.push_str(text);
                return Ok(Cow::Owned(decoded));
            }
            Err(error) => error,
        };
        let (valid, rest) = bytes.split_at(error.valid_up_to());
        let (ch, tail) = match rest {
            [0xc0, 0x80, tail @ ..] => ('\0', tail),
            [
                0xed,
                a @ 0xa0..=0xaf,
                b @ 0x80..=0xbf,
                0xed,
                c @ 0xb0..=0xbf,
                d @ 0x80..=0xbf,
                tail @ ..,
            ] => {
                let high = u32::from(a & 15) << 6 | u32::from(b & 63);
                let low = u32::from(c & 15) << 6 | u32::from(d & 63);
                (char::from_u32(0x10000 + (high << 10) + low).unwrap(), tail)
            }
            _ => {
                return Err(NbtError::new(
                    NbtErrorCode::InvalidUtf8,
                    offset,
                    error.to_string(),
                ));
            }
        };
        if retain {
            decoded.push_str(std::str::from_utf8(valid).unwrap());
            decoded.push(ch);
        }
        bytes = tail;
    }
}

#[cfg(test)]
mod bench;

#[cfg(test)]
mod chunks;
