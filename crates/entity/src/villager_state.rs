//! Saved age, clothing, and model transforms for villagers.

use crate::{
    EntityVariant, ModelFamily, ModelPart, NbtPath, ResolvedPose, TextureSelector, VariantModel,
};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

const FIRST_HISTORICAL: i32 = 3463; // 1.20
const NEW_BABY_ATLAS: i32 = 4786; // 26.1
const VILLAGER_ROOT_SCALE: i32 = 4080; // 1.21.2: scale moves from renderer to model.
const VILLAGER_BABY_LAYER: i32 = 4189; // 1.21.4: renderer selects a dedicated baby layer.
const NESTED_ZOMBIE_HAT: i32 = 4080; // 1.21.2: the hat moves under the head.

pub(crate) fn apply(
    entity: &Entity,
    data_version: i32,
    variant: &mut Arc<EntityVariant>,
    family: &mut Arc<ModelFamily>,
    pose: &mut ResolvedPose,
) {
    let (species, historical) = match family.id.as_str() {
        "villager_historical" => ("villager", true),
        "zombie_villager_historical" => ("zombie_villager", true),
        "villager_adult" | "villager_baby" => ("villager", false),
        "zombie_villager_adult" | "zombie_villager_baby" => ("zombie_villager", false),
        _ => return,
    };
    let baby = variant.id == "baby";
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    let family = Arc::make_mut(family);
    if historical && species == "villager" {
        // The historical baby layer has the adult proportions at half scale.
        pose.scale *= if baby { 0.46875 } else { 0.9375 };
        if data_version >= VILLAGER_ROOT_SCALE {
            // Compare the vanilla Y-down root translation to the 24-unit foot plane.
            let offset = if baby && data_version >= VILLAGER_BABY_LAYER {
                -0.0085
            } else {
                -0.001 * if baby { 0.5 } else { 1.0 }
            };
            family.translation[1] = offset / 16.0;
        }
    } else if historical && integer(entity.data.get("ConversionTime")).is_some_and(|time| time >= 0)
    {
        // ZombieVillagerRenderer activates the living renderer's cure shake.
        // A saved snapshot has no animation clock, so it uses frame zero.
        pose.yaw += std::f32::consts::PI * 0.4;
    }

    let data = match entity.data.get("VillagerData") {
        Some(NbtValue::Compound(data)) => Some(data),
        _ => None,
    };
    let biome = vanilla_key(data.and_then(|data| data.get("type")))
        .filter(|key| {
            matches!(
                *key,
                "desert" | "jungle" | "savanna" | "snow" | "swamp" | "taiga"
            )
        })
        .unwrap_or("plains");
    let profession = vanilla_key(data.and_then(|data| data.get("profession")));
    // The official .png.mcmeta hat metadata is identical for both professions
    // sprite sets; only the living villager's desert and snow types are FULL.
    let profession = profession.and_then(|name| {
        let hat = match name {
            "farmer" | "fisherman" | "fletcher" | "librarian" | "shepherd" => Hat::Full,
            "butcher" => Hat::Partial,
            "armorer" | "cartographer" | "cleric" | "leatherworker" | "mason" | "nitwit"
            | "toolsmith" | "weaponsmith" => Hat::None,
            _ => return None,
        };
        Some((name, hat))
    });
    let biome_hat_is_full = species == "villager" && matches!(biome, "desert" | "snow");
    let skip_type_head = match profession.map(|(_, hat)| hat) {
        Some(Hat::Full) => true,
        Some(Hat::Partial) => biome_hat_is_full,
        _ => false,
    };

    let type_dir = if baby && !historical { "baby" } else { "type" };
    parts
        .textures
        .push(format!("entity/{species}/{type_dir}/{biome}"));
    let visible_profession = profession.filter(|_| !baby).map(|(name, _)| name);
    if let Some(name) = visible_profession {
        parts
            .textures
            .push(format!("entity/{species}/profession/{name}"));
        if name != "nitwit" {
            let level = integer(data.and_then(|data| data.get("level"))).unwrap_or(1);
            let badge = match level {
                ..=1 => "stone",
                2 => "iron",
                3 => "gold",
                4 => "emerald",
                _ => "diamond",
            };
            parts
                .textures
                .push(format!("entity/{species}/profession_level/{badge}"));
        }
    }

    let drawn_slots = parts.textures.len();
    if !baby {
        // Adult clothing slots keep their indices even when the renderer omits
        // a pass. An unmatched selector makes the reserved slot optional.
        for (slot, source) in [(2, "VillagerData.profession"), (3, "VillagerData.level")] {
            if slot >= drawn_slots {
                parts.textures.push(parts.textures[0].clone());
                parts.texture_selectors.push(TextureSelector {
                    slot,
                    source: NbtPath::parse(source).expect("fixed villager clothing path"),
                    cases: BTreeMap::new(),
                    mask: None,
                    shift: 0,
                    default: None,
                });
            }
        }
    }

    for part in &mut family.parts {
        add_clothing(part, drawn_slots, skip_type_head && part.name == "head");
    }

    if historical && species == "zombie_villager" {
        if data_version < NESTED_ZOMBIE_HAT {
            // The old HumanoidModel copies the head rotation to the separate
            // hat, but renders it with the body scale.
            detach_hat(&mut family.parts);
            let pitch = if matches!(entity.data.get("FallFlying"), Some(NbtValue::Byte(flag)) if *flag != 0)
            {
                45.0
            } else {
                -pose.pitch
            };
            pose.part_rotations.insert("hat".into(), [pitch, 0.0, 0.0]);
        }
        if baby {
            family.parts.iter_mut().for_each(scale_zombie_baby_part);
        }
    }
}

#[derive(Clone, Copy)]
enum Hat {
    None,
    Partial,
    Full,
}

fn add_clothing(part: &mut ModelPart, slots: usize, skip_type: bool) {
    let base_count = part.boxes.len();
    for texture in 1..slots {
        if texture == 1 && skip_type {
            continue;
        }
        for index in 0..base_count {
            let mut overlay = part.boxes[index].clone();
            overlay.texture = texture;
            // Preserve each ordered decal pass on the same face without depth fighting.
            overlay.inflate += 0.01 * texture as f32;
            part.boxes.push(overlay);
        }
    }
    for child in &mut part.children {
        add_clothing(child, slots, skip_type);
    }
}

fn scale_zombie_baby_part(part: &mut ModelPart) {
    let head = part.name == "head";
    let scale = if head { 0.75 } else { 0.5 };
    let [x, y, z] = part.pivot;
    let target = [
        x * scale,
        y * scale - if head { 6.0 } else { 0.0 },
        z * scale,
    ];
    translate_part(part, [target[0] - x, target[1] - y, target[2] - z]);
    part.scale = [scale; 3];
}

fn detach_hat(parts: &mut Vec<ModelPart>) {
    let head = parts
        .iter_mut()
        .find(|part| part.name == "head")
        .expect("villager head");
    let index = head
        .children
        .iter()
        .position(|part| part.name == "hat")
        .expect("villager hat");
    let hat = head.children.remove(index);
    parts.push(hat);
}

fn translate_part(part: &mut ModelPart, delta: [f32; 3]) {
    for (coord, shift) in part.pivot.iter_mut().zip(delta) {
        *coord += shift;
    }
    for model_box in &mut part.boxes {
        for ((min, max), shift) in model_box.from.iter_mut().zip(&mut model_box.to).zip(delta) {
            *min += shift;
            *max += shift;
        }
    }
    for child in &mut part.children {
        translate_part(child, delta);
    }
}

/// Historical zombie villager armor uses the adult atlas even for the baby.
/// Parts include the baby transform so callers must not apply it again.
pub(crate) fn armor_parts(
    entity: &Entity,
    data_version: i32,
    baby: bool,
    slot: &str,
) -> Option<Vec<ModelPart>> {
    if entity.id != "minecraft:zombie_villager"
        || !(FIRST_HISTORICAL..NEW_BABY_ATLAS).contains(&data_version)
    {
        return None;
    }
    static LAYERS: OnceLock<BTreeMap<String, Vec<ModelPart>>> = OnceLock::new();
    let mut parts = LAYERS
        .get_or_init(|| {
            serde_json::from_str(include_str!(
                "../data/models/humanoid/villager_historical_armor.json"
            ))
            .expect("embedded historical zombie villager armor")
        })
        .get(slot)?
        .clone();
    if slot == "head" && data_version < NESTED_ZOMBIE_HAT {
        detach_hat(&mut parts);
    }
    if baby {
        parts.iter_mut().for_each(scale_zombie_baby_part);
    }
    Some(parts)
}

pub(crate) fn consumed_paths(entity: &Entity, data_version: i32) -> &'static [&'static str] {
    match entity.id.as_str() {
        "minecraft:villager" => &["Age", "IsBaby", "VillagerData"],
        "minecraft:zombie_villager" if data_version < NEW_BABY_ATLAS => {
            &["IsBaby", "VillagerData", "ConversionTime"]
        }
        "minecraft:zombie_villager" => &["IsBaby", "VillagerData"],
        _ => &[],
    }
}

fn vanilla_key(value: Option<&NbtValue>) -> Option<&str> {
    let Some(NbtValue::String(value)) = value else {
        return None;
    };
    Some(value.strip_prefix("minecraft:").unwrap_or(value))
}

fn integer(value: Option<&NbtValue>) -> Option<i64> {
    match value? {
        NbtValue::Byte(value) => Some(i64::from(*value)),
        NbtValue::Short(value) => Some(i64::from(*value)),
        NbtValue::Int(value) => Some(i64::from(*value)),
        NbtValue::Long(value) => Some(*value),
        _ => None,
    }
}
