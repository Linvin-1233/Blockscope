use super::{
    SADDLE_PARTS, append_layer, dye_color, dye_color_with_path, fixed_color, item_id, layer,
    materialize_overlays, record_stack_paths, stack_at,
};
use crate::{EntityVariant, ModelFamily, ModelPart, PartsVariant, ResolvedPose, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::collections::BTreeSet;
use std::sync::Arc;

const SEPARATE_FOAL_LAYERS: i32 = 4080;
const BAKED_SPECIES_SCALE: i32 = 4189;
const SEPARATE_SADDLE_ATLAS: i32 = 4325;

fn audited_species(entity: &Entity, version: i32) -> Option<&'static str> {
    if !matches!(
        version,
        3578 | 3698
            | 3700
            | 3837
            | 3839
            | 3953
            | 3955
            | 4080
            | 4082
            | 4189
            | 4325
            | 4435
            | 4438
            | 4440
            | 4554
            | 4556
    ) {
        return None;
    }
    match entity.id.as_str() {
        "minecraft:donkey" => Some("donkey"),
        "minecraft:mule" => Some("mule"),
        "minecraft:horse" => Some("horse"),
        "minecraft:skeleton_horse" => Some("skeleton_horse"),
        "minecraft:zombie_horse" => Some("zombie_horse"),
        _ => None,
    }
}

/// Exact saved values used by the cross-version equine renderer. `Passengers`
/// represents reading list length; its descendants are never consumed by this.
pub(super) fn consumed_paths(entity: &Entity, version: i32) -> Option<BTreeSet<String>> {
    let species = audited_species(entity, version)?;
    let mut paths = BTreeSet::new();
    let saddle_key = saddle_key(version);
    let saddle = saddle_stack(entity, saddle_key);
    if let Some(stack) = saddle {
        record_stack_paths(&mut paths, saddle_key, stack);
    }
    if (version < SEPARATE_SADDLE_ATLAS || saddle.is_some())
        && matches!(entity.data.get("Passengers"), Some(NbtValue::List(_)))
    {
        paths.insert("Passengers".into());
    }
    if species == "horse" {
        let armor_key = armor_key(version);
        if let Some((stack, material)) = armor_stack(entity, armor_key, version) {
            record_stack_paths(&mut paths, armor_key, stack);
            if material == "leather"
                && let Some((_, path)) = dye_color_with_path(stack)
            {
                paths.insert(format!("{armor_key}.{path}"));
            }
        }
    }
    saved_scale(entity, version, Some(&mut paths));
    Some(paths)
}

pub(super) fn apply(
    entity: &Entity,
    version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
) -> bool {
    let Some(species) = audited_species(entity, version) else {
        return false;
    };
    let age = if variant.id == "baby" { "_baby" } else { "" };
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return false;
    };

    let legacy_saddle = version < SEPARATE_SADDLE_ATLAS;
    let source = if legacy_saddle {
        let shape = match species {
            "mule" if version < BAKED_SPECIES_SCALE => "donkey",
            "skeleton_horse" | "zombie_horse" => "horse",
            _ => species,
        };
        let release = if shape == "horse" && species != "horse" && version >= BAKED_SPECIES_SCALE {
            // The undead horses retain the unscaled HorseModel layer in 1.21.4.
            SEPARATE_FOAL_LAYERS
        } else {
            version
        };
        layer(&coat_atlas_layer(shape, age, release))
    } else {
        // The audited 1.21.5–1.21.11 baked geometries are equal. All still use
        // the same adult coat and markings atlases for their foal layers.
        layer(&format!("{species}{age}_1_21_11"))
    };
    {
        let family = Arc::make_mut(family);
        family.parts.clone_from(&source.parts);
        family.texture_size = source.texture_size;
        family.texture_sizes.clone_from(&source.texture_sizes);
        family.translation = source.translation;
        family.source_version.clone_from(&source.source_version);
        family.notes.clone_from(&source.notes);
    }
    let species_scale = if version < BAKED_SPECIES_SCALE {
        match species {
            "horse" => 1.1,
            "donkey" => 0.87,
            "mule" => 0.92,
            _ => 1.0,
        }
    } else {
        1.0
    };
    pose.scale = species_scale * saved_scale(entity, version, None).unwrap_or(1.0);
    parts.scale = pose.scale;

    let saddled = saddle_stack(entity, saddle_key(version)).is_some();
    if legacy_saddle {
        if !saddled {
            pose.hidden_parts
                .extend(SADDLE_PARTS.iter().map(|name| (*name).into()));
        }
        if !matches!(entity.data.get("Passengers"), Some(NbtValue::List(list)) if !list.values.is_empty())
        {
            pose.hidden_parts
                .extend(["left_saddle_line".into(), "right_saddle_line".into()]);
        }
    }

    if species == "horse" {
        apply_armor(entity, version, age, family, parts, pose);
    }
    if !legacy_saddle && saddled {
        materialize_overlays(family, parts);
        append_layer(
            family,
            parts,
            pose,
            &format!("{species}{age}_saddle_1_21_11"),
            "saddle",
            format!("entity/equipment/{species}_saddle/saddle"),
            None,
            entity,
        );
    }

    true
}

fn coat_atlas_layer(shape: &str, age: &str, version: i32) -> String {
    let release = if version < SEPARATE_FOAL_LAYERS {
        "1_20"
    } else if version < BAKED_SPECIES_SCALE {
        "1_21_2"
    } else {
        "1_21_4"
    };
    format!("{shape}{age}_{release}_equine")
}

fn saddle_key(version: i32) -> &'static str {
    if version < SEPARATE_SADDLE_ATLAS {
        "SaddleItem"
    } else {
        "equipment.saddle"
    }
}

fn saddle_stack<'a>(entity: &'a Entity, key: &str) -> Option<&'a NbtCompound> {
    stack_at(entity, key).filter(|stack| item_id(stack) == Some("saddle"))
}

fn armor_key(version: i32) -> &'static str {
    if version >= SEPARATE_SADDLE_ATLAS {
        "equipment.body"
    } else if version >= 3837 {
        "body_armor_item"
    } else {
        "ArmorItem"
    }
}

fn armor_stack<'a>(
    entity: &'a Entity,
    key: &str,
    version: i32,
) -> Option<(&'a NbtCompound, &'static str)> {
    let stack = stack_at(entity, key)?;
    let material = match item_id(stack) {
        Some("leather_horse_armor") => "leather",
        Some("iron_horse_armor") => "iron",
        Some("golden_horse_armor") => "gold",
        Some("diamond_horse_armor") => "diamond",
        Some("copper_horse_armor") if version >= 4554 => "copper",
        _ => return None,
    };
    Some((stack, material))
}

fn apply_armor(
    entity: &Entity,
    version: i32,
    age: &str,
    family: &mut Arc<ModelFamily>,
    parts: &mut PartsVariant,
    pose: &mut ResolvedPose,
) {
    let Some((stack, material)) = armor_stack(entity, armor_key(version), version) else {
        return;
    };
    let texture = if version < SEPARATE_FOAL_LAYERS {
        format!("entity/horse/armor/horse_armor_{material}")
    } else {
        format!("entity/equipment/horse_body/{material}")
    };
    let source = if version < SEPARATE_SADDLE_ATLAS {
        coat_atlas_layer("horse_armor", age, version)
    } else {
        format!("horse{age}_armor_1_21_11")
    };
    materialize_overlays(family, parts);
    // The historical leather equipment asset has one dyed horse-body pass.
    let tint = (material == "leather").then(|| fixed_color(dye_color(stack).unwrap_or(0xa06540)));
    let first_armor_part = family.parts.len();
    append_layer(family, parts, pose, &source, "armor", texture, tint, entity);
    lift_armor_torso(&mut Arc::make_mut(family).parts[first_armor_part..]);
}

fn lift_armor_torso(parts: &mut [ModelPart]) {
    for part in parts {
        if part.name == "animal_armor_body" {
            // The baked coat and armor both inflate the torso by 0.05.
            // Lift only the armor torso so the later pass survives strict depth.
            for cube in &mut part.boxes {
                cube.inflate += 0.001;
            }
            return;
        }
        lift_armor_torso(&mut part.children);
    }
}

fn saved_scale(
    entity: &Entity,
    version: i32,
    mut paths: Option<&mut BTreeSet<String>>,
) -> Option<f32> {
    let (attributes, id, scale, base, modifiers, amount, operation) = match version {
        ..3837 => return None,
        3837..3953 => (
            "Attributes",
            "Name",
            "generic.scale",
            "Base",
            "Modifiers",
            "Amount",
            "Operation",
        ),
        _ => (
            "attributes",
            "id",
            if version < SEPARATE_FOAL_LAYERS {
                "generic.scale"
            } else {
                "scale"
            },
            "base",
            "modifiers",
            "amount",
            "operation",
        ),
    };
    let NbtValue::List(entries) = entity.data.get(attributes)? else {
        return None;
    };
    let (index, attribute) = entries
        .values
        .iter()
        .enumerate()
        .find_map(|(index, entry)| {
            let NbtValue::Compound(entry) = entry else {
                return None;
            };
            let NbtValue::String(name) = entry.get(id)? else {
                return None;
            };
            (name.strip_prefix("minecraft:").unwrap_or(name) == scale).then_some((index, entry))
        })?;
    let Some(NbtValue::Double(base_value)) = attribute.get(base) else {
        return None;
    };
    let prefix = paths.as_mut().map(|paths| {
        let prefix = format!("{attributes}[{index}]");
        paths.insert(format!("{prefix}.{id}"));
        paths.insert(format!("{prefix}.{base}"));
        prefix
    });
    let mut added = *base_value;
    let mut multiplied_base = 0.0;
    let mut multiplied_total = 1.0;
    if let Some(NbtValue::List(entries)) = attribute.get(modifiers) {
        for (index, modifier) in entries.values.iter().enumerate() {
            let NbtValue::Compound(modifier) = modifier else {
                continue;
            };
            let (Some(NbtValue::Double(value)), Some(operator)) =
                (modifier.get(amount), modifier.get(operation))
            else {
                continue;
            };
            match operator {
                NbtValue::Int(0) => added += value,
                NbtValue::Int(1) => multiplied_base += value,
                NbtValue::Int(2) => multiplied_total *= 1.0 + value,
                NbtValue::String(operator) => match operator.as_str() {
                    "add_value" => added += value,
                    "add_multiplied_base" => multiplied_base += value,
                    "add_multiplied_total" => multiplied_total *= 1.0 + value,
                    _ => continue,
                },
                _ => continue,
            }
            if let (Some(paths), Some(prefix)) = (&mut paths, &prefix) {
                let prefix = format!("{prefix}.{modifiers}[{index}]");
                paths.insert(format!("{prefix}.{amount}"));
                paths.insert(format!("{prefix}.{operation}"));
            }
        }
    }
    // Multiplied-base modifiers use the base after additive modifiers.
    let scale = (added + added * multiplied_base) * multiplied_total;
    Some(if scale.is_nan() {
        0.0625
    } else {
        scale.clamp(0.0625, 16.0)
    } as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_nbt::{NbtList, NbtTagType};

    fn compound(fields: impl IntoIterator<Item = (&'static str, NbtValue)>) -> NbtCompound {
        NbtCompound {
            entries: fields.into_iter().map(|(k, v)| (k.into(), v)).collect(),
        }
    }

    fn stack(item: &str, count: i32) -> NbtValue {
        NbtValue::Compound(compound([
            ("id", NbtValue::String(item.into())),
            ("count", NbtValue::Int(count)),
        ]))
    }

    fn list(values: Vec<NbtValue>) -> NbtValue {
        NbtValue::List(NbtList {
            element_type: NbtTagType::Compound,
            values,
        })
    }

    fn mount(species: &str, data: NbtCompound) -> Entity {
        Entity {
            id: format!("minecraft:{species}"),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data,
        }
    }

    #[test]
    fn audit_paths_follow_saved_slots_and_leave_other_equipment_unchecked() {
        let data = compound([
            ("SaddleItem", stack("minecraft:saddle", 1)),
            ("ArmorItem", stack("minecraft:iron_horse_armor", 1)),
            ("body_armor_item", stack("minecraft:iron_horse_armor", 1)),
            ("Passengers", list(vec![])),
            (
                "equipment",
                NbtValue::Compound(compound([
                    ("saddle", stack("minecraft:saddle", 1)),
                    ("body", stack("minecraft:iron_horse_armor", 1)),
                    ("mainhand", stack("minecraft:stick", 1)),
                ])),
            ),
        ]);
        let horse = mount("horse", data.clone());
        for (version, saddle, armor) in [
            (3578, "SaddleItem", "ArmorItem"),
            (3837, "SaddleItem", "body_armor_item"),
            (4325, "equipment.saddle", "equipment.body"),
        ] {
            let paths = consumed_paths(&horse, version).unwrap();
            let expected = BTreeSet::from([
                format!("{saddle}.id"),
                format!("{saddle}.count"),
                format!("{armor}.id"),
                format!("{armor}.count"),
                "Passengers".into(),
            ]);
            assert_eq!(paths, expected, "{version}");
        }
        for species in ["donkey", "mule", "skeleton_horse", "zombie_horse"] {
            assert_eq!(
                consumed_paths(&mount(species, data.clone()), 4556).unwrap(),
                BTreeSet::from([
                    "equipment.saddle.id".into(),
                    "equipment.saddle.count".into(),
                    "Passengers".into()
                ]),
            );
        }
        assert!(consumed_paths(&horse, 4555).is_none());
        assert!(consumed_paths(&mount("camel", data), 4556).is_none());
    }

    #[test]
    fn audit_reports_only_valid_scale_operands_and_supported_stacks() {
        let attribute = |id: &str, base, operation: &str| {
            NbtValue::Compound(compound([
                ("id", NbtValue::String(id.into())),
                ("base", base),
                (
                    "modifiers",
                    list(vec![NbtValue::Compound(compound([
                        ("amount", NbtValue::Double(0.25)),
                        ("operation", NbtValue::String(operation.into())),
                    ]))]),
                ),
            ]))
        };
        let horse = mount(
            "horse",
            compound([
                (
                    "equipment",
                    NbtValue::Compound(compound([
                        ("saddle", stack("minecraft:saddle", 0)),
                        ("body", stack("minecraft:copper_horse_armor", 1)),
                    ])),
                ),
                ("Passengers", list(vec![])),
                (
                    "attributes",
                    list(vec![
                        attribute(
                            "minecraft:generic.scale",
                            NbtValue::Double(2.0),
                            "add_value",
                        ),
                        attribute("minecraft:scale", NbtValue::Double(1.5), "unknown"),
                    ]),
                ),
            ]),
        );
        assert_eq!(
            consumed_paths(&horse, 4325).unwrap(),
            BTreeSet::from(["attributes[1].id".into(), "attributes[1].base".into()]),
        );
        let malformed = mount(
            "donkey",
            compound([
                ("Passengers", NbtValue::Int(1)),
                (
                    "attributes",
                    list(vec![attribute(
                        "minecraft:scale",
                        NbtValue::Int(2),
                        "add_value",
                    )]),
                ),
                ("equipment", NbtValue::String("saddle".into())),
            ]),
        );
        assert!(consumed_paths(&malformed, 4556).unwrap().is_empty());
    }
}
