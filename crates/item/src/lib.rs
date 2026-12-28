//! Minecraft item stack parsing, model resolution, tinting, and item geometry.
//!
//! The crate emits item-local `ModelQuad` values in block units. World
//! placement and entity attachment transforms live in the mesh layers.

mod cluster;
mod context;
mod coverage;
mod definition;
mod diagnostics;
mod error;
mod model;
mod modern;
mod property;
mod snapshot;
mod special;
#[path = "special/components.rs"]
mod special_components;
#[path = "special/geometry.rs"]
mod special_geometry;
#[path = "special/profile.rs"]
mod special_profile;
#[path = "special/shapes.rs"]
mod special_shapes;
mod stack;
mod tint;
mod transform;
mod trim_textures;

pub use blockscope_material::ItemDisplayContext;
pub use cluster::{
    DEPTH_CLUSTER_VERSION, LEGACY_CLUSTER_VERSION, uses_baked_stack_clusters,
    uses_depth_stack_clusters,
};
pub use context::{Dimension, ItemRenderContext};
pub use coverage::{
    ItemCoverage, ItemCoverageDenominator, ItemCoverageEntry, scan as scan_coverage,
    scan_with_denominator as scan_coverage_with_denominator, special_coverage,
};
pub use definition::{legacy_special_kind, load_legacy_model, normalize_model_path};
pub use diagnostics::ItemDiagnostics;
pub use error::{ItemError, ItemErrorCode};
pub use model::{
    CompositeModel, ConditionModel, GeometryModel, ItemModel, LegacyOverride, LegacySelectModel,
    RangeEntry, RangeModel, SelectCase, SelectModel, build_cuboid, build_generated,
};
pub use modern::load_modern_definition;
pub use property::{ItemProperty, legacy_matches};
pub use snapshot::{ItemMesh, ItemRenderer, ItemSnapshot};
pub use special::{
    SPECIAL_ITEM_KINDS, SpecialItemHandlers, SpecialItemModel, TransformSpec,
    is_known_special_kind, special_kind_available,
};
pub use stack::{CustomModelData, ItemStack};
pub use tint::{TintSource, firework_color, legacy_tint, potion_color};
pub use transform::Transform;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemMeshKind {
    Generated,
    Cuboid,
    Composite,
    Special,
    Empty,
    Missing,
}

impl ItemMeshKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Generated => "generated",
            Self::Cuboid => "cuboid",
            Self::Composite => "composite",
            Self::Special => "special",
            Self::Empty => "empty",
            Self::Missing => "missing",
        }
    }
}

pub const CRATE_NAME: &str = "blockscope-item";
