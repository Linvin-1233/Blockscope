use crate::{RenderBackend, RenderError};
use blockscope_material::TextureFilter;
use blockscope_mesh::Rgba;
use blockscope_scene::Bounds;
use serde::{Deserialize, Serialize};

/// Lighting profile used by the CPU rasterizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LightingProfile {
    FlatV1,
    SimpleAoV1,
}

impl LightingProfile {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FlatV1 => "flat-v1",
            Self::SimpleAoV1 => "simple-ao-v1",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "flat-v1" => Some(Self::FlatV1),
            "simple-ao-v1" => Some(Self::SimpleAoV1),
            _ => None,
        }
    }

    pub fn face_shade(self, normal: [f32; 3]) -> f32 {
        match self {
            Self::FlatV1 => 1.0,
            Self::SimpleAoV1 => {
                const LIGHT: [f32; 3] = [0.408_248_3, 0.816_496_6, 0.408_248_3];
                let diffuse =
                    (normal[0] * LIGHT[0] + normal[1] * LIGHT[1] + normal[2] * LIGHT[2]).max(0.0);
                0.55 + 0.45 * diffuse
            }
        }
    }
}

/// CPU projection precision.
///
/// `Exact` keeps screen-space quad points in f64 and is the byte-exact
/// reference. `Fast` stores them as f32, which shrinks the projected table and
/// may move edge and texture-sampling pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RenderPrecision {
    Exact,
    Fast,
}

impl RenderPrecision {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Fast => "fast",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "exact" => Some(Self::Exact),
            "fast" => Some(Self::Fast),
            _ => None,
        }
    }
}

/// Background fill behind the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Background {
    Transparent,
    Solid(Rgba),
}

impl Background {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Transparent => "transparent",
            Self::Solid(_) => "solid",
        }
    }
}

/// Renderer options. Defaults match the standard preview profile.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderOptions {
    pub width: u32,
    pub height: u32,
    /// Horizontal view rotation in degrees. 0 looks from +Z (south); 45 looks
    /// from the south-west. Matches the reference Litematic viewer.
    pub yaw: f32,
    pub elevation: f32,
    pub background: Background,
    pub lighting: LightingProfile,
    /// Fit the camera to the scene's bounding sphere instead of its
    /// yaw-dependent projected silhouette. Keeps orbiting cameras (turntables)
    /// at a constant framing distance. Default `false`.
    pub sphere_fit: bool,
    /// Optional camera bounds override. Mesh builders that append entities set
    /// this to the union of block and entity geometry while leaving
    /// `Scene.bounds` unchanged. Default `None`.
    pub render_bounds: Option<Bounds>,
    /// Optional world point placed at the center of the frame. Default `None`
    /// keeps the effective scene bounds center.
    pub camera_target: Option<[f64; 3]>,
    /// Optional multiplier on the fitted orthographic scale. Values above 1
    /// zoom in; values below 1 zoom out. Default `None` keeps the fit.
    pub camera_zoom: Option<f64>,
    pub tile_size: u32,
    pub padding: f32,
    pub supersample: u32,
    /// Worker threads. 0 selects the available parallelism.
    pub threads: u32,
    pub texture_filter: TextureFilter,
    pub max_pixels: u64,
    pub max_supersampled_pixels: u64,
    /// Opt into the larger local still canvas, independent of pixel budgets.
    pub local_still: bool,
    /// Use the page-streaming rasterizer even when the quad table would fit.
    pub force_streaming: bool,
    /// CPU projection precision. GPU output ignores this setting.
    pub precision: RenderPrecision,
    /// Rasterization backend. See [`RenderBackend`].
    pub backend: RenderBackend,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            width: 1024,
            height: 1024,
            yaw: 45.0,
            elevation: 30.0,
            background: Background::Transparent,
            lighting: LightingProfile::SimpleAoV1,
            sphere_fit: false,
            render_bounds: None,
            camera_target: None,
            camera_zoom: None,
            tile_size: 64,
            padding: 16.0,
            supersample: 2,
            threads: 0,
            texture_filter: TextureFilter::Nearest,
            max_pixels: 16_777_216,
            max_supersampled_pixels: 33_554_432,
            local_still: false,
            force_streaming: false,
            precision: RenderPrecision::Exact,
            backend: RenderBackend::Auto,
        }
    }
}

impl RenderOptions {
    /// Maximum output width or height. The pixel budget alone would allow extreme
    /// aspect ratios that are not useful for previews and complicate the service
    /// contract.
    pub const MAX_DIMENSION: u32 = 4096;
    pub const MAX_STILL_DIMENSION: u32 = 32768;

    pub fn validate(&self) -> Result<(), RenderError> {
        if self.width == 0 || self.height == 0 {
            return Err(RenderError::invalid("width and height must be positive"));
        }
        let max = if self.local_still {
            Self::MAX_STILL_DIMENSION
        } else {
            Self::MAX_DIMENSION
        };
        if self.width > max || self.height > max {
            return Err(RenderError::too_large(format!(
                "width and height must be at most {max}"
            )));
        }

        let pixels = u64::from(self.width) * u64::from(self.height);
        if pixels > self.max_pixels {
            return Err(RenderError::too_large(format!(
                "{pixels} pixels exceed limit {}",
                self.max_pixels
            )));
        }

        if self.supersample == 0 || self.supersample > 4 {
            return Err(RenderError::invalid("supersample must be between 1 and 4"));
        }

        let internal_width = self
            .width
            .checked_mul(self.supersample)
            .ok_or_else(|| RenderError::too_large("internal width overflow"))?;
        let internal_height = self
            .height
            .checked_mul(self.supersample)
            .ok_or_else(|| RenderError::too_large("internal height overflow"))?;
        let internal_pixels = u64::from(internal_width) * u64::from(internal_height);
        if internal_pixels > self.max_supersampled_pixels {
            return Err(RenderError::too_large(format!(
                "{internal_pixels} supersampled pixels exceed limit {}",
                self.max_supersampled_pixels
            )));
        }

        if !self.yaw.is_finite() || !self.elevation.is_finite() {
            return Err(RenderError::invalid("yaw and elevation must be finite"));
        }
        if let Some(target) = self.camera_target
            && !target.iter().all(|value| value.is_finite())
        {
            return Err(RenderError::invalid(
                "camera target must contain finite coordinates",
            ));
        }
        if let Some(zoom) = self.camera_zoom
            && (!zoom.is_finite() || zoom <= 0.0)
        {
            return Err(RenderError::invalid(
                "camera zoom must be a positive finite number",
            ));
        }
        if self.elevation.abs() > 89.9 {
            return Err(RenderError::invalid(
                "elevation must be within -89.9..=89.9 degrees",
            ));
        }
        if self.tile_size == 0 {
            return Err(RenderError::invalid("tile_size must be positive"));
        }
        if self.threads > 256 {
            return Err(RenderError::invalid("threads must be at most 256"));
        }
        if !self.padding.is_finite() || self.padding < 0.0 {
            return Err(RenderError::invalid(
                "padding must be a non-negative finite number",
            ));
        }

        let internal_padding = f64::from(self.padding) * f64::from(self.supersample);
        if f64::from(internal_width) <= 2.0 * internal_padding
            || f64::from(internal_height) <= 2.0 * internal_padding
        {
            return Err(RenderError::invalid("padding leaves no drawable area"));
        }

        Ok(())
    }

    pub fn internal_width(&self) -> u32 {
        self.width * self.supersample
    }

    pub fn internal_height(&self) -> u32 {
        self.height * self.supersample
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elevation_accepts_the_documented_boundary() {
        let options = RenderOptions {
            elevation: 89.9,
            ..Default::default()
        };
        assert!(options.validate().is_ok());

        let options = RenderOptions {
            elevation: 89.91,
            ..Default::default()
        };
        assert!(options.validate().is_err());
    }

    #[test]
    fn camera_zoom_and_target_are_validated() {
        let options = RenderOptions {
            camera_zoom: Some(0.0),
            ..Default::default()
        };
        assert!(options.validate().is_err());

        let options = RenderOptions {
            camera_target: Some([0.0, f64::NAN, 0.0]),
            ..Default::default()
        };
        assert!(options.validate().is_err());

        let options = RenderOptions {
            camera_target: Some([1.0, 2.0, 3.0]),
            camera_zoom: Some(2.0),
            ..Default::default()
        };
        assert!(options.validate().is_ok());
    }

    #[test]
    fn default_backend_is_auto() {
        assert_eq!(RenderOptions::default().backend, RenderBackend::Auto);
    }

    #[test]
    fn default_precision_is_exact() {
        assert_eq!(
            RenderOptions::default().precision,
            super::RenderPrecision::Exact
        );
        assert_eq!(
            super::RenderPrecision::parse("fast"),
            Some(super::RenderPrecision::Fast)
        );
        assert_eq!(super::RenderPrecision::parse("bogus"), None);
    }
}
