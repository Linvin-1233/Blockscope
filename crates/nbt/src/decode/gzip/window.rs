use zlib_rs::crc32::{crc32, crc32_combine};

// Appending a known string is an affine transformation of the running CRC.
// Tabulate the linear part for 258 * 2^j bytes and the constant for each
// possible repeated byte. Nine powers cover a 128 KiB refill.
#[derive(Clone, Copy)]
struct Power {
    shift: [[u32; 256]; 4],
    repeated: [u32; 256],
}

impl Power {
    const fn apply(&self, crc: u32) -> u32 {
        let [a, b, c, d] = crc.to_le_bytes();
        self.shift[0][a as usize]
            ^ self.shift[1][b as usize]
            ^ self.shift[2][c as usize]
            ^ self.shift[3][d as usize]
    }
}

// Build at compile time so the first short member pays no table setup.
// The reflected gzip CRC polynomial gives the CRC of one byte. Double
// that string seven times, append one byte and double again to reach 258.
const fn match_crc(byte: u32) -> u32 {
    let mut crc = !byte;
    let mut bits = 8;
    while bits != 0 {
        crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        bits -= 1;
    }
    let single = !crc;
    crc = single;
    let mut len = 1;
    while len < 128 {
        crc = crc32_combine(crc, crc, len);
        len *= 2;
    }
    crc = crc32_combine(crc, single, 1);
    crc32_combine(crc, crc, 129)
}

static POWERS: [Power; 9] = {
    let mut powers = [Power {
        shift: [[0; 256]; 4],
        repeated: [0; 256],
    }; 9];
    let mut j = 0;
    while j < powers.len() {
        let mut i = 0;
        while i < 256 {
            powers[j].repeated[i] = if j == 0 {
                match_crc(i as u32)
            } else {
                let prev = &powers[j - 1];
                prev.apply(prev.repeated[i]) ^ prev.repeated[i]
            };
            let mut k = 0;
            while k < 4 {
                // The zero-CRC shift is linear in the input bits.
                let bit = i.isolate_lowest_one();
                powers[j].shift[k][i] = if bit == i {
                    crc32_combine((i as u32) << (8 * k), 0, 258 << j)
                } else {
                    powers[j].shift[k][bit] ^ powers[j].shift[k][i - bit]
                };
                k += 1;
            }
            i += 1;
        }
        j += 1;
    }
    powers
};

#[derive(Clone, Copy, PartialEq, Default)]
struct Pattern {
    period: usize,
    bytes: [u8; 16],
}

impl Pattern {
    fn fill(self, out: &mut [u8], start: usize, end: usize) {
        if start == end {
            return;
        }
        if self.period == 1 {
            out[start..end].fill(self.bytes[0]);
            return;
        }
        let mut p = start;
        while p < end && p < start + self.period {
            out[p] = self.bytes[p % self.period];
            p += 1;
        }
        while p < end {
            let n = (end - p).min(p - start);
            out.copy_within(start..start + n, p);
            p += n;
        }
    }

    fn append(self, mut crc: u32, out: &[u8], hashed: usize, start: usize, end: usize) -> u32 {
        let powers = &POWERS;
        // Use whole multiples of both the match length and the period so
        // every doubled block starts at the same phase.
        let mut blocks = 1;
        while (258 * blocks) % self.period != 0 {
            blocks += 1;
        }
        let stride = 258 * blocks;
        let tail = start + (end - start) % stride;
        crc = crc32(crc, &out[hashed..tail]);
        let mut count = (end - tail) / stride;
        if self.period == 1 {
            while count != 0 {
                let power = &powers[count.trailing_zeros() as usize];
                crc = power.apply(crc) ^ power.repeated[self.bytes[0] as usize];
                count &= count - 1;
            }
        } else if count != 0 {
            let mut block = crc32(0, &out[tail..tail + stride]);
            let mut j = 0;
            while count != 0 {
                let shift = |mut c| {
                    let mut n = blocks;
                    while n != 0 {
                        c = powers[j + n.trailing_zeros() as usize].apply(c);
                        n &= n - 1;
                    }
                    c
                };
                if count & 1 != 0 {
                    crc = shift(crc) ^ block;
                }
                block ^= shift(block);
                count >>= 1;
                j += 1;
            }
        }
        crc
    }
}

#[derive(Default)]
pub(super) struct Window {
    ranges: Vec<(usize, usize, Pattern)>,
    next: Vec<(usize, usize, Pattern)>,
    old: usize,
    hashed: usize,
    pub crc: u32,
}

impl Window {
    pub fn forget_ranges(&mut self) {
        self.ranges.clear();
    }

    pub fn ascii(&self, start: usize, bytes: &[u8]) -> bool {
        let end = start + bytes.len();
        let mut cursor = start;
        for &(a, b, v) in &self.ranges {
            if b <= start {
                continue;
            }
            if a >= end {
                break;
            }
            if !v.bytes.is_ascii() || (a > cursor && !bytes[cursor - start..a - start].is_ascii()) {
                return false;
            }
            cursor = b.min(end);
        }
        bytes[cursor - start..].is_ascii()
    }

    pub fn begin(&mut self, start: usize) {
        self.next.clear();
        self.old = 0;
        self.hashed = start;
    }

    pub fn finish(&mut self, out: &[u8]) {
        self.crc = crc32(self.crc, &out[self.hashed..]);
        std::mem::swap(&mut self.ranges, &mut self.next);
    }

    pub fn copy(&mut self, out: &mut [u8], begin: usize, pos: usize, end: usize, dist: usize) {
        // The caller moved `begin` unconsumed bytes to the front. Earlier
        // history is still in the old tail, ending at len - begin.
        if end - pos >= 1024 && dist <= 16 {
            let mut pattern = Pattern {
                period: dist,
                ..Default::default()
            };
            for i in pos..pos + dist {
                let src = if i < dist {
                    out.len() - begin + i - dist
                } else {
                    i - dist
                };
                pattern.bytes[i % dist] = out[src];
            }
            while self.old < self.ranges.len() && self.ranges[self.old].1 <= pos {
                self.old += 1;
            }
            let mut cursor = pos;
            for &(a, b, v) in &self.ranges[self.old..] {
                if a >= end {
                    break;
                }
                if v == pattern {
                    if a > cursor {
                        pattern.fill(out, cursor, a);
                    }
                    cursor = b.min(end);
                }
            }
            pattern.fill(out, cursor, end);
            self.next.push((pos, end, pattern));
            self.crc = pattern.append(self.crc, out, self.hashed, pos, end);
            self.hashed = end;
        } else if dist == 1 {
            let byte = out[if pos == 0 { out.len() - 1 } else { pos - 1 }];
            out[pos..end].fill(byte);
        } else {
            let mut p = pos;
            if p < dist {
                let n = (dist - p).min(end - p);
                let src = out.len() - begin + p - dist;
                out.copy_within(src..src + n, p);
                p += n;
            }
            let mut step = dist;
            while p < end {
                let n = (end - p).min(step);
                out.copy_within(p - step..p - step + n, p);
                p += n;
                step *= 2;
            }
        }
    }
}
