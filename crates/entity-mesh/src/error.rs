use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityMeshErrorCode {
    Limit,
    Coordinate,
    TextureMerge,
    InvalidTransform,
    Internal,
}

impl EntityMeshErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Limit => "ENTITY_MESH_LIMIT",
            Self::Coordinate => "ENTITY_MESH_COORDINATE",
            Self::TextureMerge => "ENTITY_MESH_TEXTURE_MERGE",
            Self::InvalidTransform => "ENTITY_MESH_INVALID_TRANSFORM",
            Self::Internal => "ENTITY_MESH_INTERNAL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityMeshError {
    pub code: EntityMeshErrorCode,
    pub message: String,
}

impl EntityMeshError {
    pub fn new(code: EntityMeshErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn limit(message: impl Into<String>) -> Self {
        Self::new(EntityMeshErrorCode::Limit, message)
    }

    pub fn coordinate(message: impl Into<String>) -> Self {
        Self::new(EntityMeshErrorCode::Coordinate, message)
    }

    pub fn texture(message: impl Into<String>) -> Self {
        Self::new(EntityMeshErrorCode::TextureMerge, message)
    }

    pub fn transform(message: impl Into<String>) -> Self {
        Self::new(EntityMeshErrorCode::InvalidTransform, message)
    }
}

impl fmt::Display for EntityMeshError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for EntityMeshError {}
