//! Saved state for villagers using the historical 64x64 clothing atlases.

use crate::{EntityVariant, ModelFamily, ModelPart, ResolvedPose, VariantModel};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

const FIRST_HISTORICAL: i32 = 3578;
const NEXT_FAMILY: i32 = 4671;
const VILLAGER_ROOT_SCALE: i32 = 4080; // 1.21.2: scale moves from renderer to model.
const VILLAGER_BABY_LAYER: i32 = 4189; // 1.21.4: renderer selects a dedicated baby layer.
const SLOT_ARMOR: i32 = 4554; // 1.21.9: the helmet model drops the extra hat cube.

pub(crate) fn apply(
    entity: &Entity,
    data_version: i32,
    variant: &mut Arc<EntityVariant>,
    family: &mut Arc<ModelFamily>,
    pose: &mut ResolvedPose,
) {
    let species = match family.id.as_str() {
        "villager_historical" => "villager",
        "zombie_villager_historical" => "zombie_villager",
        _ => return,
    };
    let baby = variant.id == "baby";
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    let family = Arc::make_mut(family);
    if species == "villager" {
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
    } else {
        if baby {
            // The 1.21.2 BabyModelTransform bakes the same head/body groups as
            // HumanoidModel's earlier AgeableListModel render.
            family.parts.iter_mut().for_each(scale_zombie_baby_part);
        }
        if integer(entity.data.get("ConversionTime")).is_some_and(|time| time >= 0) {
            // ZombieVillagerRenderer activates the living renderer's cure shake.
            // A saved snapshot has no animation clock, so it uses frame zero.
            pose.yaw += std::f32::consts::PI * 0.4;
        }
    }

    let data = match entity.data.get("VillagerData") {
        Some(NbtValue::Compound(data)) => Some(data),
        _ => None,
    };
    let biome = match vanilla_key(data.and_then(|data| data.get("type"))) {
        Some(key @ ("desert" | "jungle" | "savanna" | "snow" | "swamp" | "taiga")) => key,
        _ => "plains",
    };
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

    parts
        .textures
        .push(format!("entity/{species}/type/{biome}"));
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

    for part in &mut family.parts {
        add_clothing(
            part,
            parts.textures.len(),
            skip_type_head && part.name == "head",
        );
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
        || !(FIRST_HISTORICAL..NEXT_FAMILY).contains(&data_version)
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
    if slot == "head" && data_version >= SLOT_ARMOR {
        parts[0].children.clear();
    }
    if baby {
        parts.iter_mut().for_each(scale_zombie_baby_part);
    }
    Some(parts)
}

pub(crate) fn consumed_paths(entity: &Entity, data_version: i32) -> &'static [&'static str] {
    if !(FIRST_HISTORICAL..NEXT_FAMILY).contains(&data_version) {
        return &[];
    }
    match entity.id.as_str() {
        "minecraft:villager" => &["Age", "VillagerData"],
        "minecraft:zombie_villager" => &["IsBaby", "VillagerData", "ConversionTime"],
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
