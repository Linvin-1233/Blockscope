use crate::pose::PoseRules;
use crate::predicate::Predicate;
use blockscope_mesh::RenderLayer;
use serde::Deserialize;
use std::collections::BTreeMap;

/// A reusable entity model family: geometry and static pose rules.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ModelFamily {
    pub id: String,
    pub texture_size: [u32; 2],
    /// Atlas dimensions by texture slot; unlisted slots use `texture_size`.
    #[serde(default)]
    pub texture_sizes: BTreeMap<usize, [u32; 2]>,
    #[serde(default)]
    pub translation: [f32; 3],
    pub parts: Vec<ModelPart>,
    #[serde(default)]
    pub pose: PoseRules,
    pub reviewed: bool,
    pub source_version: String,
    #[serde(default)]
    pub notes: Option<String>,
}

impl ModelFamily {
    pub fn all_part_names(&self) -> Vec<&str> {
        let mut names = Vec::new();
        for part in &self.parts {
            part.collect_names(&mut names);
        }
        names
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ModelPart {
    pub name: String,
    #[serde(default)]
    pub pivot: [f32; 3],
    #[serde(default)]
    pub rotation: [f32; 3],
    /// Local scale around the pivot, independent of cuboid UV dimensions.
    #[serde(
        default = "unit_part_scale",
        deserialize_with = "deserialize_part_scale"
    )]
    pub scale: [f32; 3],
    #[serde(default)]
    pub children: Vec<ModelPart>,
    #[serde(default)]
    pub boxes: Vec<ModelBox>,
    #[serde(default)]
    pub visible_when: Option<Predicate>,
}

impl ModelPart {
    fn collect_names<'a>(&'a self, names: &mut Vec<&'a str>) {
        names.push(&self.name);
        for child in &self.children {
            child.collect_names(names);
        }
    }
}

fn all_box_faces() -> [bool; 6] {
    [true; 6]
}

fn unit_uv_scale() -> [f32; 2] {
    [1.0; 2]
}

fn unit_part_scale() -> [f32; 3] {
    [1.0; 3]
}

fn deserialize_part_scale<'de, D>(deserializer: D) -> Result<[f32; 3], D::Error>
where
    D: serde::Deserializer<'de>,
{
    let scale = <[f32; 3]>::deserialize(deserializer)?;
    if scale
        .iter()
        .any(|value| !value.is_finite() || *value == 0.0)
    {
        return Err(serde::de::Error::custom(
            "part scale components must be finite and nonzero",
        ));
    }
    Ok(scale)
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ModelBox {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub uv: [f32; 2],
    /// Vanilla CubeDefinition texture-atlas multiplier, independent of geometry.
    #[serde(default = "unit_uv_scale")]
    pub uv_scale: [f32; 2],
    /// Selected Y-up polygons, before X mirroring: down/up/north/south/west/east.
    #[serde(default = "all_box_faces")]
    pub visible_faces: [bool; 6],
    #[serde(default)]
    pub texture: usize,
    #[serde(default)]
    pub inflate: f32,
    #[serde(default)]
    pub mirror: bool,
    #[serde(default)]
    pub layer: Option<RenderLayer>,
    #[serde(default)]
    pub visible_when: Option<Predicate>,
}
