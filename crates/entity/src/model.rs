use crate::pose::PoseRules;
use crate::predicate::Predicate;
use blockscope_mesh::RenderLayer;
use serde::Deserialize;

/// A reusable entity model family: geometry and static pose rules.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ModelFamily {
    pub id: String,
    pub texture_size: [u32; 2],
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

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ModelBox {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub uv: [f32; 2],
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
