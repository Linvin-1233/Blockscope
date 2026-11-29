use serde::Serialize;

pub const MISSING_MODEL: &str = "ENTITY_MESH_MISSING_MODEL";
pub const MISSING_TEXTURE: &str = "ENTITY_MESH_MISSING_TEXTURE";
pub const MISSING_SPECIAL: &str = "ENTITY_MESH_MISSING_SPECIAL";
pub const MISSING_ITEM: &str = "ENTITY_MESH_MISSING_ITEM";
pub const MISSING_TEXT: &str = "ENTITY_MESH_MISSING_TEXT";
pub const INVALID_DISPLAY: &str = "ENTITY_MESH_INVALID_DISPLAY";
pub const INVALID_ATTACHMENT: &str = "ENTITY_MESH_INVALID_ATTACHMENT";
pub const UNKNOWN_ENTITY: &str = "ENTITY_MESH_UNKNOWN_ENTITY";
pub const INVALID_TRANSFORM: &str = "ENTITY_MESH_INVALID_TRANSFORM";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityMeshDiagnostic {
    pub region: String,
    pub entity_id: String,
    pub variant_id: Option<String>,
    pub entity_index: usize,
    pub code: &'static str,
    pub message: String,
}

impl EntityMeshDiagnostic {
    pub fn new(
        region: impl Into<String>,
        entity_id: impl Into<String>,
        variant_id: Option<String>,
        entity_index: usize,
        code: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            region: region.into(),
            entity_id: entity_id.into(),
            variant_id,
            entity_index,
            code,
            message: message.into(),
        }
    }
}
