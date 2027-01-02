//! Minecraft resource-pack blockstate, model, and texture loading.

mod block_entity;
mod blockstate;
mod catalog;
mod chest;
mod display;
mod entity;
mod error;
mod json;
mod model;
mod sign;
mod source;
mod texture;
mod tint;
mod util;

pub use block_entity::load_block_entity_texture;
pub use catalog::{
    MaterialDiagnostics, MaterialEntry, MaterialInfo, MaterialKind, MaterialReport, MaterialSet,
    MaterialSnapshot,
};
pub use display::{GuiLight, ItemDisplayContext, ItemTransform, ItemTransforms};
pub use entity::{
    DYE_COLORS, EntityMaterialDiagnostics, EntityMaterialKey, EntityMaterialKind,
    EntityMaterialReport, EntityMaterialSet, EntitySnapshot, EntityTexture, ResolvedEntityMaterial,
    dye_color, key_for, resolve_tint,
};
pub use error::{MaterialError, MaterialErrorCode};
pub use json::ModelOverride;
pub use model::{
    BuiltinModel, ModelChain, ResolvedTexture, build_item_quads, build_model, resolve_model,
    resolve_texture,
};
pub use source::{AssetSource, asset_path};
pub use texture::{EntityTexturePass, PortalEffect, Texture, TextureFilter, TextureSet};
pub use tint::foliage_tint;

pub use blockscope_mesh::{BlockEntityGeometry, BlockEntityTexture, block_entity_geometry};

pub const CRATE_NAME: &str = "blockscope-material";
