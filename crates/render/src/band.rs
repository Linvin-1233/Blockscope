//! Ordered, synchronous delivery of complete output rows.
use crate::{RenderError, RenderOptions};
use std::ops::Range;

mod png;
pub use crate::rasterizer::{BandRenderer, BandResult};
pub use png::png_rows;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BandLayout {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) factor: u32,
    pub(crate) rows: u32,
}

impl BandLayout {
    pub fn new(options: &RenderOptions, rows: u32) -> Result<Self, RenderError> {
        if rows == 0 || rows > options.height {
            return Err(RenderError::invalid(
                "band-rows must be between 1 and height",
            ));
        }
        options.validate()?;
        Ok(Self {
            width: options.width,
            height: options.height,
            factor: options.supersample,
            rows,
        })
    }

    pub fn bands(self) -> impl Iterator<Item = Range<u32>> {
        (0..self.height)
            .step_by(self.rows as usize)
            .map(move |y| y..self.height.min(y + self.rows))
    }

    pub fn samples(self, band: Range<u32>) -> Range<u32> {
        band.start * self.factor..band.end * self.factor
    }

    pub fn rows(self) -> u32 {
        self.rows
    }
}

pub trait RowSink {
    fn write_rows(&mut self, rgba: &[u8]) -> Result<(), RenderError>;
    fn finish(self) -> Result<(), RenderError>;
}

impl<F: FnMut(&[u8]) -> Result<(), RenderError>> RowSink for F {
    fn write_rows(&mut self, rgba: &[u8]) -> Result<(), RenderError> {
        self(rgba)
    }
    fn finish(self) -> Result<(), RenderError> {
        Ok(())
    }
}

pub struct Rows<S> {
    layout: BandLayout,
    next: Option<u32>,
    sink: S,
}

impl<S: RowSink> Rows<S> {
    pub fn new(layout: BandLayout, sink: S) -> Self {
        Self {
            layout,
            next: Some(0),
            sink,
        }
    }
    pub fn layout(&self) -> BandLayout {
        self.layout
    }

    pub fn push(&mut self, y: u32, count: u32, rgba: &[u8]) -> Result<(), RenderError> {
        // Leave the stream poisoned on either validation or I/O failure.
        if self.next.take() != Some(y)
            || count == 0
            || count > self.layout.rows
            || count > self.layout.height - y
            || rgba.len() != self.layout.width as usize * count as usize * 4
        {
            return Err(RenderError::invalid(
                "invalid band order, height or RGBA length",
            ));
        }
        self.sink.write_rows(rgba)?;
        self.next = Some(y + count);
        Ok(())
    }
    pub fn finish(self) -> Result<(), RenderError> {
        if self.next != Some(self.layout.height) {
            return Err(RenderError::invalid("incomplete band output"));
        }
        self.sink.finish()
    }
}
