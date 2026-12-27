use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDiagnostics {
    pub items_loaded: u64,
    pub models_loaded: u64,
    pub generated_models: u64,
    pub cuboid_models: u64,
    pub composite_models: u64,
    pub special_models: u64,
    pub empty_models: u64,
    pub missing_models: u64,
    pub missing_textures: u64,
    pub unknown_items: u64,
    pub invalid_stacks: u64,
    pub legacy_predicates: u64,
    pub unsupported_definitions: u64,
    pub unsupported_namespaces: u64,
    pub unsupported_properties: u64,
    pub unsupported_tints: u64,
    pub missing_special_handlers: u64,
    /// Preparation gaps retain their special descriptors and are never hidden by registration.
    pub special_model_issues: Vec<String>,
}
