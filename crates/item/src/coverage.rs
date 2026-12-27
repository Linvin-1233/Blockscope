use crate::definition::normalize_model_path;
use crate::error::ItemError;
use crate::snapshot::ItemRenderer;
use crate::special::{SpecialItemHandlers, special_kind_available};
use crate::{ItemMeshKind, ItemRenderContext, ItemStack};
use blockscope_material::AssetSource;
use blockscope_nbt::{NbtCompound, NbtValue};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const REGISTRY_REPORT: &str = "reports/registries.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemCoverageDenominator {
    Registry,
    ModernDefinitions,
    LegacyModels,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemCoverageEntry {
    pub id: String,
    pub kind: String,
    pub special: Option<String>,
    pub missing_handler: bool,
    pub missing_texture: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemCoverage {
    pub total: u64,
    pub generated: u64,
    pub cuboid: u64,
    pub composite: u64,
    pub special: u64,
    pub empty: u64,
    pub missing: u64,
    pub unsupported_definitions: u64,
    pub unsupported_namespaces: u64,
    pub unsupported_properties: u64,
    pub unsupported_tints: u64,
    pub missing_textures: u64,
    pub missing_texture_paths: Vec<String>,
    pub missing_special_handlers: u64,
    pub special_model_issues: Vec<String>,
    pub entries: Vec<ItemCoverageEntry>,
}

impl ItemCoverage {
    /// Whether every scanned item resolved without a coverage gap.
    /// Use [`scan_with_denominator`] to also check where the item IDs came from.
    pub fn is_complete(&self) -> bool {
        self.missing == 0
            && self.unsupported_definitions == 0
            && self.unsupported_namespaces == 0
            && self.unsupported_properties == 0
            && self.unsupported_tints == 0
            && self.missing_textures == 0
            && self.missing_special_handlers == 0
            && self.special_model_issues.is_empty()
    }
}

/// Scan registered items when a report matches the data version, or enumerate
/// item models/definitions when no matching report is available.
pub fn scan(
    source: AssetSource,
    data_version: i32,
    handlers: SpecialItemHandlers,
) -> Result<ItemCoverage, ItemError> {
    scan_with_denominator(source, data_version, handlers).map(|(coverage, _)| coverage)
}

/// Scan default item stacks and report how their IDs were obtained.
pub fn scan_with_denominator(
    source: AssetSource,
    data_version: i32,
    handlers: SpecialItemHandlers,
) -> Result<(ItemCoverage, ItemCoverageDenominator), ItemError> {
    let (ids, denominator) = if let Some(ids) = registry_ids(&source, data_version)? {
        (ids, ItemCoverageDenominator::Registry)
    } else if data_version >= 4189 {
        (
            modern_ids(&source)?,
            ItemCoverageDenominator::ModernDefinitions,
        )
    } else {
        (legacy_ids(&source)?, ItemCoverageDenominator::LegacyModels)
    };

    let mut renderer = ItemRenderer::open(source)?;
    renderer.set_special_handlers(handlers.clone());
    for id in &ids {
        renderer.prepare(&default_stack(id), data_version);
    }
    let snapshot = renderer.snapshot();

    let mut coverage = ItemCoverage {
        total: ids.len() as u64,
        ..ItemCoverage::default()
    };
    for id in &ids {
        let stack = default_stack(id);
        let mesh = snapshot.resolve(&stack, data_version, &ItemRenderContext::default());
        match mesh.kind {
            ItemMeshKind::Generated => coverage.generated += 1,
            ItemMeshKind::Cuboid => coverage.cuboid += 1,
            ItemMeshKind::Composite => coverage.composite += 1,
            ItemMeshKind::Special => coverage.special += 1,
            ItemMeshKind::Empty => coverage.empty += 1,
            ItemMeshKind::Missing => coverage.missing += 1,
        }
        let special = mesh.special.as_ref().map(|special| special.kind.clone());
        let missing_handler = mesh.diagnostics.missing_special_handlers > 0
            || special
                .as_deref()
                .is_some_and(|kind| !handlers.is_registered(kind));
        if missing_handler {
            coverage.missing_special_handlers += 1;
        }
        coverage.entries.push(ItemCoverageEntry {
            id: id.clone(),
            kind: mesh.kind.as_str().to_string(),
            special,
            missing_handler,
            missing_texture: mesh
                .quads
                .iter()
                .any(|quad| quad.texture == blockscope_mesh::NO_TEXTURE),
        });
    }

    let diagnostics = snapshot.diagnostics();
    coverage.unsupported_definitions = diagnostics.unsupported_definitions;
    coverage.unsupported_namespaces = diagnostics.unsupported_namespaces;
    coverage.unsupported_properties = diagnostics.unsupported_properties;
    coverage.unsupported_tints = diagnostics.unsupported_tints;
    coverage.missing_textures = diagnostics.missing_textures;
    coverage
        .special_model_issues
        .clone_from(&diagnostics.special_model_issues);
    coverage.missing_texture_paths = snapshot.textures().missing_paths().to_vec();
    Ok((coverage, denominator))
}

fn registry_ids(source: &AssetSource, data_version: i32) -> Result<Option<Vec<String>>, ItemError> {
    #[derive(Deserialize)]
    struct RegistryReport {
        #[serde(rename = "minecraft:item")]
        item: ItemRegistry,
    }

    #[derive(Deserialize)]
    struct ItemRegistry {
        entries: BTreeMap<String, RegistryEntry>,
    }

    #[derive(Deserialize)]
    struct RegistryEntry {
        protocol_id: i32,
    }

    let Some(bytes) = source
        .read_versioned_report(REGISTRY_REPORT, data_version)
        .map_err(|error| ItemError::read(error.to_string()))?
    else {
        return Ok(None);
    };
    let report: RegistryReport = serde_json::from_slice(&bytes)
        .map_err(|error| ItemError::json(format!("{REGISTRY_REPORT}: {error}")))?;
    let ids: Vec<_> = report
        .item
        .entries
        .into_iter()
        .filter_map(|(id, entry)| (entry.protocol_id >= 0).then_some(id))
        .collect();
    if ids.is_empty() {
        return Err(ItemError::json(format!(
            "{REGISTRY_REPORT}: minecraft:item has no registered entries"
        )));
    }
    if let Some(id) = ids.iter().find(|id| {
        id.split_once(':')
            .is_none_or(|(namespace, path)| namespace.is_empty() || path.is_empty())
    }) {
        return Err(ItemError::json(format!(
            "{REGISTRY_REPORT}: invalid item ID '{id}'"
        )));
    }
    Ok(Some(ids))
}

fn default_stack(id: &str) -> ItemStack {
    let mut compound = NbtCompound::default();
    compound.insert("id".to_string(), NbtValue::String(id.to_string()));
    compound.insert("count".to_string(), NbtValue::Int(1));
    ItemStack::from_compound(&compound).expect("coverage item id is valid")
}

fn modern_ids(source: &AssetSource) -> Result<Vec<String>, ItemError> {
    let paths = source
        .list("assets/minecraft/items")
        .map_err(|error| ItemError::read(error.to_string()))?;
    Ok(paths
        .into_iter()
        .filter_map(|path| path.strip_suffix(".json").map(str::to_string))
        .filter_map(|path| {
            path.strip_prefix("assets/minecraft/items/")
                .map(|name| format!("minecraft:{name}"))
        })
        .collect())
}

fn legacy_ids(source: &AssetSource) -> Result<Vec<String>, ItemError> {
    let paths = source
        .list("assets/minecraft/models/item")
        .map_err(|error| ItemError::read(error.to_string()))?;
    let mut referenced = std::collections::HashSet::new();
    for path in &paths {
        let Some(bytes) = source
            .read(path)
            .map_err(|error| ItemError::read(error.to_string()))?
        else {
            continue;
        };
        let Ok(json) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if let Some(parent) = json.get("parent").and_then(Value::as_str) {
            referenced.insert(normalize_model_path(parent));
        }
        if let Some(overrides) = json.get("overrides").and_then(Value::as_array) {
            for entry in overrides {
                if let Some(model) = entry.get("model").and_then(Value::as_str) {
                    referenced.insert(normalize_model_path(model));
                }
            }
        }
    }

    let mut ids = Vec::new();
    for path in paths {
        let Some(relative) = path.strip_prefix("assets/minecraft/models/") else {
            continue;
        };
        let Some(name) = relative.strip_suffix(".json") else {
            continue;
        };
        if referenced.contains(name) {
            continue;
        }
        if let Some(id) = name.strip_prefix("item/") {
            ids.push(format!("minecraft:{id}"));
        }
    }
    Ok(ids)
}

pub fn special_coverage(handlers: &SpecialItemHandlers, data_version: i32) -> Vec<&'static str> {
    crate::special::SPECIAL_ITEM_KINDS
        .iter()
        .copied()
        .filter(|kind| special_kind_available(kind, data_version))
        .filter(|kind| !handlers.is_registered(kind))
        .collect()
}
