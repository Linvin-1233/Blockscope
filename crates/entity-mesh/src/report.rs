use crate::{EntityMeshDiagnostic, EntityMeshStatistics};
use blockscope_mesh::MeshBuildOptions;
use blockscope_scene::Bounds;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct EntityContentOptions {
    pub include_entities: bool,
    pub include_block_entity_details: bool,
}

impl Default for EntityContentOptions {
    fn default() -> Self {
        Self {
            include_entities: true,
            include_block_entity_details: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ScenePreparationOptions {
    pub mesh: MeshBuildOptions,
    pub content: EntityContentOptions,
    pub threads: u32,
    pub max_texture_bytes: u64,
}

impl Default for ScenePreparationOptions {
    fn default() -> Self {
        Self {
            mesh: MeshBuildOptions::default(),
            content: EntityContentOptions::default(),
            threads: 0,
            max_texture_bytes: 256 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderBounds {
    pub min: [i64; 3],
    pub max_exclusive: [i64; 3],
}

impl From<Bounds> for RenderBounds {
    fn from(bounds: Bounds) -> Self {
        Self {
            min: bounds.min,
            max_exclusive: bounds.max_exclusive,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneResourceReport {
    pub materials: blockscope_material::MaterialDiagnostics,
    pub entities: blockscope_material::EntityMaterialDiagnostics,
    pub items: blockscope_item::ItemDiagnostics,
    pub text: blockscope_text::TextDiagnostics,
    pub missing_texture_paths: Vec<String>,
}

/// Preparation evidence, independent of the parser manifest and selected rasterizer.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneRenderReport {
    pub schema_version: u32,
    pub content: EntityContentOptions,
    pub render_bounds: RenderBounds,
    pub entities: EntityMeshStatistics,
    pub diagnostics: Vec<EntityMeshDiagnostic>,
    pub resources: SceneResourceReport,
}
