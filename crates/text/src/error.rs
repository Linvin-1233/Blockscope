use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextErrorCode {
    FontNotFound,
    FontInvalid,
    AssetRead,
}

impl TextErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FontNotFound => "FONT_NOT_FOUND",
            Self::FontInvalid => "FONT_INVALID",
            Self::AssetRead => "ASSET_READ_FAILED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextError {
    pub code: TextErrorCode,
    pub message: String,
}

impl TextError {
    pub fn new(code: TextErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for TextError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for TextError {}
