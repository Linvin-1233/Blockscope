use crate::entity::catalog::key_for;
use crate::entity::report::EntityMaterialDiagnostics;
use crate::entity::types::{EntityMaterialKey, ResolvedEntityMaterial};
use crate::texture::TextureSet;
use blockscope_entity::{EntityCatalog, ResolvedEntity};
use blockscope_scene::Entity;
use std::collections::HashMap;
use std::sync::Arc;

/// Immutable entity material snapshot for parallel mesh building.
pub struct EntitySnapshot {
    catalog: &'static EntityCatalog,
    resolved: HashMap<EntityMaterialKey, Arc<ResolvedEntityMaterial>>,
    textures: TextureSet,
    diagnostics: EntityMaterialDiagnostics,
}

impl EntitySnapshot {
    pub(crate) fn new(
        catalog: &'static EntityCatalog,
        resolved: HashMap<EntityMaterialKey, Arc<ResolvedEntityMaterial>>,
        textures: TextureSet,
        diagnostics: EntityMaterialDiagnostics,
    ) -> Self {
        Self {
            catalog,
            resolved,
            textures,
            diagnostics,
        }
    }

    pub fn resolve(
        &self,
        entity: &Entity,
        data_version: i32,
    ) -> Option<Arc<ResolvedEntityMaterial>> {
        let resolved = self.catalog.resolve(entity, data_version);
        self.resolved
            .get(&key_for(&resolved, entity, data_version))
            .cloned()
    }

    /// Resolve the full catalog entry for callers that need geometry and pose.
    pub fn resolved(&self, entity: &Entity, data_version: i32) -> ResolvedEntity {
        self.catalog.resolve(entity, data_version)
    }

    pub fn textures(&self) -> &TextureSet {
        &self.textures
    }

    pub fn diagnostics(&self) -> &EntityMaterialDiagnostics {
        &self.diagnostics
    }

    pub fn len(&self) -> usize {
        self.resolved.len()
    }

    pub fn is_empty(&self) -> bool {
        self.resolved.is_empty()
    }
}
