use blockscope_parallel::Workers;
use blockscope_render::band::{BandLayout, RowSink, Rows};
use blockscope_render::{RenderError, RenderOutput};
use blockscope_scene::worker_count;
use std::io::Write;
use zlib_rs::adler32::{adler32, adler32_combine};
use zlib_rs::{Deflate, DeflateFlush};

const WINDOW: usize = 32768;

fn strip_rows(height: u32, stride: usize) -> usize {
    (height as usize)
        .div_ceil(16)
        .max((8 * WINDOW).div_ceil(stride))
}

pub(crate) fn write(
    image: &RenderOutput,
    out: impl Write,
    threads: u32,
) -> Result<(), RenderError> {
    // Amortize a level-six deflater's window and hash tables over its
    // input. Keep strip boundaries independent of the worker count.
    let stride = image.width as usize * 4;
    let rows = strip_rows(image.height, stride);
    let strips: Vec<_> = image.rgba.chunks(rows * stride).collect();
    let count = strips.len();
    let parts = Workers::new(worker_count(threads, usize::MAX)).map(strips, |i, strip| {
        let start = i * rows * stride;
        let above = &image.rgba[start.saturating_sub(stride)..start];
        let mut part = Strip::new(stride);
        let mut prev = above;
        for row in strip.chunks_exact(stride) {
            part.push(row, prev)?;
            prev = row;
        }
        part.finish(i + 1 == count)
    });
    let mut writer = header(out, image.width, image.height).map_err(error)?;
    let mut checksum = 1;
    for part in parts {
        let (bytes, sum, len) = part?;
        checksum = adler32_combine(checksum, sum, len);
        for chunk in bytes.chunks(WINDOW) {
            writer.write_chunk(png::chunk::IDAT, chunk).map_err(error)?;
        }
    }
    finish(writer, checksum).map_err(error)
}

fn error(e: png::EncodingError) -> RenderError {
    RenderError::png(e.to_string())
}

fn header<W: Write>(out: W, width: u32, height: u32) -> Result<png::Writer<W>, png::EncodingError> {
    let mut encoder = png::Encoder::new(out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header()?;
    // One zlib stream across all IDAT chunks. Sync flush ends each
    // intermediate raw DEFLATE block on a byte boundary without BFINAL.
    writer.write_chunk(png::chunk::IDAT, &[0x78, 0x9c])?;
    Ok(writer)
}

fn finish(mut writer: png::Writer<impl Write>, checksum: u32) -> Result<(), png::EncodingError> {
    writer.write_chunk(png::chunk::IDAT, &checksum.to_be_bytes())?;
    writer.finish()
}

struct Strip {
    data: Vec<u8>,
    filled: usize,
    sub: Vec<u8>,
    deflater: Deflate,
    bytes: Vec<u8>,
    sum: u32,
}

impl Strip {
    fn new(stride: usize) -> Self {
        // Feed whole scanlines without introducing any extra DEFLATE boundaries.
        // Each worker keeps one window of filtered rows instead of a full strip.
        let rows = (WINDOW / (stride + 1)).max(1);
        Self {
            data: vec![0; rows * (stride + 1)],
            filled: 0,
            sub: vec![0; stride],
            deflater: Deflate::new(6, false, 15),
            bytes: Vec::new(),
            sum: 1,
        }
    }

    fn push(&mut self, src: &[u8], prev: &[u8]) -> Result<(), RenderError> {
        if self.filled == self.data.len() {
            self.flush(DeflateFlush::NoFlush)?;
        }
        let sub = &mut self.sub;
        let row = &mut self.data[self.filled..self.filled + src.len() + 1];
        self.filled += row.len();
        let (kind, dst) = row.split_first_mut().unwrap();
        *kind = 2;
        if src == prev {
            dst.fill(0);
        } else {
            if prev.is_empty() {
                dst.copy_from_slice(src);
            } else {
                for ((d, a), b) in dst.iter_mut().zip(src).zip(prev) {
                    *d = a.wrapping_sub(*b);
                }
            }
            sub[..4].copy_from_slice(&src[..4]);
            for ((d, a), b) in sub[4..].iter_mut().zip(&src[4..]).zip(src) {
                *d = a.wrapping_sub(*b);
            }
            let cost = |bytes: &[u8]| {
                bytes
                    .iter()
                    .map(|&v| u64::from((v as i8).unsigned_abs()))
                    .sum::<u64>()
            };
            if cost(sub) <= cost(dst) {
                *kind = 1;
                dst.copy_from_slice(sub);
            }
        }
        Ok(())
    }

    fn finish(mut self, last: bool) -> Result<(Vec<u8>, u32, u64), RenderError> {
        self.flush(if last {
            DeflateFlush::Finish
        } else {
            DeflateFlush::SyncFlush
        })?;
        Ok((self.bytes, self.sum, self.deflater.total_in()))
    }

    fn flush(&mut self, flush: DeflateFlush) -> Result<(), RenderError> {
        let mut buffer = [0; WINDOW];
        let deflater = &mut self.deflater;
        let start = deflater.total_in();
        let filtered = &self.data[..self.filled];
        self.sum = adler32(self.sum, filtered);
        loop {
            let before = deflater.total_out();
            let consumed = (deflater.total_in() - start) as usize;
            let status = deflater
                .compress(&filtered[consumed..], &mut buffer, flush)
                .map_err(|e| RenderError::png(e.as_str()))?;
            let n = (deflater.total_out() - before) as usize;
            self.bytes.extend_from_slice(&buffer[..n]);
            if status == zlib_rs::Status::StreamEnd
                || (!matches!(flush, DeflateFlush::Finish)
                    && n < buffer.len()
                    && (deflater.total_in() - start) as usize == filtered.len())
            {
                break;
            }
            if n == 0 && (deflater.total_in() - start) as usize == consumed {
                return Err(RenderError::png("DEFLATE made no progress"));
            }
        }
        self.filled = 0;
        Ok(())
    }
}

pub(crate) fn band_rows<W: Write>(
    file: W,
    layout: BandLayout,
    width: u32,
    height: u32,
) -> Result<Rows<impl RowSink>, RenderError> {
    let stride = width as usize * 4;
    Ok(Rows::new(
        layout,
        Bands {
            writer: header(file, width, height).map_err(staging)?,
            prev: Vec::with_capacity(stride),
            stride,
            rows: strip_rows(height, stride),
            remaining: height as usize,
            part: None,
            sum: 1,
        },
    ))
}

fn staging(e: png::EncodingError) -> RenderError {
    RenderError::temp_storage(format!("PNG staging: {e}"))
}

struct Bands<W: Write> {
    writer: png::Writer<W>,
    prev: Vec<u8>,
    stride: usize,
    rows: usize,
    remaining: usize,
    part: Option<(Strip, usize)>,
    sum: u32,
}

impl<W: Write> RowSink for Bands<W> {
    fn write_rows(&mut self, rgba: &[u8]) -> Result<(), RenderError> {
        for row in rgba.chunks_exact(self.stride) {
            let (part, left) = self
                .part
                .get_or_insert_with(|| (Strip::new(self.stride), self.rows));
            part.push(row, &self.prev)?;
            self.prev.clear();
            self.prev.extend_from_slice(row);
            self.remaining -= 1;
            *left -= 1;
            if *left == 0 || self.remaining == 0 {
                let (bytes, sum, len) = self.part.take().unwrap().0.finish(self.remaining == 0)?;
                self.sum = adler32_combine(self.sum, sum, len);
                for chunk in bytes.chunks(WINDOW) {
                    self.writer
                        .write_chunk(png::chunk::IDAT, chunk)
                        .map_err(staging)?;
                }
            } else if part.bytes.len() >= WINDOW {
                let n = part.bytes.len() / WINDOW * WINDOW;
                for chunk in part.bytes[..n].chunks(WINDOW) {
                    self.writer
                        .write_chunk(png::chunk::IDAT, chunk)
                        .map_err(staging)?;
                }
                part.bytes.drain(..n);
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<(), RenderError> {
        finish(self.writer, self.sum).map_err(staging)
    }
}

#[test]
fn parallel_strips_decode_as_one_rgba_image() {
    let mut seed = 1u32;
    let image = RenderOutput {
        width: 1024,
        height: 1025,
        rgba: (0..1024 * 1025 * 4)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            })
            .collect(),
        statistics: Default::default(),
    };
    let mut png = Vec::new();
    write(&image, &mut png, 2).unwrap();
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; image.rgba.len()];
    decoder.next_frame(&mut pixels).unwrap();
    assert!(pixels == image.rgba);
}
