use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemErrorCode {
    AssetRead,
    InvalidJson,
    InvalidStack,
    UnsupportedVersion,
}

impl ItemErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AssetRead => "ITEM_ASSET_READ_FAILED",
            Self::InvalidJson => "ITEM_JSON_INVALID",
            Self::InvalidStack => "ITEM_STACK_INVALID",
            Self::UnsupportedVersion => "ITEM_VERSION_UNSUPPORTED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemError {
    pub code: ItemErrorCode,
    pub message: String,
}

impl ItemError {
    pub fn new(code: ItemErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn read(message: impl Into<String>) -> Self {
        Self::new(ItemErrorCode::AssetRead, message)
    }

    pub fn json(message: impl Into<String>) -> Self {
        Self::new(ItemErrorCode::InvalidJson, message)
    }

    pub fn stack(message: impl Into<String>) -> Self {
        Self::new(ItemErrorCode::InvalidStack, message)
    }

    pub fn version(message: impl Into<String>) -> Self {
        Self::new(ItemErrorCode::UnsupportedVersion, message)
    }
}

impl fmt::Display for ItemError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for ItemError {}
