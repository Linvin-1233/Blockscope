//! Static entity geometry, page placement, and texture merging for Blockscope.
//!
//! The crate consumes the catalog, material, item, and text snapshots and emits
//! page-local `Quad` values. World placement is part of the entity transform;
//! the block mesh builder remains unchanged.

mod attachment;
mod billboard;
mod block;
mod block_entity;
#[path = "block_entity/registry.rs"]
mod block_entity_registry;
mod diagnostics;
mod display;
mod error;
mod geometry;
mod item;
mod item_cluster;
mod mesh;
mod painting;
mod parts;
mod prepare;
mod projectile;
mod quad;
mod report;
mod sign;
mod snapshot;
mod special;
mod text;
mod texture;
mod transform;

pub use attachment::{AttachmentOutput, build_attachments};
pub use billboard::billboard_quads;
#[cfg(feature = "fixture-audit")]
#[doc(hidden)]
pub use block::audit_block_equipment_reads;
pub use block::{
    block_quads, block_state_from_nbt, collect_block_states, parse_block_state_string,
    quads_for_state,
};
#[cfg(feature = "fixture-audit")]
#[doc(hidden)]
pub use block_entity::audit_block_entity_reads;
pub use block_entity::{
    append_block_entity_details, collect_block_entity_item_stacks, has_block_entity_details,
};
#[cfg(feature = "fixture-audit")]
#[doc(hidden)]
pub use block_entity_registry::{
    BlockEntityTypeCheck, block_entity_owner, check_block_entity_type,
};
pub use diagnostics::{
    EntityMeshDiagnostic, INVALID_ATTACHMENT, INVALID_DISPLAY, INVALID_TRANSFORM, MISSING_ITEM,
    MISSING_MODEL, MISSING_SPECIAL, MISSING_TEXT, MISSING_TEXTURE, UNKNOWN_ENTITY,
};
pub use display::{DisplayOutput, display_quads};
pub use error::{EntityMeshError, EntityMeshErrorCode};
pub use geometry::{BoxSurface, box_quads, texture_layer};
pub use item::{
    ItemOutput, collect_item_stacks, item_attachment_quads, item_entity_quads, item_frame_quads,
};
pub use mesh::{EntityKindCounts, EntityMesh, EntityMeshLimits, EntityMeshStatistics, PageBuilder};
pub use painting::painting_quads;
pub use parts::{PartsInput, PartsOutput, build_parts};
pub use prepare::{
    PreparedEntityMesh, PreparedSceneMesh, PreparedSceneStream, ScenePreparationError,
    has_supplemental_geometry, prepare_entity_mesh, prepare_scene_mesh, prepare_scene_stream,
    prepare_scene_stream_with_phases, requires_prepared_bounds, static_block_framing,
    static_block_render_bounds,
};
pub use quad::EntityQuad;
pub use report::{
    EntityContentOptions, RenderBounds, ScenePreparationOptions, SceneRenderReport,
    SceneResourceReport,
};
pub use sign::{
    has_sign_text, has_sign_text as has_sign_text_with_legacy_lines, prepare_sign_fonts,
};
pub use snapshot::{EntityMeshInputs, build_entity_mesh};
pub use special::{
    SpecialEntityContext, SpecialEntityHandler, SpecialEntityRegistry, SpecialOutput, build_special,
};
pub use texture::TextureSources;
pub use transform::Transform;

pub const CRATE_NAME: &str = "blockscope-entity-mesh";
