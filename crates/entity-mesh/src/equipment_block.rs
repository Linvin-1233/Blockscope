use crate::{Transform, attachment::AttachmentOutput, block::quads_for_state, quad::EntityQuad};
use blockscope_material::MaterialSnapshot;
use blockscope_nbt::NbtValue;
use blockscope_scene::{BlockStateKey, Entity};
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[path = "sulfur_worn_head.rs"]
mod sulfur_worn_head;
use sulfur_worn_head::{WornHead, WornHeadIssues};

const BLOCK_ITEMS: &str = include_str!("equipment_block_items.tsv");
const MODERN_ANTENNA: i32 = 4786;
const STRICT_STACK_COUNT: i32 = 4903;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Decoration {
    Ordinary,
    FlowerBed,
    Upright,
    Skull,
    Statue,
}

struct RegistryEntry {
    since: i32,
    block: &'static str,
    decoration: Decoration,
    properties: Vec<&'static str>,
}

fn registry() -> &'static BTreeMap<&'static str, Vec<RegistryEntry>> {
    static REGISTRY: OnceLock<BTreeMap<&str, Vec<RegistryEntry>>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut registry = BTreeMap::<_, Vec<_>>::new();
        for line in BLOCK_ITEMS.lines().filter(|line| !line.starts_with('#')) {
            let mut columns = line.split('\t');
            let since = columns.next().unwrap().parse().unwrap();
            let decoration = match columns.next().unwrap() {
                "ordinary" => Decoration::Ordinary,
                "flower_bed" => Decoration::FlowerBed,
                "upright" => Decoration::Upright,
                "skull" => Decoration::Skull,
                "statue" => Decoration::Statue,
                _ => unreachable!("invalid block-item registry decoration"),
            };
            let items = columns.next().unwrap();
            let properties = columns.collect::<Vec<_>>();
            for item in items.split(',') {
                let (item, block) = item.split_once('=').unwrap_or((item, item));
                registry.entry(item).or_default().push(RegistryEntry {
                    since,
                    block,
                    decoration,
                    properties: properties.clone(),
                });
            }
        }
        registry
    })
}

enum Placement {
    Antenna {
        decoration: Decoration,
        modern: bool,
    },
    SulfurCube {
        baby: bool,
        invisible: bool,
    },
}

pub(crate) enum BlockEquipment {
    Block(EquippedBlock),
    SulfurWornHead(WornHead),
}

pub(crate) struct EquippedBlock {
    state: BlockStateKey,
    placement: Placement,
}

fn slot(entity: &Entity, version: i32) -> Option<&'static str> {
    match (entity.id.as_str(), version) {
        ("minecraft:copper_golem", 4554..=5023) => Some("saddle"),
        ("minecraft:sulfur_cube", 4903..=5023) => Some("body"),
        _ => None,
    }
}

pub(crate) fn equipped_block(entity: &Entity, version: i32) -> Option<BlockEquipment> {
    read_block_equipment(entity, version, slot(entity, version)?, |_| {})
}

#[cfg(feature = "fixture-audit")]
pub fn audit_block_equipment_reads(
    entity: &Entity,
    version: i32,
) -> Option<std::collections::BTreeSet<String>> {
    let mut paths = std::collections::BTreeSet::new();
    read_block_equipment(entity, version, slot(entity, version)?, |path| {
        paths.insert(path.join("."));
    });
    Some(paths)
}

fn read_block_equipment(
    entity: &Entity,
    version: i32,
    slot: &str,
    mut read: impl FnMut(&[&str]),
) -> Option<BlockEquipment> {
    read(&["equipment"]);
    let NbtValue::Compound(equipment) = entity.data.get("equipment")? else {
        return None;
    };
    read(&["equipment", slot]);
    let NbtValue::Compound(stack) = equipment.get(slot)? else {
        return None;
    };
    read(&["equipment", slot, "id"]);
    let NbtValue::String(id) = stack.get("id")? else {
        return None;
    };
    read(&["equipment", slot, "count"]);
    // The earlier field codec uses orElse(1), including on errors. Since 26.2
    // only a missing field defaults to one; an explicit invalid count fails.
    if version >= STRICT_STACK_COUNT
        && stack
            .get("count")
            .is_some_and(|count| stack_count(count).is_none_or(|n| !(1..=99).contains(&n)))
    {
        return None;
    }
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    let definition = registry()
        .get(id)?
        .iter()
        .rev()
        .find(|entry| entry.since <= version)?;
    // In 26.3 these use the separate worn-head renderer, not the inner block model.
    if slot == "body" && version >= 5023 && definition.decoration == Decoration::Skull {
        let offline_profile = if id == "player_head" {
            read(&["equipment", slot, "components"]);
            if let Some(NbtValue::Compound(components)) = stack.get("components") {
                read(&["equipment", slot, "components", "minecraft:profile"]);
                components.get("minecraft:profile").is_some()
            } else {
                false
            }
        } else {
            false
        };
        return Some(BlockEquipment::SulfurWornHead(WornHead {
            state: BlockStateKey::simple(format!("minecraft:{}", definition.block)),
            baby: sulfur_baby(entity),
            invisible: sulfur_invisible(entity),
            offline_profile,
        }));
    }
    read(&["equipment", slot, "components"]);
    let component = match stack.get("components") {
        Some(NbtValue::Compound(components)) => {
            read(&["equipment", slot, "components", "minecraft:block_state"]);
            match components.get("minecraft:block_state") {
                Some(NbtValue::Compound(state)) => Some(state),
                _ => None,
            }
        }
        _ => None,
    };
    let properties = definition
        .properties
        .iter()
        .map(|property| {
            let (key, spec) = property.split_once('=').unwrap();
            let (default, values) = spec.split_once(':').unwrap();
            let saved = component.and_then(|state| {
                read(&[
                    "equipment",
                    slot,
                    "components",
                    "minecraft:block_state",
                    key,
                ]);
                state.get(key)
            });
            let value = match saved {
                Some(NbtValue::String(value)) if values.split(',').any(|v| v == value) => value,
                _ => default,
            };
            (key.to_owned(), value.to_owned())
        })
        .collect();
    let placement = if slot == "saddle" {
        Placement::Antenna {
            decoration: definition.decoration,
            modern: version >= MODERN_ANTENNA,
        }
    } else {
        Placement::SulfurCube {
            baby: sulfur_baby(entity),
            invisible: sulfur_invisible(entity),
        }
    };
    Some(BlockEquipment::Block(EquippedBlock {
        state: BlockStateKey::new(format!("minecraft:{}", definition.block), properties),
        placement,
    }))
}

fn sulfur_baby(entity: &Entity) -> bool {
    entity
        .data
        .get("Age")
        .and_then(integer)
        .is_some_and(|age| age < 0)
}

fn sulfur_invisible(entity: &Entity) -> bool {
    matches!(entity.data.get("Invisible"), Some(NbtValue::Byte(flag)) if *flag != 0)
}

fn stack_count(value: &NbtValue) -> Option<i32> {
    // Codec.INT uses Number.intValue(), including for other numeric NBT tags.
    match value {
        NbtValue::Float(value) => Some(*value as i32),
        NbtValue::Double(value) => Some(*value as i32),
        _ => integer(value).map(|n| n as i32),
    }
}

fn integer(value: &NbtValue) -> Option<i64> {
    match value {
        NbtValue::Byte(value) => Some(i64::from(*value)),
        NbtValue::Short(value) => Some(i64::from(*value)),
        NbtValue::Int(value) => Some(i64::from(*value)),
        NbtValue::Long(value) => Some(*value),
        _ => None,
    }
}

impl BlockEquipment {
    pub(crate) fn state(&self) -> &BlockStateKey {
        match self {
            Self::Block(block) => &block.state,
            Self::SulfurWornHead(head) => &head.state,
        }
    }

    pub(crate) fn hides_sulfur_inner(&self, materials: Option<&MaterialSnapshot>) -> bool {
        use blockscope_mesh::BlockCatalog;

        let Self::Block(block) = self else {
            return true;
        };
        matches!(block.placement, Placement::SulfurCube { .. })
            && materials.is_some_and(|materials| {
                materials.contains(&block.state)
                    && !materials.resolve(&block.state).model.quads.is_empty()
            })
    }

    pub(crate) fn append(
        &self,
        materials: Option<&MaterialSnapshot>,
        root: Transform,
        head: Option<Transform>,
        output: &mut AttachmentOutput,
    ) -> WornHeadIssues {
        match self {
            Self::Block(block) => {
                let (quads, present) = block.quads(materials, root, head);
                output.missing_block |= !present;
                output.attachments += u64::from(!quads.is_empty());
                output.quads.extend(quads);
                WornHeadIssues::default()
            }
            Self::SulfurWornHead(head) => head.append(materials, root, output),
        }
    }
}

impl EquippedBlock {
    fn quads(
        &self,
        materials: Option<&MaterialSnapshot>,
        root: Transform,
        head: Option<Transform>,
    ) -> (Vec<EntityQuad>, bool) {
        let (placement, anchor) = match self.placement {
            Placement::Antenna { decoration, modern } => {
                let Some(head) = head else {
                    return (Vec::new(), false);
                };
                (antenna_transform(decoration, modern), head)
            }
            Placement::SulfurCube { baby, invisible } => (sulfur_transform(baby, invisible), root),
        };
        // A part transform accepts model pixels; block-model quads use block units.
        let transform = placement.then(Transform::scale([16.0; 3])).then(anchor);
        quads_for_state(&self.state, materials, transform, false)
    }
}

fn antenna_transform(decoration: Decoration, modern: bool) -> Transform {
    // Since 26.1, the 1.75-block lift and a Z half-turn around the unit cube's
    // centre leave the block upright. The old ordinary path reaches the
    // same result using a 2.25-block lift and a translated Z half-turn.
    match (decoration, modern) {
        // The modern block display context centres the flower model by adding
        // a quarter block in X/Z before applying the antenna matrix.
        (Decoration::FlowerBed, _) => Transform::translation([-0.25, 0.75, -0.25]),
        (_, true) | (Decoration::Ordinary, false) => Transform::translation([-0.5, 0.75, -0.5]),
        (Decoration::Upright | Decoration::Skull, false) => {
            Transform::translation([-0.5, 0.75, -0.5]).then(Transform::rotation_y(180.0))
        }
        (Decoration::Statue, false) => Transform::translation([-0.5, 0.0, -0.5])
            .then(Transform::rotation_y(180.0))
            .then(Transform::rotation_z(180.0))
            .then(Transform::translation([0.0, 2.25, 0.0])),
    }
}

fn sulfur_transform(baby: bool, invisible: bool) -> Transform {
    // The shell family already accounts for the renderer's age-dependent body
    // scale. The inner layer scales its own model by another 0.5 for babies.
    let layer_scale = if baby { 0.5 } else { 1.0 };
    let shell_shift = if baby { 1.24 } else { 0.98 };
    let sink = if invisible { 0.0 } else { 1.0 / 16.0 };
    let height = 1.501 - shell_shift + sink - 0.518 * layer_scale;
    Transform::rotation_y(180.0)
        .then(Transform::translation([0.5, 0.0, 0.5]))
        .then(Transform::scale([layer_scale; 3]))
        .then(Transform::translation([0.0, height, 0.0]))
}

#[cfg(test)]
mod tests {
    use super::{Decoration, antenna_transform};

    #[test]
    fn antenna_layer_uses_legacy_decoration_or_modern_unit_cube_basis() {
        let input = [0.25, 0.125, 0.75];
        for (decoration, modern, expected) in [
            (Decoration::Ordinary, false, [-0.25, 0.875, 0.25]),
            (Decoration::FlowerBed, false, [0.0, 0.875, 0.5]),
            (Decoration::Upright, false, [0.25, 0.875, -0.25]),
            (Decoration::Statue, false, [-0.25, 2.125, -0.25]),
            (Decoration::FlowerBed, true, [0.0, 0.875, 0.5]),
            (Decoration::Statue, true, [-0.25, 0.875, 0.25]),
        ] {
            let actual = antenna_transform(decoration, modern).apply_point(input);
            for (actual, expected) in actual.into_iter().zip(expected) {
                assert!((actual - expected).abs() < 1e-9, "{decoration:?} {modern}");
            }
        }
    }
}
