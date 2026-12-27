use std::sync::Arc;

use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

use crate::{EntityType, EntityVariant};

pub(crate) fn select_variant(
    entity_type: &EntityType,
    entity: &Entity,
    data_version: i32,
) -> Option<Arc<EntityVariant>> {
    let (default_max, wither) = match entity.id.as_str() {
        "minecraft:wither" => (300.0, true),
        "minecraft:iron_golem" => (100.0, false),
        _ => return None,
    };
    let max = AttributeFormat::new(data_version)
        .max_health(&entity.data)
        .unwrap_or(default_max);
    // Older LivingEntity loads Health only if the numeric tag exists, leaving the
    // constructor's original health. From 1.21.5 its fallback is the loaded maximum.
    let variant = match number(entity.data.get("Health")) {
        Some(value) => health_variant((value as f32).clamp(0.0, max), max, wither),
        None if data_version < 4325 => health_variant(default_max, max, wither),
        None => "default",
    };
    entity_type
        .variants
        .iter()
        .find(|candidate| candidate.id == variant)
        .cloned()
}

fn health_variant(health: f32, max: f32, wither: bool) -> &'static str {
    if wither {
        return if health <= max / 2.0 {
            "powered"
        } else {
            "default"
        };
    }
    let fraction = health / max;
    if fraction < 0.25 {
        "crackiness_high"
    } else if fraction < 0.5 {
        "crackiness_medium"
    } else if fraction < 0.75 {
        "crackiness_low"
    } else {
        "default"
    }
}

pub(crate) fn consumed_paths(entity: &Entity, data_version: i32) -> &[&'static str] {
    match entity.id.as_str() {
        "minecraft:wither" | "minecraft:iron_golem" if data_version < 3953 => &["Attributes"],
        "minecraft:wither" | "minecraft:iron_golem" => &["attributes"],
        _ => &[],
    }
}

struct AttributeFormat {
    list: &'static str,
    id: &'static str,
    max_health_id: &'static str,
    base: &'static str,
    modifiers: &'static str,
    packed: bool,
}

impl AttributeFormat {
    fn new(data_version: i32) -> Self {
        if data_version < 3953 {
            return Self {
                list: "Attributes",
                id: "Name",
                max_health_id: "generic.max_health",
                base: "Base",
                modifiers: "Modifiers",
                packed: false,
            };
        }
        Self {
            list: "attributes",
            id: "id",
            max_health_id: if data_version < 4080 {
                "generic.max_health"
            } else {
                "max_health"
            },
            base: "base",
            modifiers: "modifiers",
            packed: data_version >= 4786,
        }
    }

    fn max_health(&self, data: &NbtCompound) -> Option<f32> {
        compounds(data.get(self.list)).rev().find_map(|entry| {
            let NbtValue::String(id) = entry.get(self.id)? else {
                return None;
            };
            if id.strip_prefix("minecraft:").unwrap_or(id) != self.max_health_id {
                return None;
            }
            let raw_base = entry.get(self.base);
            let base = match number(raw_base) {
                Some(base) => base,
                // Packed's optional base defaults to zero only when omitted.
                None if self.packed && raw_base.is_some() => return None,
                None => 0.0,
            };
            let modifiers = compounds(entry.get(self.modifiers));
            let value = self.apply_modifiers(base, modifiers);
            // The registered RangedAttribute sanitizes the effective double,
            // then LivingEntity.getMaxHealth converts it to a float.
            Some(if value.is_nan() {
                1.0
            } else {
                value.clamp(1.0, 1024.0) as f32
            })
        })
    }

    fn apply_modifiers<'a>(
        &self,
        base: f64,
        modifiers: impl Iterator<Item = &'a NbtCompound>,
    ) -> f64 {
        let mut operations = [Vec::new(), Vec::new(), Vec::new()];
        for modifier in modifiers {
            let Some((id, operation, amount)) = modifier_value(modifier, self.list == "Attributes")
            else {
                continue;
            };
            let operation = &mut operations[operation];
            if let Some((_, current)) = operation.iter_mut().find(|(other, _)| *other == id) {
                *current = amount;
            } else {
                operation.push((id, amount));
            }
        }
        let [additions, multiplied_base, multiplied_total] = operations;
        let added = additions
            .into_iter()
            .fold(base, |value, (_, amount)| value + amount);
        let multiplied = multiplied_base
            .into_iter()
            .fold(added, |value, (_, amount)| value + added * amount);
        multiplied_total
            .into_iter()
            .fold(multiplied, |value, (_, amount)| value * (1.0 + amount))
    }
}

#[derive(PartialEq)]
enum ModifierId<'a> {
    Uuid(&'a [i32]),
    Resource(&'a str, &'a str),
}

fn modifier_value(modifier: &NbtCompound, legacy: bool) -> Option<(ModifierId<'_>, usize, f64)> {
    if legacy {
        let NbtValue::IntArray(uuid) = modifier.get("UUID")? else {
            return None;
        };
        if uuid.len() != 4 {
            return None;
        }
        let operation = match number(modifier.get("Operation")).unwrap_or(0.0) as i32 {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => return None,
        };
        let amount = number(modifier.get("Amount")).unwrap_or(0.0);
        return Some((ModifierId::Uuid(uuid), operation, amount));
    }
    let NbtValue::String(id) = modifier.get("id")? else {
        return None;
    };
    let NbtValue::String(operation) = modifier.get("operation")? else {
        return None;
    };
    let operation = match operation.as_str() {
        "add_value" => 0,
        "add_multiplied_base" => 1,
        "add_multiplied_total" => 2,
        _ => return None,
    };
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    Some((
        ModifierId::Resource(namespace, path),
        operation,
        number(modifier.get("amount"))?,
    ))
}

fn compounds(value: Option<&NbtValue>) -> impl DoubleEndedIterator<Item = &NbtCompound> {
    let entries = match value {
        Some(NbtValue::List(list)) => list.values.as_slice(),
        _ => &[],
    };
    entries.iter().filter_map(|entry| match entry {
        NbtValue::Compound(entry) => Some(entry),
        _ => None,
    })
}

fn number(value: Option<&NbtValue>) -> Option<f64> {
    Some(match value? {
        NbtValue::Byte(value) => f64::from(*value),
        NbtValue::Short(value) => f64::from(*value),
        NbtValue::Int(value) => f64::from(*value),
        NbtValue::Long(value) => *value as f64,
        NbtValue::Float(value) => f64::from(*value),
        NbtValue::Double(value) => *value,
        _ => return None,
    })
}
