use crate::predicate::Predicate;
use crate::variant::VariantModel;
use serde::Deserialize;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntityCategory {
    Humanoid,
    Animal,
    Monster,
    Misc,
}

impl EntityCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Humanoid => "humanoid",
            Self::Animal => "animal",
            Self::Monster => "monster",
            Self::Misc => "misc",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntityDimensions {
    pub width: f32,
    pub height: f32,
}

impl Default for EntityDimensions {
    fn default() -> Self {
        Self {
            width: 0.6,
            height: 1.8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionRange {
    pub min: i32,
    #[serde(default)]
    pub max: Option<i32>,
}

impl VersionRange {
    pub fn contains(&self, data_version: i32) -> bool {
        data_version >= self.min && self.max.is_none_or(|max| data_version <= max)
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        let self_max = self.max.unwrap_or(i32::MAX);
        let other_max = other.max.unwrap_or(i32::MAX);
        self.min <= other_max && other.min <= self_max
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EntityVariant {
    pub id: String,
    #[serde(default)]
    pub when: Option<Predicate>,
    pub model: VariantModel,
    pub reviewed: bool,
    pub source_version: String,
    #[serde(default)]
    pub notes: Option<String>,
}

impl EntityVariant {
    pub const fn model_kind(&self) -> &'static str {
        self.model.kind()
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EntityTypeFile {
    pub id: String,
    pub versions: VersionRange,
    pub category: EntityCategory,
    pub dimensions: EntityDimensions,
    pub default_variant: String,
    pub variants: Vec<EntityVariant>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EntityType {
    pub id: String,
    pub versions: VersionRange,
    pub category: EntityCategory,
    pub dimensions: EntityDimensions,
    pub default_variant: String,
    pub variants: Vec<Arc<EntityVariant>>,
}
