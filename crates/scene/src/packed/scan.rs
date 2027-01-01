use super::PackedIndices;
use std::ops::Range;

impl PackedIndices {
    /// Visit `(palette ID, run length)` in storage order, stopping at the
    /// start of the first rejected run. The range must fit in the volume.
    pub fn scan(&self, range: Range<u64>, mut visit: impl FnMut(u32, u64) -> bool) -> Option<u64> {
        assert!(range.end <= self.volume);
        let mut pos = range.start;
        // Every 64 indices occupy exactly `bits` words. Only complete groups
        // can use this shortcut: padding in the last word is unconstrained.
        if self.repeats == 1 {
            while pos < range.end && !pos.is_multiple_of(64) {
                if !visit(self.get(pos), 1) {
                    return Some(pos);
                }
                pos += 1;
            }
            let end = range.end / 64 * 64;
            if pos < end {
                let bits = self.bits as usize;
                let words = &self.longs[(pos / 64) as usize * bits..(end / 64) as usize * bits];
                macro_rules! dispatch {
                    ($($width:literal),*) => {
                        match bits {
                            $($width => groups::<$width>(words, &mut visit),)*
                            _ => return (pos..range.end).find(|&i| !visit(self.get(i), 1)),
                        }
                    }
                }
                if let Some(offset) = dispatch!(3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16) {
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
        // Four adjacent IDs fit in 64 bits at these widths.
        for i in (0..64).step_by(4) {
            let start = i * B;
            let shift = start % 64;
            let mut value = group[start / 64] as u64 >> shift;
            if shift + 4 * B > 64 {
                value |= (group[start / 64 + 1] as u64) << (64 - shift);
            }
            for lane in 0..4 {
                if !visit((value >> (lane * B)) as u32 & ((1 << B) - 1), 1) {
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
    fn scan_preserves_cross_word_ids_and_first_failure_in_unaligned_ranges() {
        for bits in 3..=32 {
            let mask = u32::MAX >> (32 - bits);
            let mut ids = vec![0; 267];
            for (i, id) in ids[128..].iter_mut().enumerate() {
                *id = (i as u32).wrapping_mul(0x9e3779b9) & mask;
            }
            let packed = PackedIndices::from_values(bits, &ids).unwrap();
            let mut decoded = Vec::new();
            let rejected = packed.scan(5..265, |id, count| {
                if decoded.len() == 166 {
                    return false;
                }
                decoded.extend(std::iter::repeat_n(id, count as usize));
                true
            });
            assert_eq!(rejected, Some(171));
            assert_eq!(decoded, ids[5..171]);
        }
    }
}
