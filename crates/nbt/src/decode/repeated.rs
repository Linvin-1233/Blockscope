use super::{CHUNK, Decoder, NbtCompound, NbtError, NbtFilter, NbtValue, limit_error};
use crate::endian::read_i64s;

impl Decoder<'_> {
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
            if let Some((words, repeats)) = filter.repetitions(parent, name)
                && repeats > 1
                && words.checked_mul(repeats) == Some(len)
                && size / repeats <= CHUNK
            {
                return self.repeated_longs(offset, size, repeats);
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

    fn repeated_longs(
        &mut self,
        offset: usize,
        size: usize,
        repeats: usize,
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
