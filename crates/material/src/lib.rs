//! Minecraft resource-pack blockstate, model, and texture loading.

mod blockstate;
mod catalog;
mod chest;
mod entity;
mod error;
mod json;
mod model;
mod source;
mod texture;
mod tint;
mod util;

pub use catalog::{
    MaterialDiagnostics, MaterialEntry, MaterialInfo, MaterialKind, MaterialReport, MaterialSet,
    MaterialSnapshot,
};
pub use entity::{
    DYE_COLORS, EntityMaterialDiagnostics, EntityMaterialKey, EntityMaterialKind,
    EntityMaterialReport, EntityMaterialSet, EntitySnapshot, EntityTexture, ResolvedEntityMaterial,
    dye_color, key_for, resolve_tint,
};
pub use error::{MaterialError, MaterialErrorCode};
pub use source::{AssetSource, asset_path};
pub use texture::{Texture, TextureFilter, TextureSet};

pub const CRATE_NAME: &str = "blockscope-material";
