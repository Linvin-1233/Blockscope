use crate::error::{Error, Result};
use serde::Serialize;
use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;

pub(super) struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PixelDiff {
    pub changed_pixels: u64,
    pub alpha_changes: u64,
    pub max_channel_delta: u8,
    #[serde(skip)]
    pub image: RgbaImage,
}

pub(super) fn read_png(path: &Path) -> Result<RgbaImage> {
    let decoder = png::Decoder::new(BufReader::new(File::open(path)?));
    let mut reader = decoder
        .read_info()
        .map_err(|error| Error::message(error.to_string()))?;
    let info = reader.info();
    if info.width > 4096
        || info.height > 4096
        || info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
    {
        return Err(Error::message(
            "expected RGBA8 PNG no larger than 4096x4096",
        ));
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| Error::message("PNG size overflow"))?;
    let mut pixels = vec![0; size];
    let info = reader
        .next_frame(&mut pixels)
        .map_err(|error| Error::message(error.to_string()))?;
    pixels.truncate(info.buffer_size());
    Ok(RgbaImage {
        width: info.width,
        height: info.height,
        pixels,
    })
}

pub(super) fn write_png(path: &Path, image: &RgbaImage) -> Result<()> {
    let mut encoder = png::Encoder::new(
        BufWriter::new(File::create(path)?),
        image.width,
        image.height,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|error| Error::message(error.to_string()))?;
    writer
        .write_image_data(&image.pixels)
        .map_err(|error| Error::message(error.to_string()))?;
    writer
        .finish()
        .map_err(|error| Error::message(error.to_string()))
}

pub(super) fn compare_pixels(expected: &RgbaImage, actual: &RgbaImage) -> Result<PixelDiff> {
    if (expected.width, expected.height) != (actual.width, actual.height)
        || expected.pixels.len() != actual.pixels.len()
    {
        return Err(Error::message("baseline image dimensions differ"));
    }
    let mut diff = PixelDiff {
        changed_pixels: 0,
        alpha_changes: 0,
        max_channel_delta: 0,
        image: RgbaImage {
            width: actual.width,
            height: actual.height,
            pixels: Vec::new(),
        },
    };
    for (left, right) in expected
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(actual.pixels.as_chunks::<4>().0)
    {
        let delta = left
            .iter()
            .zip(right)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        diff.changed_pixels += u64::from(delta != 0);
        diff.alpha_changes += u64::from(left[3] != right[3]);
        diff.max_channel_delta = diff.max_channel_delta.max(delta);
        diff.image.pixels.extend_from_slice(if delta == 0 {
            &[0, 0, 0, 255]
        } else {
            &[255, 32, 128, 255]
        });
    }
    Ok(diff)
}
