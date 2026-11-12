mod catalog;
mod report;
mod snapshot;
mod tint;
mod types;

pub use catalog::{EntityMaterialSet, key_for};
pub use report::{EntityMaterialDiagnostics, EntityMaterialReport};
pub use snapshot::EntitySnapshot;
pub use tint::{DYE_COLORS, dye_color, resolve_tint};
pub use types::{EntityMaterialKey, EntityMaterialKind, EntityTexture, ResolvedEntityMaterial};
