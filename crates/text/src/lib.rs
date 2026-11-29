//! Text component parsing, font loading, layout, and quad generation.
//!
//! The crate emits text-local `TextQuad` values. World transforms and NBT
//! version differences live in the mesh and block-entity layers.

mod bitmap;
mod component;
mod diagnostics;
mod error;
mod font;
mod layout;
mod snapshot;
mod style;
mod unihex;
mod util;

pub use component::{TextComponent, TextContent};
pub use diagnostics::TextDiagnostics;
pub use error::{TextError, TextErrorCode};
pub use font::{FontOptions, FontSet, Glyph, GlyphRun};
pub use layout::{TextLayout, TextLine, TextQuad};
pub use snapshot::{TextRenderer, TextSnapshot};
pub use style::{DEFAULT_FONT, LEGACY_COLORS, TextAlignment, TextOptions, TextStyle};
