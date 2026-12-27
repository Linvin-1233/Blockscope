use crate::path::NbtPath;
use crate::predicate::Predicate;
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttachmentKind {
    Item,
    Block,
    Text,
}

/// Item display and hand-layer placement. Existing attachments retain FIXED placement.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentItemContext {
    #[default]
    Fixed,
    Ground,
    ThirdPersonRightHand,
    ThirdPersonLeftHand,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Attachment {
    #[serde(default)]
    pub part: Option<String>,
    pub kind: AttachmentKind,
    pub source: NbtPath,
    #[serde(default)]
    pub when: Option<Predicate>,
    #[serde(default)]
    pub transform: TransformSpec,
    /// Block state used when the saved source path is absent.
    #[serde(default)]
    pub default_state: Option<String>,
    /// A fixed block layer, independent of the entity's saved block-state fields.
    #[serde(default)]
    pub fixed_state: Option<String>,
    /// Adds a saved integer offset (in model units) to the local Y translation.
    #[serde(default)]
    pub display_offset: Option<DisplayOffsetSpec>,
    /// Centers block geometry in X/Z and applies the part-style transform order.
    /// Payload blocks use vanilla block-display placement.
    #[serde(default = "centered_by_default")]
    pub centered: bool,
    #[serde(default)]
    pub item_context: AttachmentItemContext,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DisplayOffsetSpec {
    pub source: NbtPath,
    #[serde(default = "default_display_offset")]
    pub default: i32,
}

fn centered_by_default() -> bool {
    true
}

fn default_display_offset() -> i32 {
    6
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransformSpec {
    #[serde(default)]
    pub translation: [f32; 3],
    #[serde(default)]
    pub rotation: [f32; 3],
    #[serde(default = "unit_scale")]
    pub scale: [f32; 3],
}

impl Default for TransformSpec {
    fn default() -> Self {
        Self {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: unit_scale(),
        }
    }
}

fn unit_scale() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}
