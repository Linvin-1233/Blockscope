use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityMaterialDiagnostics {
    pub resolved: u64,
    pub textured: u64,
    pub missing_textures: u64,
    pub invalid_tints: u64,
    pub fallback_materials: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityMaterialReport {
    pub total_entities: u64,
    pub parts: u64,
    pub painting: u64,
    pub billboard: u64,
    pub block: u64,
    pub item: u64,
    pub display: u64,
    pub special: u64,
    pub textured: u64,
    pub missing_textures: u64,
    pub fallback_materials: u64,
}
