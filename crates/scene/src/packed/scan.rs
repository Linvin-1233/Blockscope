use super::PackedIndices;
use std::ops::Range;

impl PackedIndices {
    /// Find the first cell whose ID falls outside the region palette.
    pub fn first_invalid(&self, palette_len: u64) -> Option<u64> {
        if palette_len >= 1u64 << self.bits {
            return None;
        }
        if self.bits == 2 {
            // Check all 32 lanes at once. Decode the suspect word normally to
            // ignore final padding and preserve the exact first error position.
            const LOW: u64 = 0x5555_5555_5555_5555;
            let word = self.longs.iter().position(|&word| {
                let word = word as u64;
                match palette_len {
                    1 => word != 0,
                    2 => word & !LOW != 0,
                    3 => word & (word >> 1) & LOW != 0,
                    _ => true,
                }
            })?;
            return (word as u64 * 32..self.volume)
                .find(|&i| u64::from(self.get(i)) >= palette_len);
        }
        let workers = Self::scan_workers(self.longs.len());
        let check = |i| self.scan_partition(i, workers, |id, _| u64::from(id) < palette_len);
        if workers == 1 {
            return check(0);
        }
        std::thread::scope(|scope| {
            let tasks = (0..workers)
                .map(|i| scope.spawn(move || check(i)))
                .collect::<Vec<_>>();
            // Interleaved partitions can each contain an invalid cell.
            tasks
                .into_iter()
                .filter_map(|task| task.join().unwrap())
                .min()
        })
    }

    /// Distribute batches across workers so that one worker does
    /// not get all the dense layers and another only empty space.
    pub(crate) fn scan_partition(
        &self,
        worker: usize,
        workers: usize,
        mut visit: impl FnMut(u32, u64) -> bool,
    ) -> Option<u64> {
        const BATCH: u64 = 1 << 16;
        for batch in (worker as u64..self.volume.div_ceil(BATCH)).step_by(workers) {
            let pos = batch * BATCH;
            let end = pos.saturating_add(BATCH).min(self.volume);
            if let Some(index) = self.scan(pos..end, &mut visit) {
                return Some(index);
            }
        }
        None
    }

    /// Visit `(palette ID, run length)` in storage order, stopping at the
    /// start of the first rejected run. Batches always begin on a word boundary.
    fn scan(&self, range: Range<u64>, mut visit: impl FnMut(u32, u64) -> bool) -> Option<u64> {
        debug_assert!(range.start.is_multiple_of(64));
        let mut pos = range.start;
        // Every 64 indices occupy exactly `bits` words. Only complete groups
        // can use this shortcut: padding in the last word is unconstrained.
        if self.repeats == 1 {
            let end = range.end / 64 * 64;
            if pos < end {
                let bits = self.bits as usize;
                let words = &self.longs[(pos / 64) as usize * bits..(end / 64) as usize * bits];
                macro_rules! dispatch {
                    ($($width:literal),*) => {
                        match bits {
                            $($width => groups::<$width>(words, &mut visit),)*
                            _ => unreachable!("invalid packed index width"),
                        }
                    }
                }
                if let Some(offset) = dispatch!(
                    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22,
                    23, 24, 25, 26, 27, 28, 29, 30, 31, 32
                ) {
                    return Some(pos + offset);
                }
                pos = end;
            }
        }
        (pos..range.end).find(|&i| !visit(self.get(i), 1))
    }
}

fn groups<const B: usize>(words: &[i64], visit: &mut impl FnMut(u32, u64) -> bool) -> Option<u64> {
    for (n, group) in words.as_chunks::<B>().0.iter().enumerate() {
        if group == &[0; B] {
            if !visit(0, 64) {
                return Some(n as u64 * 64);
            }
            continue;
        }
        // Keep each group of adjacent IDs within a single 64-bit value.
        let lanes = if B <= 16 { 4 } else { 2 };
        let mask = u32::MAX >> (32 - B);
        for i in (0..64).step_by(lanes) {
            let start = i * B;
            let shift = start % 64;
            let mut value = group[start / 64] as u64 >> shift;
            if shift + lanes * B > 64 {
                value |= (group[start / 64 + 1] as u64) << (64 - shift);
            }
            for lane in 0..lanes {
                if !visit((value >> (lane * B)) as u32 & mask, 1) {
                    return Some(n as u64 * 64 + (i + lane) as u64);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleaved_partitions_cover_the_tail_and_report_absolute_positions() {
        let mut ids = vec![0; 3 * 65536 + 1];
        ids[2 * 65536 + 21] = 5;
        ids[3 * 65536] = 7;
        let packed = PackedIndices::from_values(3, &ids).unwrap();
        let mut count = 0;
        for worker in 0..2 {
            let rejected = packed.scan_partition(worker, 2, |id, n| {
                count += n;
                id < 5
            });
            assert_eq!(rejected, Some([131093, 196608][worker]));
        }
        assert_eq!(count, 2 * 65536 + 23);
    }

    #[test]
    fn scan_preserves_cross_word_ids_and_first_failure() {
        for bits in 3..=32 {
            let mask = u32::MAX >> (32 - bits);
            let mut ids = vec![0; 267];
            for (i, id) in ids[128..].iter_mut().enumerate() {
                *id = (i as u32).wrapping_mul(0x9e3779b9) & mask;
            }
            let packed = PackedIndices::from_values(bits, &ids).unwrap();
            let mut decoded = Vec::new();
            let rejected = packed.scan_partition(0, 1, |id, count| {
                if decoded.len() == 171 {
                    return false;
                }
                decoded.extend(std::iter::repeat_n(id, count as usize));
                true
            });
            assert_eq!(rejected, Some(171));
            assert_eq!(decoded, ids[..171]);
        }
    }
}
