use crate::ItemStack;
use crate::stack::integer;
use blockscope_material::AssetSource;
use serde::Deserialize;
use std::cell::OnceCell;
use std::collections::HashMap;

pub const LEGACY_CLUSTER_VERSION: i32 = 3465; // 1.20.1
pub const DEPTH_CLUSTER_VERSION: i32 = 4903; // 26.2

/// Releases verified to share the depth-based item and vault cluster renderer.
pub const fn uses_depth_stack_clusters(version: i32) -> bool {
    matches!(
        version,
        // 1.21.10, 1.21.11, 26.1, 26.1.1, 26.1.2, 26.2, 26.3
        4556 | 4671 | 4786 | 4788 | 4790 | DEPTH_CLUSTER_VERSION | 5023
    )
}

#[derive(Default)]
pub(crate) struct StackClusters {
    versions: HashMap<i32, Option<VersionClusters>>,
}

struct VersionClusters {
    layer: usize,
    registry: RegistryReport,
    item_defaults: OnceCell<Option<HashMap<String, ComponentReport>>>,
    prepared: HashMap<String, ClusterItem>,
}

#[derive(Default)]
pub(crate) struct StackClusterSnapshot {
    versions: HashMap<i32, HashMap<String, ClusterItem>>,
}

#[derive(Deserialize)]
struct RegistryReport {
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

#[derive(Deserialize)]
struct ComponentReport {
    components: Components,
}

#[derive(Deserialize)]
struct Components {
    #[serde(default, rename = "minecraft:max_damage")]
    max_damage: u32,
}

#[derive(Clone, Copy)]
struct ClusterItem {
    protocol_id: i32,
    // The outer option distinguishes unread defaults from unproven defaults.
    default_max_damage: Option<Option<u32>>,
}

enum ModernDamage {
    Effective(u32),
    NeedsDefault(u32),
}

impl StackClusters {
    pub(crate) fn prepare(&mut self, source: &AssetSource, stack: &ItemStack, version: i32) {
        if stack.count <= 1
            || (version != LEGACY_CLUSTER_VERSION && !uses_depth_stack_clusters(version))
        {
            return;
        }
        if let Some(clusters) = self
            .versions
            .entry(version)
            .or_insert_with(|| VersionClusters::load(source, version))
        {
            clusters.prepare(source, stack, version);
        }
    }

    pub(crate) fn snapshot(&self) -> StackClusterSnapshot {
        StackClusterSnapshot {
            versions: self
                .versions
                .iter()
                .filter_map(|(&version, clusters)| {
                    let clusters = clusters.as_ref()?;
                    (!clusters.prepared.is_empty()).then(|| (version, clusters.prepared.clone()))
                })
                .collect(),
        }
    }
}

impl VersionClusters {
    fn load(source: &AssetSource, version: i32) -> Option<Self> {
        let (layer, bytes) = source
            .find_versioned_report("reports/registries.json", version)
            .ok()??;
        Some(Self {
            layer,
            registry: serde_json::from_slice(&bytes).ok()?,
            item_defaults: OnceCell::new(),
            prepared: HashMap::new(),
        })
    }

    fn prepare(&mut self, source: &AssetSource, stack: &ItemStack, version: i32) {
        let item = if let Some(item) = self.prepared.get_mut(&stack.id) {
            item
        } else {
            let Some(entry) = self.registry.item.entries.get(&stack.id) else {
                return;
            };
            if entry.protocol_id < 0 {
                return;
            }
            self.prepared
                .entry(stack.id.clone())
                .or_insert(ClusterItem {
                    protocol_id: entry.protocol_id,
                    default_max_damage: None,
                })
        };
        if uses_depth_stack_clusters(version)
            && item.default_max_damage.is_none()
            && matches!(modern_damage(stack), Some(ModernDamage::NeedsDefault(_)))
        {
            let max_damage = if matches!(version, 4556 | 4671) {
                // 1.21's report contains all item defaults in one file.
                self.item_defaults
                    .get_or_init(|| {
                        let bytes = source
                            .read_report_in_layer(self.layer, "reports/items.json")
                            .ok()??;
                        serde_json::from_slice(&bytes).ok()
                    })
                    .as_ref()
                    .and_then(|report| report.get(&stack.id))
                    .map(|entry| entry.components.max_damage)
            } else {
                read_default_max_damage(source, self.layer, &stack.id)
            };
            item.default_max_damage = Some(max_damage);
        }
    }
}

impl StackClusterSnapshot {
    pub(crate) fn seed(&self, stack: &ItemStack, version: i32) -> Option<i32> {
        if stack.count <= 1 {
            return None;
        }
        let item = self.versions.get(&version)?.get(&stack.id)?;
        let damage = if version == LEGACY_CLUSTER_VERSION {
            match stack.legacy_tag.as_ref().and_then(|tag| tag.get("Damage")) {
                None => 0,
                // The legacy loader may normalize negative damage on tools.
                Some(damage) => i32::try_from(integer(damage)?).ok().filter(|n| *n >= 0)?,
            }
        } else {
            let damage = match modern_damage(stack)? {
                ModernDamage::Effective(damage) => damage,
                ModernDamage::NeedsDefault(damage) => {
                    damage.min(item.default_max_damage.flatten()?)
                }
            };
            i32::try_from(damage).ok()?
        };
        Some(item.protocol_id.wrapping_add(damage))
    }
}

fn modern_damage(stack: &ItemStack) -> Option<ModernDamage> {
    // The verified component-era releases default to zero damage. A positive patch is clamped
    // against the stack's effective max damage, including component removal.
    let damage = match stack.component("minecraft:damage") {
        Some(value) => u32::try_from(integer(value)?).ok()?,
        None => 0,
    };
    if damage == 0 || stack.has_component("!minecraft:max_damage") {
        return Some(ModernDamage::Effective(0));
    }
    if let Some(value) = stack.component("minecraft:max_damage") {
        let max_damage = u32::try_from(integer(value)?).ok()?;
        Some(ModernDamage::Effective(damage.min(max_damage)))
    } else {
        Some(ModernDamage::NeedsDefault(damage))
    }
}

fn read_default_max_damage(source: &AssetSource, layer: usize, id: &str) -> Option<u32> {
    let (namespace, path) = id.split_once(':')?;
    let path = format!("reports/{namespace}/components/item/{path}.json");
    let bytes = source.read_report_in_layer(layer, &path).ok()??;
    let report: ComponentReport = serde_json::from_slice(&bytes).ok()?;
    Some(report.components.max_damage)
}
