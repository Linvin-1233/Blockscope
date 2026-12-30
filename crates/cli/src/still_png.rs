use blockscope_parallel::Workers;
use blockscope_render::{RenderError, RenderOutput};
use blockscope_scene::worker_count;
use std::io::Write;
use zlib_rs::adler32::{adler32, adler32_combine};
use zlib_rs::{Deflate, DeflateFlush};

pub(crate) fn write(
    image: &RenderOutput,
    out: impl Write,
    threads: u32,
) -> Result<(), RenderError> {
    if image.rgba.len() < 4 << 20 {
        return blockscope_render::write_png(image, out);
    }
    // Keep strip boundaries independent of the worker count.
    let stride = image.width as usize * 4;
    let rows = (image.height as usize).div_ceil(16);
    let strips: Vec<_> = image.rgba.chunks(rows * stride).collect();
    let count = strips.len();
    let parts = Workers::new(worker_count(threads, count)).map(strips, |i, strip| {
        let start = i * rows * stride;
        let above = &image.rgba[start.saturating_sub(stride)..start];
        compress(strip, above, stride, i + 1 == count)
    });
    let error = |e: png::EncodingError| RenderError::png(e.to_string());
    let mut encoder = png::Encoder::new(out, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().map_err(error)?;
    // One zlib stream across all IDAT chunks. Sync flush ends each
    // intermediate raw DEFLATE block on a byte boundary without BFINAL.
    let mut idat = |data: &[u8]| writer.write_chunk(png::chunk::IDAT, data).map_err(error);
    idat(&[0x78, 0x9c])?;
    let mut checksum = 1;
    for part in parts {
        let (bytes, sum, len) = part?;
        checksum = adler32_combine(checksum, sum, len);
        idat(&bytes)?;
    }
    idat(&checksum.to_be_bytes())?;
    writer.finish().map_err(error)
}

fn compress(
    strip: &[u8],
    above: &[u8],
    stride: usize,
    last: bool,
) -> Result<(Vec<u8>, u32, u64), RenderError> {
    let len = strip.len() + strip.len() / stride;
    let mut data = vec![0; len];
    let mut sub = vec![0; stride];
    let mut prev = above;
    for (src, row) in strip
        .chunks_exact(stride)
        .zip(data.chunks_exact_mut(stride + 1))
    {
        let (kind, dst) = row.split_first_mut().unwrap();
        *kind = 2;
        if src != prev {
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
            if cost(&sub) <= cost(dst) {
                *kind = 1;
                dst.copy_from_slice(&sub);
            }
        }
        prev = src;
    }
    let mut deflater = Deflate::new(6, false, 15);
    let flush = if last {
        DeflateFlush::Finish
    } else {
        DeflateFlush::SyncFlush
    };
    let mut bytes = Vec::new();
    let mut buffer = [0; 32768];
    loop {
        let before = deflater.total_out();
        let status = deflater
            .compress(&data[deflater.total_in() as usize..], &mut buffer, flush)
            .map_err(|e| RenderError::png(e.as_str()))?;
        let n = (deflater.total_out() - before) as usize;
        bytes.extend_from_slice(&buffer[..n]);
        if status == zlib_rs::Status::StreamEnd || n < buffer.len() {
            break;
        }
    }
    Ok((bytes, adler32(1, &data), len as u64))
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
