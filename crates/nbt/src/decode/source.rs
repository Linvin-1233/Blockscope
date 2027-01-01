use super::{Compression, DecodeLimits, Input, NbtError, detect_compression, limit_error};
use std::io::Read;

// Each call preserves the unconsumed prefix and replaces only the suffix.
// The previous refill remains available as DEFLATE history until overwritten.
pub(super) trait Source {
    fn fill(&mut self, buf: &mut [u8], start: usize) -> std::io::Result<usize>;

    #[cfg(feature = "repeat-inflate")]
    fn ascii(&self, _start: usize, _bytes: &[u8]) -> bool {
        false
    }
}

impl<R: Read> Source for R {
    fn fill(&mut self, buf: &mut [u8], start: usize) -> std::io::Result<usize> {
        self.read(&mut buf[start..])
    }
}

pub(super) fn decompress<'a>(
    input: &'a [u8],
    limits: &DecodeLimits,
) -> Result<Input<'a>, NbtError> {
    if input.len() > limits.max_input_bytes {
        return Err(limit_error(
            0,
            format!(
                "input size {} exceeds limit {}",
                input.len(),
                limits.max_input_bytes
            ),
        ));
    }

    match detect_compression(input) {
        Compression::Uncompressed => {
            if input.len() > limits.max_decompressed_bytes {
                return Err(limit_error(
                    0,
                    format!(
                        "uncompressed size {} exceeds limit {}",
                        input.len(),
                        limits.max_decompressed_bytes
                    ),
                ));
            }
            Ok(Input::borrowed(input))
        }
        #[cfg(feature = "repeat-inflate")]
        Compression::Gzip => {
            Input::stream(super::gzip::Gzip::new(input), limits.max_decompressed_bytes)
        }
        #[cfg(not(feature = "repeat-inflate"))]
        Compression::Gzip => Input::stream(
            flate2::bufread::MultiGzDecoder::new(input),
            limits.max_decompressed_bytes,
        ),
        Compression::Zlib => Input::stream(
            flate2::bufread::ZlibDecoder::new(input),
            limits.max_decompressed_bytes,
        ),
    }
}
