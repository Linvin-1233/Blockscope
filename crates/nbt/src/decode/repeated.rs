use super::{
    CHUNK, Decoder, NbtCompound, NbtError, NbtFilter, NbtList, NbtTagType, NbtValue, limit_error,
};
use crate::endian::read_i64s;

impl Decoder<'_> {
    pub(super) fn shared_strings(&mut self, count: usize) -> Result<NbtList, NbtError> {
        let first = self.read_string()?;
        for i in 1..count {
            let offset = self.pos;
            let len = self.string_len()?;
            let bytes = self.read_exact(len)?;
            if first.as_bytes() != bytes {
                let value = super::java_utf8(bytes, offset, true)?.into_owned();
                self.add_allocation(first.len() * (i - 1) + len, offset)?;
                let mut values = vec![NbtValue::String(first); i];
                super::reserve_batch(&mut values, 1, count);
                values.push(NbtValue::String(value));
                for _ in i + 1..count {
                    super::reserve_batch(&mut values, 1, count);
                    values.push(NbtValue::String(self.read_string()?));
                }
                return Ok(NbtList::new(NbtTagType::String, values));
            }
        }
        Ok(NbtList::repeated_string(first, count))
    }

    pub(super) fn long_array<F: NbtFilter>(
        &mut self,
        field: Option<(&mut F, &NbtCompound, &str, usize)>,
    ) -> Result<NbtValue, NbtError> {
        let offset = self.pos;
        let len = self.read_len(self.limits.max_array_len)?;
        let size = len
            .checked_mul(8)
            .ok_or_else(|| limit_error(offset, "long array allocation overflow"))?;
        self.ensure_available(size, offset, "long array")?;
        if size >= CHUNK
            && let Some((filter, parent, name, field_offset)) = field
        {
            if filter.defer_long_array(parent, name, field_offset) {
                self.skip_bytes(size)?;
                return Ok(NbtValue::LongArray(Vec::new()));
            }
            let discard = filter.discard_long_array(name);
            if let Some((words, repeats)) = filter.repetitions(parent, name)
                && repeats > 1
                && words.checked_mul(repeats) == Some(len)
                && size / repeats <= CHUNK
            {
                return self.repeated_longs(offset, size, repeats, discard);
            }
            if discard {
                self.add_allocation(size, offset)?;
                return self.discard_longs(size);
            }
            if filter.verified_long_array(name) {
                self.add_allocation(size, offset)?;
                // Leave zero pages untouched. Sparse block arrays often have
                // entire layers of palette index zero above the terrain.
                let mut words = vec![0; len];
                for batch in words.chunks_mut(CHUNK / 8) {
                    let bytes = self.read_exact(size_of_val(batch))?;
                    for (dst, src) in batch.chunks_mut(512).zip(bytes.chunks(4096)) {
                        if src != [0; 4096] {
                            for (out, word) in dst.iter_mut().zip(src.as_chunks::<8>().0) {
                                *out = i64::from_be_bytes(*word);
                            }
                        }
                    }
                }
                return Ok(NbtValue::LongArray(words));
            }
        }
        self.add_allocation(size, offset)?;
        Ok(NbtValue::LongArray(
            if self.data.available(self.pos) >= size {
                read_i64s(self.read_exact(size)?)
            } else {
                self.words(len, i64::from_be_bytes)?
            },
        ))
    }

    fn discard_longs(&mut self, mut bytes: usize) -> Result<NbtValue, NbtError> {
        // Keep refill boundaries and truncation diagnostics identical to append_words.
        while bytes > 0 {
            bytes -= self.word_batch::<8>(bytes / 8)?.len();
        }
        Ok(NbtValue::LongArray(Vec::new()))
    }

    fn repeated_longs(
        &mut self,
        offset: usize,
        size: usize,
        repeats: usize,
        discard: bool,
    ) -> Result<NbtValue, NbtError> {
        let stride = size / repeats;
        self.add_allocation(stride, offset)?;
        let first = self.read_exact(stride)?.to_vec();
        let mut seen = 1;
        while seen < repeats {
            let count = (CHUNK / stride).min(repeats - seen);
            let batch = self.read_exact(stride * count)?;
            if !batch.chunks_exact(stride).all(|chunk| chunk == first) {
                // Replay only this batch, still in the input window. Charge
                // the literal array before reconstructing the verified prefix.
                self.add_allocation(size - stride, offset)?;
                self.pos -= stride * count;
                if discard {
                    return self.discard_longs(size - seen * stride);
                }
                let words = read_i64s(&first).repeat(seen);
                return self
                    .append_words(words, size / 8, i64::from_be_bytes)
                    .map(NbtValue::LongArray);
            }
            seen += count;
        }
        Ok(NbtValue::RepeatedLongArray(
            read_i64s(&first).into_boxed_slice(),
            repeats,
        ))
    }
}
