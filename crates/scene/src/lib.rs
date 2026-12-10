//! Canonical scene representation shared by the parser and renderer.

#[cfg(test)]
mod bench;
mod block_entity;
mod block_state;
mod bounds;
mod diagnostic;
mod entity;
mod error;
mod hash;
mod manifest;
mod metadata;
mod packed;
mod region;
mod scene;
mod statistics;
mod threads;

pub use block_entity::BlockEntity;
pub use block_state::BlockStateKey;
pub use bounds::Bounds;
pub use diagnostic::{Diagnostic, DiagnosticCode, DiagnosticSeverity};
pub use entity::Entity;
pub use error::{SceneError, SceneErrorCode};
pub use hash::{Sha256Digest, sha256};
pub use manifest::{
    MANIFEST_SCHEMA_VERSION, Manifest, ManifestBounds, ManifestDiagnostic, ManifestMetadata,
    ManifestRegion, ManifestStatistics, ParserInfo,
};
pub use metadata::SceneMetadata;
pub use packed::PackedIndices;
pub use region::Region;
pub use scene::Scene;
pub use statistics::BlockStatistics;
pub use threads::{MAX_WORKERS, worker_count};

pub const CRATE_NAME: &str = "blockscope-scene";
