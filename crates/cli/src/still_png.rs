use blockscope_parallel::Workers;
use blockscope_render::band::{BandLayout, RowSink, Rows};
use blockscope_render::{RenderError, RenderOutput};
use blockscope_scene::worker_count;
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use zlib_rs::adler32::{adler32, adler32_combine};
use zlib_rs::{Deflate, DeflateFlush};

const WINDOW: usize = 32768;

fn strip_rows(height: u32, stride: usize) -> usize {
    (height as usize)
        .div_ceil(48)
        .max((8 * WINDOW).div_ceil(stride))
}

pub(crate) fn write(
    image: &RenderOutput,
    out: impl Write + Send,
    threads: u32,
) -> Result<(), RenderError> {
    // Amortize each deflater's window and hash tables over its
    // input. Keep strip boundaries independent of the worker count.
    let stride = image.width as usize * 4;
    let rows = strip_rows(image.height, stride);
    let count = image.rgba.len().div_ceil(rows * stride);
    let writer = header(out, image.width, image.height).map_err(error)?;
    let pending = vec![None; count];
    let output = Mutex::new((writer, 1, 0, pending));
    // Start strips in scanline order so that workers can write completed
    // prefixes while later strips are still compressing.
    let next = AtomicUsize::new(0);
    let results = Workers::new(worker_count(threads, usize::MAX)).map(vec![(); count], |_, ()| {
        let i = next.fetch_add(1, Ordering::Relaxed);
        let start = i * rows * stride;
        let strip = &image.rgba[start..image.rgba.len().min(start + rows * stride)];
        let above = &image.rgba[start.saturating_sub(stride)..start];
        let mut part = Strip::new(stride);
        let mut prev = above;
        for row in strip.chunks_exact(stride) {
            part.push(row, prev)?;
            prev = row;
        }
        let part = part.finish(i + 1 == count)?;
        let mut output = output.lock().unwrap();
        let (writer, checksum, first, pending) = &mut *output;
        pending[i] = Some(part);
        while *first < count
            && let Some((chunks, sum, len)) = pending[*first].take()
        {
            *checksum = adler32_combine(*checksum, sum, len);
            for chunk in chunks {
                writer
                    .write_chunk(png::chunk::IDAT, &chunk)
                    .map_err(error)?;
            }
            *first += 1;
        }
        Ok::<_, RenderError>(())
    });
    results.into_iter().collect::<Result<(), _>>()?;
    let (writer, checksum, _, _) = output.into_inner().unwrap();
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
    deflater: Option<Deflate>,
    chunks: Vec<Vec<u8>>,
    buffer: Vec<u8>,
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
            deflater: None,
            chunks: Vec::new(),
            buffer: vec![0; WINDOW],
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
                    .chunks(WINDOW)
                    .map(|chunk| {
                        u64::from(
                            chunk
                                .iter()
                                .map(|&v| u32::from((v as i8).unsigned_abs()))
                                .sum::<u32>(),
                        )
                    })
                    .sum::<u64>()
            };
            if cost(sub) <= cost(dst) {
                *kind = 1;
                dst.copy_from_slice(sub);
            }
        }
        Ok(())
    }

    fn finish(mut self, last: bool) -> Result<(Vec<Vec<u8>>, u32, u64), RenderError> {
        self.flush(if last {
            DeflateFlush::Finish
        } else {
            DeflateFlush::SyncFlush
        })?;
        let deflater = self.deflater.unwrap();
        let tail = deflater.total_out() as usize % WINDOW;
        if tail != 0 {
            self.buffer.truncate(tail);
            self.chunks.push(self.buffer);
        }
        Ok((self.chunks, self.sum, deflater.total_in()))
    }

    fn flush(&mut self, flush: DeflateFlush) -> Result<(), RenderError> {
        let filtered = &self.data[..self.filled];
        let deflater = self
            .deflater
            .get_or_insert_with(|| Deflate::new(search_level(filtered, self.sub.len()), false, 15));
        let start = deflater.total_in();
        self.sum = adler32(self.sum, filtered);
        loop {
            let before = deflater.total_out();
            // Compress directly into IDAT chunks. Growing a contiguous strip
            // repeatedly copies output and retains old allocations per worker.
            let buffer = &mut self.buffer[before as usize % WINDOW..];
            let consumed = (deflater.total_in() - start) as usize;
            let status = deflater
                .compress(&filtered[consumed..], buffer, flush)
                .map_err(|e| RenderError::png(e.as_str()))?;
            let n = (deflater.total_out() - before) as usize;
            let full = n == buffer.len();
            if full {
                self.chunks
                    .push(std::mem::replace(&mut self.buffer, vec![0; WINDOW]));
            }
            if status == zlib_rs::Status::StreamEnd
                || (!matches!(flush, DeflateFlush::Finish)
                    && !full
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

// Estimate how often PNG prediction succeeds within the first window.
// Ignore zero margins: they compress as long runs even with shallow searches.
fn search_level(filtered: &[u8], stride: usize) -> i32 {
    let mut span = 0;
    let mut changes = 0;
    for row in filtered.chunks_exact(stride + 1) {
        let pixels = row[1..].as_chunks::<4>().0;
        if let Some(first) = pixels.iter().position(|p| *p != [0; 4]) {
            let last = pixels.iter().rposition(|p| *p != [0; 4]).unwrap();
            span += last + 1 - first;
            changes += pixels[first..=last]
                .iter()
                .filter(|p| **p != [0; 4])
                .count();
        }
    }
    6 - ((4 * changes + span / 2) / span.max(1)) as i32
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
                let (chunks, sum, len) = self.part.take().unwrap().0.finish(self.remaining == 0)?;
                self.sum = adler32_combine(self.sum, sum, len);
                for chunk in chunks {
                    self.writer
                        .write_chunk(png::chunk::IDAT, &chunk)
                        .map_err(staging)?;
                }
            } else {
                for chunk in part.chunks.drain(..) {
                    self.writer
                        .write_chunk(png::chunk::IDAT, &chunk)
                        .map_err(staging)?;
                }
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
