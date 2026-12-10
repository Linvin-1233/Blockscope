use crate::attachment::{Attachment, TransformSpec};
use crate::path::NbtPath;
use crate::pose::PoseRules;
use crate::predicate::ScalarValue;
use blockscope_mesh::RenderLayer;
use serde::Deserialize;
use std::collections::BTreeMap;

/// Kind-specific model descriptor selected by a variant.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VariantModel {
    Parts(Box<PartsVariant>),
    Block(BlockVariant),
    Item(ItemVariant),
    Painting(PaintingVariant),
    Billboard(BillboardVariant),
    Display(DisplayVariant),
    Special(SpecialVariant),
}

impl VariantModel {
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Parts(_) => "parts",
            Self::Block(_) => "block",
            Self::Item(_) => "item",
            Self::Painting(_) => "painting",
            Self::Billboard(_) => "billboard",
            Self::Display(_) => "display",
            Self::Special(_) => "special",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PartsVariant {
    pub family: String,
    pub textures: Vec<String>,
    #[serde(default)]
    pub texture_selectors: Vec<TextureSelector>,
    /// Extra full-model passes that re-draw every box with another texture slot.
    /// Horse markings use this to overlay the marking sprite on the base coat.
    #[serde(default)]
    pub texture_overlays: Vec<TextureOverlay>,
    #[serde(default)]
    pub texture_tints: Vec<Option<Tint>>,
    #[serde(default)]
    pub tint: Option<Tint>,
    #[serde(default = "unit_scale")]
    pub scale: f32,
    #[serde(default)]
    pub pose: Option<PoseRules>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

/// Selects a texture path for one texture slot from an NBT scalar.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TextureSelector {
    pub slot: usize,
    pub source: NbtPath,
    pub cases: BTreeMap<String, String>,
    /// Optional bit-field extraction applied to integer NBT before case lookup.
    #[serde(default)]
    pub mask: Option<u64>,
    #[serde(default)]
    pub shift: u32,
    /// `None` (or an omitted field) means the slot is absent when no case
    /// matches.
    #[serde(default)]
    pub default: Option<String>,
}

/// A whole-model texture pass. Every box keeps its geometry and UV, but uses
/// `texture` instead of its own slot.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TextureOverlay {
    pub texture: usize,
    #[serde(default)]
    pub layer: Option<RenderLayer>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct BlockVariant {
    pub state: NbtPath,
    #[serde(default)]
    pub transform: TransformSpec,
    /// Vanilla default state when the saved state path is absent.
    #[serde(default)]
    pub default_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemVariant {
    pub stack: NbtPath,
    #[serde(default)]
    pub transform: TransformSpec,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PaintingVariant {
    pub motive: NbtPath,
    pub default_motive: String,
    pub motives: BTreeMap<String, PaintingSize>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaintingSize {
    pub texture: String,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub reviewed: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BillboardVariant {
    pub texture: String,
    #[serde(default = "unit_size")]
    pub size: [f32; 2],
    /// World-space offset from the entity origin after the billboard plane is
    /// centered. Vanilla orb sprites use this to sit above the saved position.
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default)]
    pub layer: Option<RenderLayer>,
    #[serde(default)]
    pub tint: Option<Tint>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DisplayVariant {
    pub display_kind: DisplayKind,
    pub source: NbtPath,
    #[serde(default)]
    pub transform: Option<NbtPath>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DisplayKind {
    Block,
    Item,
    Text,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecialVariant {
    pub handler: String,
    #[serde(default)]
    pub options: BTreeMap<String, ScalarValue>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Tint {
    Fixed {
        color: String,
    },
    Dye {
        path: NbtPath,
    },
    /// One packed dye byte, using vanilla's texture diffuse RGB palette.
    PackedDye {
        path: NbtPath,
        shift: u32,
    },
    Grass,
    Foliage,
    Water,
}

fn unit_scale() -> f32 {
    1.0
}

fn unit_size() -> [f32; 2] {
    [1.0, 1.0]
}
