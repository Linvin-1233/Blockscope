// RFC 1951, sections 3.2.2–3.2.7. None declines speculation; only the
// original reader decides whether a stream is malformed.
pub(super) struct Codes<'a> {
    input: &'a [u8],
    bit: usize,
    literals: Table,
    distances: Table,
    last: bool,
    pub work: usize,
}

#[derive(Default)]
struct Table {
    short: Vec<(u16, u8)>,
    long: Vec<(u16, u16, u8)>,
}

impl Table {
    fn build(&mut self, widths: &[usize]) -> Option<()> {
        let max = *widths.iter().max()?;
        if !(1..=15).contains(&max) {
            return None;
        }
        self.short.resize(1 << max.min(9), (0, 0));
        self.long.clear();
        let mut code = 0usize;
        for width in 1..=max {
            code *= 2;
            for (symbol, &n) in widths.iter().enumerate() {
                if n == width {
                    if code >= 1 << width {
                        return None;
                    }
                    let base = code.reverse_bits() >> (usize::BITS as usize - width);
                    if width <= 9 {
                        for slot in self.short[base..].iter_mut().step_by(1 << width) {
                            *slot = (symbol as u16, width as u8);
                        }
                    } else {
                        // Canonical codes are ordered when right-padded with
                        // zeros. Store only actual symbols beyond nine bits.
                        self.short[base & 511] = (0, 0);
                        self.long
                            .push(((code << (15 - width)) as u16, symbol as u16, width as u8));
                    }
                    code += 1;
                }
            }
        }
        (code == 1 << max).then_some(())
    }

    fn symbol(&self, bits: &mut Bits<'_>) -> Option<usize> {
        let word = bits.peek()?;
        let (mut value, mut width) = self.short[word & (self.short.len() - 1)];
        if width == 0 {
            let key = (word as u16).reverse_bits() >> 1;
            let i = self.long.partition_point(|&(first, _, _)| first <= key);
            (_, value, width) = self.long[i.checked_sub(1)?];
        }
        bits.bit += width as usize;
        Some(value as usize)
    }
}

struct Bits<'a> {
    input: &'a [u8],
    bit: usize,
}

impl Bits<'_> {
    fn peek(&self) -> Option<usize> {
        let bytes = self.input.get(self.bit / 8..)?.first_chunk::<4>()?;
        Some((u32::from_le_bytes(*bytes) >> (self.bit % 8)) as usize)
    }

    fn take(&mut self, count: usize) -> Option<usize> {
        let value = self.peek()? & ((1 << count) - 1);
        self.bit += count;
        Some(value)
    }

    fn copies(&mut self, code: usize, width: usize) -> usize {
        let mut pattern = (code & ((1 << width) - 1)) as u64;
        if width == 2 {
            pattern *= 0x5555_5555_5555_5555;
        } else {
            let mut n = width;
            while n < 56 {
                pattern |= pattern << n;
                n *= 2;
            }
        }
        let mut len = 258;
        while let Some(bytes) = self.input[self.bit / 8..].first_chunk::<8>() {
            let word = u64::from_le_bytes(*bytes) >> (self.bit % 8);
            let equal = (word ^ pattern).trailing_zeros().min(56) as usize;
            let count = if width == 2 { equal / 2 } else { equal / width };
            self.bit += count * width;
            len += count * 258;
            if equal < 56 || len >= super::CHUNK {
                break;
            }
        }
        len
    }
}

pub(super) enum Token {
    Byte(u8),
    Copy(usize, usize),
    End,
}

impl<'a> Codes<'a> {
    pub fn new(input: &'a [u8]) -> Option<Self> {
        input.len().checked_mul(8)?;
        Some(Self {
            input,
            bit: 0,
            literals: Table::default(),
            distances: Table::default(),
            last: false,
            work: 0,
        })
    }

    pub fn trailer(&self) -> &'a [u8] {
        &self.input[self.bit.div_ceil(8)..]
    }

    fn header(&mut self, bits: &mut Bits<'_>) -> Option<()> {
        self.last = bits.take(1)? != 0;
        if bits.take(2)? != 2 {
            return None;
        }
        let l = 257 + bits.take(5)?;
        let d = 1 + bits.take(5)?;
        if l > 286 || d > 30 {
            return None;
        }
        let mut widths = [0; 19];
        for &i in &[
            16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
        ][..4 + bits.take(4)?]
        {
            widths[i] = bits.take(3)?;
        }
        self.literals.build(&widths)?;
        let mut lengths = [0; 316];
        let mut i: usize = 0;
        while i < l + d {
            let (value, count) = match self.literals.symbol(bits)? {
                16 => (lengths[i.checked_sub(1)?], 3 + bits.take(2)?),
                17 => (0, 3 + bits.take(3)?),
                18 => (0, 11 + bits.take(7)?),
                value => (value, 1),
            };
            lengths[..l + d].get_mut(i..i + count)?.fill(value);
            i += count;
        }
        if lengths[256] == 0 {
            return None;
        }
        self.literals.build(&lengths[..l])?;
        self.distances.build(&lengths[l..l + d])?;
        self.work += 512 + (self.literals.short.len() + self.distances.short.len()) / 4;
        Some(())
    }

    pub fn next(&mut self, budget: usize) -> Option<Token> {
        let mut bits = Bits {
            input: self.input,
            bit: self.bit,
        };
        loop {
            if self.work >= budget {
                return None;
            }
            if self.literals.short.is_empty() {
                if self.last {
                    self.bit = bits.bit;
                    return Some(Token::End);
                }
                self.header(&mut bits)?;
            }
            self.work += 1;
            let start = bits.bit;
            let code = bits.peek()?;
            let symbol = self.literals.symbol(&mut bits)?;
            let mut length = match symbol {
                0..=255 => {
                    self.bit = bits.bit;
                    return Some(Token::Byte(symbol as u8));
                }
                256 => {
                    self.literals.short.clear();
                    continue;
                }
                257..=264 => symbol - 254,
                285 => 258,
                _ => {
                    let extra = (symbol - 261) / 4;
                    3 + ((4 + (symbol - 261) % 4) << extra) + bits.take(extra)?
                }
            };
            let dist = self.distances.symbol(&mut bits)?;
            let distance = if dist < 4 {
                dist + 1
            } else {
                let extra = dist / 2 - 1;
                1 + ((2 + dist % 2) << extra) + bits.take(extra)?
            };
            let width = bits.bit - start;
            if length == 258 && width <= 24 {
                length = bits.copies(code, width);
                // Alternating short distances can sustain 1032:1 without
                // producing reusable ranges. Charge their unbatched output
                // in eight-byte words, including the cost of ordinary CRC.
                if length < 1024 && distance <= 16 {
                    self.work += length / 8;
                }
            }
            self.bit = bits.bit;
            return Some(Token::Copy(length, distance));
        }
    }
}
