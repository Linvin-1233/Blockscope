use super::{BandLayout, RowSink, Rows};
use crate::RenderError;
use flate2::{Compression, CrcWriter, write::ZlibEncoder};
use std::io::{self, Seek, SeekFrom, Write};

fn io_error(e: io::Error) -> RenderError {
    RenderError::temp_storage(format!("PNG staging: {e}"))
}

fn chunk(w: &mut impl Write, tag: &[u8; 4], bytes: &[u8]) -> io::Result<()> {
    w.write_all(&(bytes.len() as u32).to_be_bytes())?;
    let mut crc = CrcWriter::new(&mut *w);
    crc.write_all(tag)?;
    crc.write_all(bytes)?;
    let sum = crc.crc().sum();
    w.write_all(&sum.to_be_bytes())
}

/// Write a non-interlaced RGBA8 PNG into a fresh seekable destination.
/// One zlib stream and one IDAT preserve the whole-image encoder's byte layout.
pub fn png_rows<W: Write + Seek>(
    mut file: W,
    layout: BandLayout,
) -> Result<Rows<impl RowSink>, RenderError> {
    let mut header = [0u8; 13];
    header[..4].copy_from_slice(&layout.width.to_be_bytes());
    header[4..8].copy_from_slice(&layout.height.to_be_bytes());
    header[8..10].copy_from_slice(&[8, 6]);
    file.write_all(b"\x89PNG\r\n\x1a\n").map_err(io_error)?;
    chunk(&mut file, b"IHDR", &header).map_err(io_error)?;
    let offset = file.stream_position().map_err(io_error)?;
    file.write_all(&[0; 4]).map_err(io_error)?;
    let mut crc = CrcWriter::new(file);
    crc.write_all(b"IDAT").map_err(io_error)?;
    let row = layout.width as usize * 4;
    Ok(Rows::new(
        layout,
        Encoder {
            offset,
            zlib: ZlibEncoder::new(crc, Compression::default()),
            prev: vec![0; row],
            best: vec![0; row],
            scratch: vec![0; row],
        },
    ))
}

struct Encoder<W: Write> {
    offset: u64,
    zlib: ZlibEncoder<CrcWriter<W>>,
    prev: Vec<u8>,
    best: Vec<u8>,
    scratch: Vec<u8>,
}

impl<W: Write + Seek> RowSink for Encoder<W> {
    fn write_rows(&mut self, rgba: &[u8]) -> Result<(), RenderError> {
        for row in rgba.chunks_exact(self.prev.len()) {
            let mut cost = u64::MAX;
            let mut chosen = 0;
            // Match png's adaptive filter tie break, including its early zero-cost exit.
            for tag in [2, 1, 3, 4] {
                let score = filter(tag, &self.prev, row, &mut self.scratch);
                if score <= cost {
                    std::mem::swap(&mut self.best, &mut self.scratch);
                    cost = score;
                    chosen = tag;
                    if cost == 0 {
                        break;
                    }
                }
            }
            self.zlib.write_all(&[chosen]).map_err(io_error)?;
            self.zlib.write_all(&self.best).map_err(io_error)?;
            self.prev.copy_from_slice(row);
        }
        Ok(())
    }

    fn finish(self) -> Result<(), RenderError> {
        let crc = self.zlib.finish().map_err(io_error)?;
        let sum = crc.crc().sum();
        let mut file = crc.into_inner();
        let end = file.stream_position().map_err(io_error)?;
        let length = end
            .checked_sub(self.offset)
            .and_then(|n| n.checked_sub(8))
            .and_then(|n| i32::try_from(n).ok())
            .ok_or_else(|| RenderError::png("invalid IDAT size"))?;
        file.seek(SeekFrom::Start(self.offset)).map_err(io_error)?;
        file.write_all(&length.to_be_bytes()).map_err(io_error)?;
        file.seek(SeekFrom::Start(end)).map_err(io_error)?;
        file.write_all(&sum.to_be_bytes()).map_err(io_error)?;
        chunk(&mut file, b"IEND", &[]).map_err(io_error)?;
        file.flush().map_err(io_error)
    }
}

fn filter(tag: u8, above: &[u8], row: &[u8], out: &mut [u8]) -> u64 {
    let mut score = 0;
    for i in 0..row.len() {
        let left = if i < 4 { 0 } else { row[i - 4] };
        let up = above[i];
        let predictor = match tag {
            1 => left,
            2 => up,
            3 => left.midpoint(up),
            _ => {
                let corner = if i < 4 { 0 } else { above[i - 4] };
                let p = i16::from(left) + i16::from(up) - i16::from(corner);
                let d = |x: u8| p.abs_diff(i16::from(x));
                if d(left) <= d(up) && d(left) <= d(corner) {
                    left
                } else if d(up) <= d(corner) {
                    up
                } else {
                    corner
                }
            }
        };
        out[i] = row[i].wrapping_sub(predictor);
        score += u64::from((out[i] as i8).unsigned_abs());
    }
    score
}
