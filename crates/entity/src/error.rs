use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityCatalogErrorCode {
    InvalidJson,
    UnsupportedSchemaVersion,
    DuplicateEntity,
    DuplicateVariant,
    DuplicateModelFamily,
    UnknownModelFamily,
    UnknownDefaultVariant,
    InvalidVersionRange,
    OverlappingVersionRange,
    InvalidPredicate,
    InvalidModel,
    InvalidTextureIndex,
    InvalidPose,
    InvalidAttachment,
}

impl EntityCatalogErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidJson => "INVALID_JSON",
            Self::UnsupportedSchemaVersion => "UNSUPPORTED_SCHEMA_VERSION",
            Self::DuplicateEntity => "DUPLICATE_ENTITY",
            Self::DuplicateVariant => "DUPLICATE_VARIANT",
            Self::DuplicateModelFamily => "DUPLICATE_MODEL_FAMILY",
            Self::UnknownModelFamily => "UNKNOWN_MODEL_FAMILY",
            Self::UnknownDefaultVariant => "UNKNOWN_DEFAULT_VARIANT",
            Self::InvalidVersionRange => "INVALID_VERSION_RANGE",
            Self::OverlappingVersionRange => "OVERLAPPING_VERSION_RANGE",
            Self::InvalidPredicate => "INVALID_PREDICATE",
            Self::InvalidModel => "INVALID_MODEL",
            Self::InvalidTextureIndex => "INVALID_TEXTURE_INDEX",
            Self::InvalidPose => "INVALID_POSE",
            Self::InvalidAttachment => "INVALID_ATTACHMENT",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityCatalogError {
    pub code: EntityCatalogErrorCode,
    pub message: String,
}

impl EntityCatalogError {
    pub fn new(code: EntityCatalogErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for EntityCatalogError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for EntityCatalogError {}
