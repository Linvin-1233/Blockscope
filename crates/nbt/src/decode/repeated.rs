use super::{CHUNK, Decoder, NbtError, NbtValue};
use crate::endian::read_i64s;

impl Decoder<'_> {
    pub(super) fn repeated_longs(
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
