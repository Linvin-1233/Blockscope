use std::collections::BTreeSet;
use std::sync::OnceLock;
mod scan;

/// Tightly packed palette indices in the litematic `BlockStates` layout.
#[derive(Debug, Clone)]
pub struct PackedIndices {
    bits: u8,
    longs: Vec<i64>,
    repeats: usize,
    expanded: OnceLock<Vec<i64>>,
    volume: u64,
    used: OnceLock<UsedIds>,
}

impl PartialEq for PackedIndices {
    fn eq(&self, other: &Self) -> bool {
        self.bits == other.bits
            && self.volume == other.volume
            && if self.repeats == other.repeats {
                self.longs == other.longs
            } else {
                (0..self.longs.len() * self.repeats).all(|i| self.word(i) == other.word(i))
            }
    }
}

impl Eq for PackedIndices {}

// IDs before the first gap are their own dense indices and need no storage.
#[derive(Debug, Clone)]
struct UsedIds {
    prefix: usize,
    sparse: Box<[u32]>,
}

impl UsedIds {
    fn from_sorted(ids: impl Iterator<Item = u32>) -> Self {
        let mut ids = ids.peekable();
        let mut prefix = 0;
        while ids.next_if(|&id| id as usize == prefix).is_some() {
            prefix += 1;
        }
        Self {
            prefix,
            sparse: ids.collect(),
        }
    }
}

impl PackedIndices {
    /// Minimum bit width used by litematic, even for a single palette entry.
    pub const MIN_BITS: u8 = 2;

    pub fn new(bits: u8, longs: Vec<i64>, volume: u64) -> Option<Self> {
        Self::from_pattern(bits, longs, volume, 1)
    }

    pub fn from_pattern(bits: u8, longs: Vec<i64>, volume: u64, repeats: usize) -> Option<Self> {
        if bits == 0 || bits > 32 || repeats == 0 {
            return None;
        }

        let expected = Self::expected_long_count(volume, bits)?;
        if repeats > 1 && (volume == 0 || !(volume * u64::from(bits)).is_multiple_of(64)) {
            return None;
        }
        if longs.len().checked_mul(repeats)? as u64 != expected {
            return None;
        }

        Some(Self {
            bits,
            longs,
            repeats,
            expanded: OnceLock::new(),
            volume,
            used: OnceLock::new(),
        })
    }

    pub fn bits_for_palette(palette_len: usize) -> u8 {
        assert!(palette_len > 0, "palette must not be empty");
        let required = (usize::BITS - (palette_len - 1).leading_zeros()) as u8;
        required.max(Self::MIN_BITS)
    }

    pub fn expected_long_count(volume: u64, bits: u8) -> Option<u64> {
        let total_bits = volume.checked_mul(u64::from(bits))?;
        Some(total_bits.div_ceil(64))
    }

    /// Pack a slice of values using the litematic layout. Useful for fixtures.
    pub fn from_values(bits: u8, values: &[u32]) -> Option<Self> {
        if bits == 0 || bits > 32 {
            return None;
        }

        let volume = u64::try_from(values.len()).ok()?;
        let long_count = Self::expected_long_count(volume, bits)?;
        let mut longs = vec![0i64; usize::try_from(long_count).ok()?];
        let mask = (1u64 << bits) - 1;

        for (index, value) in values.iter().enumerate() {
            if u64::from(*value) > mask {
                return None;
            }
            set_at(&mut longs, bits, index as u64, *value);
        }

        Self::new(bits, longs, volume)
    }

    pub fn bits(&self) -> u8 {
        self.bits
    }

    /// Materialize a contiguous array only for callers that explicitly need one.
    pub fn longs(&self) -> &[i64] {
        if self.repeats == 1 {
            &self.longs
        } else {
            self.expanded
                .get_or_init(|| self.longs.repeat(self.repeats))
        }
    }

    pub fn word_pattern(&self) -> (&[i64], usize) {
        (&self.longs, self.repeats)
    }

    #[inline]
    pub fn word(&self, index: usize) -> i64 {
        self.longs.get(index).copied().unwrap_or_else(|| {
            assert!(index < self.longs.len() * self.repeats);
            self.longs[index % self.longs.len()]
        })
    }

    pub fn volume(&self) -> u64 {
        self.volume
    }

    /// Scale work by stored input, not by the expanded size of a pattern.
    pub fn scan_workers(words: usize) -> usize {
        // One MiB of packed input amortizes starting a scoped worker. Keep
        // the decoder's eight-worker budget independent of render settings.
        let jobs = words.div_ceil((1 << 20) / size_of::<i64>());
        if cfg!(target_arch = "wasm32") || jobs <= 1 {
            1
        } else {
            crate::worker_count(0, jobs.min(8))
        }
    }

    /// Estimated heap bytes held by the packed words and cached palette IDs.
    pub fn heap_bytes(&self) -> u64 {
        let ids = self.used.get().map_or(0, |used| size_of_val(&*used.sparse));
        let words = self.longs.capacity() + self.expanded.get().map_or(0, Vec::capacity);
        words as u64 * size_of::<i64>() as u64 + ids as u64
    }

    pub(crate) fn cache_used_ids(&self, counts: &[u64]) {
        self.used.get_or_init(|| {
            UsedIds::from_sorted(
                counts
                    .iter()
                    .enumerate()
                    .filter_map(|(id, &count)| (count != 0).then_some(id as u32)),
            )
        });
    }

    #[inline]
    fn usage(&self) -> &UsedIds {
        // Standalone regions may never go through scene statistics. Bound
        // temporary storage by distinct IDs, not the packed bit width.
        self.used.get_or_init(|| {
            let mut ids = BTreeSet::new();
            for id in self.iter() {
                ids.insert(id);
            }
            UsedIds::from_sorted(ids.into_iter())
        })
    }

    pub(crate) fn used_ids(&self, palette_len: usize) -> impl ExactSizeIterator<Item = usize> + '_ {
        let used = self.usage();
        let sparse_len = used
            .sparse
            .partition_point(|&id| (id as usize) < palette_len);
        let len = used.prefix.min(palette_len) + sparse_len;
        (0..len).map(move |index| {
            if index < used.prefix {
                index
            } else {
                used.sparse[index - used.prefix] as usize
            }
        })
    }

    #[inline]
    pub(crate) fn used_index(&self, id: usize) -> Option<usize> {
        let used = self.usage();
        if id < used.prefix {
            return Some(id);
        }
        let position = used.sparse.binary_search(&u32::try_from(id).ok()?).ok()?;
        Some(used.prefix + position)
    }

    /// Read one entry. `index` must be lower than `volume`.
    #[inline]
    pub fn get(&self, index: u64) -> u32 {
        assert!(index < self.volume, "packed index out of range");

        let bits = u64::from(self.bits);
        let start_offset = index * bits;
        let start_array = (start_offset / 64) as usize;
        let end_array = (((index + 1) * bits) - 1) / 64;
        let start_bit = (start_offset % 64) as u32;
        let mask = (1u64 << self.bits) - 1;
        let first = self.word(start_array) as u64;

        if start_array == end_array as usize {
            ((first >> start_bit) & mask) as u32
        } else {
            let second = self.word(end_array as usize) as u64;
            (((first >> start_bit) | (second << (64 - start_bit))) & mask) as u32
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.cursor()
    }

    /// Sequential decoder with a one-word buffer. Random `get` calls recompute
    /// the word and bit offset for every index; scanning uses this cursor.
    pub(crate) fn cursor(&self) -> PackedCursor<'_> {
        PackedCursor {
            states: self,
            remaining: self.volume,
            next_long: 0,
            buffer: 0,
            buffered: 0,
        }
    }
}

pub(crate) struct PackedCursor<'a> {
    states: &'a PackedIndices,
    remaining: u64,
    next_long: usize,
    buffer: u64,
    buffered: u32,
}

impl Iterator for PackedCursor<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }

        let bits = u32::from(self.states.bits);
        let mask = (1u64 << bits) - 1;
        let value = if self.buffered >= bits {
            let value = (self.buffer & mask) as u32;
            self.buffer >>= bits;
            self.buffered -= bits;
            value
        } else {
            let word = self.states.word(self.next_long) as u64;
            self.next_long += 1;

            let low = self.buffered;
            let need = bits - low;
            let low_mask = (1u64 << low) - 1;
            let need_mask = (1u64 << need) - 1;
            let value = ((self.buffer & low_mask) | ((word & need_mask) << low)) as u32;
            self.buffer = word >> need;
            self.buffered = 64 - need;
            value
        };

        self.remaining -= 1;
        Some(value)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = usize::try_from(self.remaining).unwrap_or(usize::MAX);
        (remaining, Some(remaining))
    }
}

fn set_at(longs: &mut [i64], bits: u8, index: u64, value: u32) {
    let bits = u64::from(bits);
    let start_offset = index * bits;
    let start_array = (start_offset / 64) as usize;
    let end_array = (((index + 1) * bits) - 1) / 64;
    let start_bit = (start_offset % 64) as u32;
    let mask = (1u64 << bits) - 1;
    let value = u64::from(value);

    let first = longs[start_array] as u64;
    let cleared = first & !(mask << start_bit);
    longs[start_array] = (cleared | ((value & mask) << start_bit)) as i64;

    if start_array != end_array as usize {
        let end_offset = 64 - start_bit;
        let high_bits = bits - u64::from(end_offset);
        let second = longs[end_array as usize] as u64;
        let shifted = (second >> high_bits) << high_bits;
        let tail = (value & mask) >> end_offset;
        longs[end_array as usize] = (shifted | tail) as i64;
    }
}

#[cfg(test)]
mod tests {
    use super::PackedIndices;

    #[test]
    fn cursor_matches_random_access() {
        for bits in 2..=32 {
            let count = 1000;
            let mask = if bits == 32 {
                u32::MAX
            } else {
                (1u32 << bits) - 1
            };
            let values: Vec<u32> = (0..count).map(|index| (index as u32 * 37) & mask).collect();
            let packed = PackedIndices::from_values(bits, &values).unwrap();
            let decoded: Vec<u32> = packed.iter().collect();
            assert_eq!(decoded, values, "bits={bits}");
        }
    }
}

#[cfg(test)]
mod bench;
