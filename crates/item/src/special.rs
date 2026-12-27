use crate::transform::Transform;
use blockscope_material::{GuiLight, ItemTransforms};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransformSpec {
    #[serde(default = "identity_quaternion")]
    pub left_rotation: [f32; 4],
    #[serde(default = "identity_quaternion")]
    pub right_rotation: [f32; 4],
    #[serde(default)]
    pub translation: [f32; 3],
    #[serde(default = "unit_scale")]
    pub scale: [f32; 3],
}

impl Default for TransformSpec {
    fn default() -> Self {
        Self {
            left_rotation: identity_quaternion(),
            right_rotation: identity_quaternion(),
            translation: [0.0; 3],
            scale: unit_scale(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpecialItemModel {
    pub kind: String,
    pub base: Option<String>,
    pub options: BTreeMap<String, Value>,
    pub display: ItemTransforms,
    pub gui_light: GuiLight,
    pub baked_gui_3d: Option<bool>,
    pub transformation: Transform,
}

pub const SPECIAL_ITEM_KINDS: [&str; 17] = [
    "banner",
    "bed",
    "bell",
    "book",
    "bundle/selected_item",
    "chest",
    "conduit",
    "copper_golem_statue",
    "decorated_pot",
    "end_cube",
    "hanging_sign",
    "head",
    "player_head",
    "shield",
    "shulker_box",
    "standing_sign",
    "trident",
];

/// Whether a special kind exists in the requested data version.
pub fn special_kind_available(kind: &str, data_version: i32) -> bool {
    if data_version < 4189 {
        return matches!(
            kind,
            "banner"
                | "bed"
                | "chest"
                | "conduit"
                | "decorated_pot"
                | "head"
                | "player_head"
                | "shield"
                | "shulker_box"
        );
    }
    match kind {
        "bed" | "standing_sign" | "hanging_sign" => (4189..4903).contains(&data_version),
        "bell" | "book" | "end_cube" => data_version >= 4786,
        "copper_golem_statue" => data_version >= 4554,
        "player_head" => data_version >= 4435,
        "banner"
        | "chest"
        | "conduit"
        | "decorated_pot"
        | "head"
        | "shield"
        | "shulker_box"
        | "trident"
        | "bundle/selected_item" => data_version >= 4189,
        _ => false,
    }
}

pub fn is_known_special_kind(kind: &str) -> bool {
    SPECIAL_ITEM_KINDS.contains(&kind)
}

#[derive(Debug, Clone, Default)]
pub struct SpecialItemHandlers {
    registered: HashSet<String>,
}

impl SpecialItemHandlers {
    pub fn register(&mut self, kind: impl Into<String>) {
        self.registered.insert(kind.into());
    }

    pub fn is_registered(&self, kind: &str) -> bool {
        self.registered.contains(kind)
    }

    pub fn missing(&self) -> Vec<&'static str> {
        SPECIAL_ITEM_KINDS
            .iter()
            .copied()
            .filter(|kind| !self.registered.contains(*kind))
            .collect()
    }
}

fn identity_quaternion() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

fn unit_scale() -> [f32; 3] {
    [1.0; 3]
}
