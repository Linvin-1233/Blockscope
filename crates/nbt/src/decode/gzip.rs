use super::{CHUNK, Source};
use flate2::bufread::MultiGzDecoder;
use std::io::{self, Read};
mod codes;
mod window;
use codes::{Codes, Token};
use window::Window;

struct Runs<'a> {
    codes: Codes<'a>,
    window: Window,
    pending: Option<Token>,
    total: usize,
    credit: usize,
}

impl<'a> Runs<'a> {
    fn replay(body: &'a [u8], delivered: usize, scratch: &mut [u8]) -> Option<Self> {
        let mut runs = Self {
            codes: Codes::new(body)?,
            window: Window::default(),
            pending: None,
            total: 0,
            credit: 4096 + delivered / 1024,
        };
        // Align the *end* of replay to the end of the original buffer, so
        // the history is in place without copying a dictionary. Never touch
        // bytes still needed by the parser.
        let mut start = (scratch.len() - delivered % scratch.len()) % scratch.len();
        while runs.total < delivered {
            if runs.expand(scratch, start)? != scratch.len() - start {
                return None;
            }
            start = 0;
        }
        runs.window.forget_ranges();
        Some(runs)
    }

    fn expand(&mut self, out: &mut [u8], start: usize) -> Option<usize> {
        let mut p = start;
        self.window.begin(start);
        let budget = self.total / 512 + self.credit;
        loop {
            let token = match self.pending.take() {
                Some(t) => t,
                None => self.codes.next(budget)?,
            };
            // zio may discard even a full read on a DEFLATE error. Prove
            // the next operation needs output space, or verify the trailer,
            // before releasing any bytes from this call.
            if let Token::End = token {
                self.window.finish(&out[..p]);
                self.total = self.total.checked_add(p - start)?;
                let trailer = self.codes.trailer();
                if trailer.get(..4)? != self.window.crc.to_le_bytes()
                    || trailer.get(4..8)? != (self.total as u32).to_le_bytes()
                {
                    return None;
                }
                self.pending = Some(Token::End);
                return Some(p - start);
            }
            if let Token::Copy(_, distance) = token
                && distance > self.total.saturating_add(p - start)
            {
                return None;
            }
            if p == out.len() {
                self.pending = Some(token);
                break;
            }
            match token {
                Token::Byte(byte) => {
                    out[p] = byte;
                    p += 1;
                }
                Token::Copy(length, distance) => {
                    let n = length.min(out.len() - p);
                    self.window.copy(out, start, p, p + n, distance);
                    p += n;
                    if n < length {
                        self.pending = Some(Token::Copy(length - n, distance));
                        break;
                    }
                }
                Token::End => return None,
            }
        }
        self.total = self.total.checked_add(p - start)?;
        self.window.finish(out);
        Some(p - start)
    }
}

pub(super) struct Gzip<'a> {
    reader: MultiGzDecoder<&'a [u8]>,
    body: &'a [u8],
    delivered: usize,
    repeated: usize,
    runs: Option<Runs<'a>>,
    skipped: usize,
}

impl<'a> Gzip<'a> {
    pub(super) fn new(input: &'a [u8]) -> Self {
        let reader = MultiGzDecoder::new(input);
        Self {
            body: reader.get_ref(),
            reader,
            delivered: 0,
            repeated: 0,
            runs: None,
            skipped: 0,
        }
    }

    fn fill_window(&mut self, buf: &mut [u8], start: usize) -> io::Result<usize> {
        // Three bits per 258-byte match give at most 688:1. Allow for
        // lookahead and metadata by accumulating high-ratio refills. Charge
        // seven of these for each ordinary byte and cap replay input too.
        if !self.body.is_empty()
            && self.repeated >= 16 * CHUNK
            && self.repeated >= self.delivered - self.delivered / 8
            && self.body.len() - self.reader.get_ref().len() <= self.delivered / 600
            && buf.len() - start >= 32768
        {
            self.runs = Runs::replay(self.body, self.delivered, &mut buf[start..]);
            self.body = &[];
        }
        if let Some(runs) = &mut self.runs {
            if let Some(n) = runs.expand(buf, start) {
                self.skipped += n;
                if matches!(runs.pending, Some(Token::End)) {
                    let rest = &runs.codes.trailer()[8..];
                    if !rest.is_empty() {
                        *self = Self::new(rest);
                        if n == 0 {
                            return self.fill(buf, start);
                        }
                    }
                }
                return Ok(n);
            }
            // Speculate at most once. On refusal, synchronize only through
            // already delivered bytes, then let flate2 do this exact read.
            self.runs = None;
            let mut scratch = (buf.len() - start < 32768).then(|| vec![0; 32768]);
            let discard = scratch.as_deref_mut().unwrap_or(&mut buf[start..]);
            while self.skipped != 0 {
                let n = self.skipped.min(discard.len());
                self.reader.read_exact(&mut discard[..n])?;
                self.skipped -= n;
            }
        }
        let before = self.reader.get_ref().len();
        let n = self.reader.read(&mut buf[start..])?;
        if !self.body.is_empty() {
            self.delivered = self.delivered.saturating_add(n);
            if n == buf.len() - start && before - self.reader.get_ref().len() < n.div_ceil(688) {
                self.repeated = self.repeated.saturating_add(n);
            }
        }
        Ok(n)
    }
}

impl Source for Gzip<'_> {
    #[inline]
    fn fill(&mut self, buf: &mut [u8], start: usize) -> io::Result<usize> {
        // A buffer smaller than the DEFLATE history cannot host replay.
        // Once we stop tracking the prefix, stay on the original reader.
        if buf.len() < 32768 && self.runs.is_none() {
            self.body = &[];
            return self.reader.read(&mut buf[start..]);
        }
        self.fill_window(buf, start)
    }

    fn ascii(&self, start: usize, bytes: &[u8]) -> bool {
        self.runs
            .as_ref()
            .is_some_and(|r| r.window.ascii(start, bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn invalid_block_after_exact_match_discards_the_full_read() {
        // Dynamic tree: 'A' = 10, EOB = 11, length 258 = 0, distance 1 = 0.
        // Follow the final match with EOB and reserved BTYPE=3.
        let mut data = vec![31, 139, 8, 0, 0, 0, 0, 0, 0, 3];
        let mut bit = 0;
        let mut put = |value: u8, width: usize| {
            for i in 0..width {
                if bit == 0 {
                    data.push(0);
                }
                *data.last_mut().unwrap() |= ((value >> i) & 1) << bit;
                bit = (bit + 1) % 8;
            }
        };
        put(4, 3);
        put(29, 5);
        put(1, 5);
        put(14, 4);
        for width in [0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 2] {
            put(width, 3);
        }
        for code in 0..288 {
            match code {
                65 | 256 => put(3, 2),
                285.. => put(1, 2),
                _ => put(0, 1),
            }
        }
        for _ in 0..(33 * CHUNK) % 258 {
            put(1, 2);
        }
        for _ in 0..(33 * CHUNK) / 258 {
            put(0, 2);
        }
        put(3, 2);
        put(7, 3);
        data.extend([0; 8]);
        let mut original = MultiGzDecoder::new(data.as_slice());
        let mut reader = Gzip::new(&data);
        let mut buf = vec![0; CHUNK];
        for _ in 0..32 {
            assert_eq!(original.read(&mut buf).unwrap(), CHUNK);
            assert_eq!(reader.fill(&mut buf, 0).unwrap(), CHUNK);
        }
        assert!(reader.runs.is_some());
        let expected = original.read(&mut buf).unwrap_err();
        let actual = reader.fill(&mut buf, 0).unwrap_err();
        assert_eq!(actual.kind(), expected.kind());
        assert_eq!(actual.to_string(), expected.to_string());
    }

    #[test]
    fn repeated_pages_keep_history_and_member_errors_at_the_same_read() {
        let mut encoder = flate2::GzBuilder::new()
            .filename("pages")
            .write(Vec::new(), flate2::Compression::best());
        let mut page = vec![b'x'; 32768];
        for i in 0..256 {
            page[0] = (i % 100) as u8;
            encoder.write_all(&page).unwrap();
        }
        let mut data = encoder.finish().unwrap();
        for corrupt in [false, true] {
            if corrupt {
                let i = data.len() - 8;
                data[i] ^= 1;
            }
            let mut original = MultiGzDecoder::new(data.as_slice());
            let mut reader = Gzip::new(&data);
            let mut a = vec![0; CHUNK];
            let mut b = a.clone();
            let mut accelerated = false;
            for i in 0..100 {
                let start = i * 37;
                a.copy_within(CHUNK - start.., 0);
                b.copy_within(CHUNK - start.., 0);
                let expected = original
                    .read(&mut a[start..])
                    .map_err(|e| (e.kind(), e.to_string()));
                let actual = reader
                    .fill(&mut b, start)
                    .map_err(|e| (e.kind(), e.to_string()));
                assert_eq!(actual, expected);
                let Ok(n) = actual else { break };
                if n == 0 {
                    break;
                }
                assert_eq!(&a[..start + n], &b[..start + n]);
                accelerated |= reader.ascii(start, &b[start..start + n]);
            }
            assert!(accelerated, "no certified ASCII range after repeated pages");
        }
    }
}
