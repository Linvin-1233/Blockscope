use std::fmt;

/// Stable renderer errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderErrorCode {
    InvalidOptions,
    OutputTooLarge,
    MeshLimitExceeded,
    PngEncodeFailed,
    TempStorageFailed,
    TranslucentBudgetExceeded,
    BackendUnavailable,
    GpuRenderFailed,
    NavigationBudgetExceeded,
    /// The scene contains billboard quads that the interactive GPU path
    /// cannot orient. The offline CPU-projected path still renders them.
    BillboardUnsupported,
}

impl RenderErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidOptions => "INVALID_RENDER_OPTIONS",
            Self::MeshLimitExceeded => "MESH_LIMIT_EXCEEDED",
            Self::OutputTooLarge => "OUTPUT_TOO_LARGE",
            Self::PngEncodeFailed => "PNG_ENCODE_FAILED",
            Self::TempStorageFailed => "TEMP_STORAGE_FAILED",
            Self::TranslucentBudgetExceeded => "TRANSLUCENT_BUDGET_EXCEEDED",
            Self::BackendUnavailable => "BACKEND_UNAVAILABLE",
            Self::GpuRenderFailed => "GPU_RENDER_FAILED",
            Self::NavigationBudgetExceeded => "NAVIGATION_BUDGET_EXCEEDED",
            Self::BillboardUnsupported => "BILLBOARD_UNSUPPORTED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderError {
    pub code: RenderErrorCode,
    pub message: String,
}

impl RenderError {
    #[cfg(feature = "gpu")]
    pub(crate) fn navigation_budget() -> Self {
        Self::new(
            RenderErrorCode::NavigationBudgetExceeded,
            "navigation frame budget exceeded",
        )
    }

    pub fn new(code: RenderErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(RenderErrorCode::InvalidOptions, message)
    }

    pub fn too_large(message: impl Into<String>) -> Self {
        Self::new(RenderErrorCode::OutputTooLarge, message)
    }

    pub fn png(message: impl Into<String>) -> Self {
        Self::new(RenderErrorCode::PngEncodeFailed, message)
    }

    pub fn temp_storage(message: impl Into<String>) -> Self {
        Self::new(RenderErrorCode::TempStorageFailed, message)
    }

    pub fn translucent_budget(message: impl Into<String>) -> Self {
        Self::new(RenderErrorCode::TranslucentBudgetExceeded, message)
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(RenderErrorCode::BackendUnavailable, message)
    }

    pub fn gpu(message: impl Into<String>) -> Self {
        Self::new(RenderErrorCode::GpuRenderFailed, message)
    }

    pub fn billboard_unsupported(count: usize) -> Self {
        Self::new(
            RenderErrorCode::BillboardUnsupported,
            format!(
                "interactive GPU sessions cannot orient {count} billboard quads; use the CPU backend or remove them"
            ),
        )
    }
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for RenderError {}
