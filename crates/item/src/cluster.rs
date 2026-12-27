use crate::ItemStack;
use crate::stack::integer;
use blockscope_material::AssetSource;
use serde::Deserialize;
use std::collections::HashMap;

pub const LEGACY_CLUSTER_VERSION: i32 = 3465; // 1.20.1
pub const DEPTH_CLUSTER_VERSION: i32 = 4903; // 26.2

#[derive(Deserialize)]
pub(crate) struct RegistryReport {
    #[serde(rename = "minecraft:item")]
    item: ItemRegistry,
}

#[derive(Deserialize)]
struct ItemRegistry {
    entries: HashMap<String, RegistryEntry>,
}

#[derive(Deserialize)]
struct RegistryEntry {
    protocol_id: i32,
}

impl RegistryReport {
    pub(crate) fn load(source: &AssetSource, version: i32) -> Option<Self> {
        if !matches!(version, LEGACY_CLUSTER_VERSION | DEPTH_CLUSTER_VERSION) {
            return None;
        }
        let bytes = source
            .read_versioned_report("reports/registries.json", version)
            .ok()??;
        serde_json::from_slice(&bytes).ok()
    }

    pub(crate) fn seed(
        &self,
        source: &AssetSource,
        stack: &ItemStack,
        version: i32,
    ) -> Option<i32> {
        let id = self.item.entries.get(&stack.id)?.protocol_id;
        if id < 0 {
            return None;
        }
        let damage = if version == LEGACY_CLUSTER_VERSION {
            match stack.legacy_tag.as_ref().and_then(|tag| tag.get("Damage")) {
                None => 0,
                // The legacy loader may normalize negative damage on tools.
                Some(damage) => i32::try_from(integer(damage)?).ok().filter(|n| *n >= 0)?,
            }
        } else {
            modern_damage(source, stack, version)?
        };
        Some(id.wrapping_add(damage))
    }
}

fn modern_damage(source: &AssetSource, stack: &ItemStack, version: i32) -> Option<i32> {
    #[derive(Deserialize)]
    struct ComponentReport {
        components: Components,
    }

    #[derive(Deserialize)]
    struct Components {
        #[serde(default, rename = "minecraft:max_damage")]
        max_damage: u32,
    }

    // 26.2's default damage is zero. A positive patch value is clamped
    // against the stack's effective max damage, including component removal.
    let damage = match stack.component("minecraft:damage") {
        Some(value) => u32::try_from(integer(value)?).ok()?,
        None => 0,
    };
    if damage == 0 || stack.has_component("!minecraft:max_damage") {
        return Some(0);
    }
    let max_damage = if let Some(value) = stack.component("minecraft:max_damage") {
        u32::try_from(integer(value)?).ok()?
    } else {
        let (namespace, path) = stack.id.split_once(':')?;
        let path = format!("reports/{namespace}/components/item/{path}.json");
        let bytes = source.read_versioned_report(&path, version).ok()??;
        let report: ComponentReport = serde_json::from_slice(&bytes).ok()?;
        report.components.max_damage
    };
    i32::try_from(damage.min(max_damage)).ok()
}
