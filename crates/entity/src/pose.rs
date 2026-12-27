use crate::path::NbtPath;
use crate::predicate::ScalarValue;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// Static pose rules attached to a model family or variant.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PoseRules {
    #[serde(default)]
    pub head_part: Option<String>,
    #[serde(default)]
    pub yaw_source: Option<NbtPath>,
    #[serde(default)]
    pub pitch_source: Option<NbtPath>,
    /// Constant local rotations in degrees, independent of NBT.
    #[serde(default)]
    pub fixed_rotations: BTreeMap<String, [f32; 3]>,
    /// Parts always hidden by this renderer pose, independent of saved NBT.
    #[serde(default)]
    pub hidden_parts: BTreeSet<String>,
    #[serde(default)]
    pub part_bindings: Vec<PartBinding>,
    #[serde(default)]
    pub visibility_bindings: Vec<VisibilityBinding>,
    #[serde(default)]
    pub scale_bindings: Vec<ScaleBinding>,
    #[serde(default)]
    pub numeric_scale_bindings: Vec<NumericScaleBinding>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PartBinding {
    pub part: String,
    pub source: NbtPath,
    #[serde(default = "zero_rotation")]
    pub default: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct VisibilityBinding {
    pub part: String,
    pub source: NbtPath,
    pub equals: ScalarValue,
    #[serde(default)]
    pub missing_visible: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ScaleBinding {
    pub source: NbtPath,
    pub equals: ScalarValue,
    pub scale: f32,
}

/// Integer NBT size conversion, applied as a multiplier after constant scale bindings.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NumericScaleBinding {
    pub source: NbtPath,
    pub default: i64,
    pub offset: i64,
    pub clamp: [i64; 2],
    pub multiplier: f32,
    pub addend: f32,
}

fn zero_rotation() -> [f32; 3] {
    [0.0, 0.0, 0.0]
}

/// Pose values resolved for one entity instance.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedPose {
    pub yaw: f32,
    pub pitch: f32,
    pub head_part: Option<String>,
    pub part_rotations: BTreeMap<String, [f32; 3]>,
    /// Saved-pose offsets in the part's parent space, in Y-up model units.
    pub part_translations: BTreeMap<String, [f32; 3]>,
    pub hidden_parts: BTreeSet<String>,
    /// Hide the living body while retaining equipment layers and attachment transforms.
    pub body_hidden: bool,
    pub scale: f32,
}
