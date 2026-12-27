//! Entity registry, model DSL, variant resolution, and coverage reporting.
//!
//! This crate is a pure data/resolution layer. It does not load textures, build
//! quads, or render anything.

mod animal_attachments;
mod animal_equipment;
mod animal_historical;
mod animal_late_land;
mod animal_state;
mod armor;
mod attachment;
mod catalog;
mod coverage;
mod entity_type;
mod equipment;
mod error;
mod humanoid_state;
mod model;
mod monster_health;
mod monster_state;
mod path;
mod pose;
mod predicate;
mod resolve;
mod state;
mod variant;
mod villager_state;

pub use attachment::{
    Attachment, AttachmentItemContext, AttachmentKind, DisplayOffsetSpec, TransformSpec,
};
pub use catalog::EntityCatalog;
pub use coverage::{CoverageGap, CoverageReport};
pub use entity_type::{
    EntityCategory, EntityDimensions, EntityType, EntityTypeFile, EntityVariant, VersionRange,
};
pub use error::{EntityCatalogError, EntityCatalogErrorCode};
pub use model::{ModelBox, ModelFamily, ModelPart};
pub use monster_state::{DragonRenderState, dragon_render_state};
pub use path::NbtPath;
pub use pose::{PartBinding, PoseRules, ResolvedPose, ScaleBinding, VisibilityBinding};
pub use predicate::{Predicate, ScalarValue};
pub use resolve::{ResolvedEntity, ResolvedModel};
pub use state::{
    AreaEffectCloudState, EntityState, EvokerFangsState, ExperienceOrbState, FireworkRocketState,
    FurnaceMinecartState, InteractionState, ItemState, PillagerState, ShulkerAttachFace,
    ShulkerState,
};
pub use variant::{
    BillboardVariant, BlockVariant, DisplayKind, DisplayVariant, ItemVariant, PaintingSize,
    PaintingVariant, PartsVariant, SpecialVariant, TextureOverlay, TextureSelector, Tint,
    VariantModel,
};
