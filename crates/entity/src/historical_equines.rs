use super::{
    SADDLE_PARTS, append_layer, dye_color, fixed_color, item_id, layer, materialize_overlays,
    stack_at,
};
use crate::{EntityVariant, ModelFamily, PartsVariant, ResolvedPose, VariantModel};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::sync::Arc;

const SEPARATE_FOAL_LAYERS: i32 = 4080;
const BAKED_SPECIES_SCALE: i32 = 4189;
const SEPARATE_SADDLE_ATLAS: i32 = 4325;

pub(super) fn apply(
    entity: &Entity,
    version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
) -> bool {
    let species = match entity.id.as_str() {
        "minecraft:donkey" => "donkey",
        "minecraft:mule" => "mule",
        "minecraft:horse" => "horse",
        "minecraft:skeleton_horse" => "skeleton_horse",
        "minecraft:zombie_horse" => "zombie_horse",
        _ => return false,
    };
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
        return false;
    }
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
    pose.scale = species_scale * saved_scale(entity, version).unwrap_or(1.0);
    parts.scale = pose.scale;

    let saddle_key = if legacy_saddle {
        "SaddleItem"
    } else {
        "equipment.saddle"
    };
    let saddled =
        stack_at(entity, saddle_key).is_some_and(|stack| item_id(stack) == Some("saddle"));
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

fn apply_armor(
    entity: &Entity,
    version: i32,
    age: &str,
    family: &mut Arc<ModelFamily>,
    parts: &mut PartsVariant,
    pose: &mut ResolvedPose,
) {
    let key = if version >= SEPARATE_SADDLE_ATLAS {
        "equipment.body"
    } else if version >= 3837 {
        "body_armor_item"
    } else {
        "ArmorItem"
    };
    let Some(stack) = stack_at(entity, key) else {
        return;
    };
    let material = match item_id(stack) {
        Some("leather_horse_armor") => "leather",
        Some("iron_horse_armor") => "iron",
        Some("golden_horse_armor") => "gold",
        Some("diamond_horse_armor") => "diamond",
        Some("copper_horse_armor") if version >= 4554 => "copper",
        _ => return,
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
    append_layer(family, parts, pose, &source, "armor", texture, tint, entity);
}

fn saved_scale(entity: &Entity, version: i32) -> Option<f32> {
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
    let NbtValue::List(attributes) = entity.data.get(attributes)? else {
        return None;
    };
    let attribute = attributes.values.iter().find_map(|entry| {
        let NbtValue::Compound(entry) = entry else {
            return None;
        };
        let NbtValue::String(name) = entry.get(id)? else {
            return None;
        };
        (name.strip_prefix("minecraft:").unwrap_or(name) == scale).then_some(entry)
    })?;
    let Some(NbtValue::Double(base)) = attribute.get(base) else {
        return None;
    };
    let mut added = *base;
    let mut multiplied_base = 0.0;
    let mut multiplied_total = 1.0;
    if let Some(NbtValue::List(modifiers)) = attribute.get(modifiers) {
        for modifier in &modifiers.values {
            let NbtValue::Compound(modifier) = modifier else {
                continue;
            };
            let (Some(NbtValue::Double(amount)), Some(operation)) =
                (modifier.get(amount), modifier.get(operation))
            else {
                continue;
            };
            match operation {
                NbtValue::Int(0) => added += amount,
                NbtValue::Int(1) => multiplied_base += amount,
                NbtValue::Int(2) => multiplied_total *= 1.0 + amount,
                NbtValue::String(operation) => match operation.as_str() {
                    "add_value" => added += amount,
                    "add_multiplied_base" => multiplied_base += amount,
                    "add_multiplied_total" => multiplied_total *= 1.0 + amount,
                    _ => {}
                },
                _ => {}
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
