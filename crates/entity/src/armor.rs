use crate::equipment::{EQUIPMENT_ASSETS, armor_slot, equippable_asset};
use crate::{EntityVariant, ModelFamily, ModelPart, NbtPath, ResolvedPose, Tint, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

#[path = "zombie_armor.rs"]
mod zombie_armor;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArmorLayer {
    texture_size: [u32; 2],
    parts: Vec<ModelPart>,
}

fn layers() -> &'static BTreeMap<String, ArmorLayer> {
    static LAYERS: OnceLock<BTreeMap<String, ArmorLayer>> = OnceLock::new();
    LAYERS.get_or_init(|| {
        let mut layers: BTreeMap<String, ArmorLayer> =
            serde_json::from_str(include_str!("../data/models/humanoid/armor_adult.json"))
                .expect("embedded adult armor");
        layers.extend(
            serde_json::from_str::<BTreeMap<String, ArmorLayer>>(include_str!(
                "../data/models/humanoid/armor_baby.json"
            ))
            .expect("embedded baby armor"),
        );
        layers
    })
}

// ModelLayer slot meshes are independent of body textures and never display inventory item icons.
pub(crate) fn apply_armor(
    entity: &Entity,
    data_version: i32,
    variant: &mut Arc<EntityVariant>,
    family: &mut Arc<ModelFamily>,
    pose: &mut ResolvedPose,
) {
    let Some(mut base) = armor_base(entity) else {
        return;
    };
    if entity.id == "minecraft:mannequin"
        && matches!(&variant.model, VariantModel::Parts(parts) if parts.family == "mannequin_slim")
    {
        base = "PLAYER_SLIM";
    }
    let historical_zombie = zombie_armor::applies(base, data_version);
    let baby = if historical_zombie {
        variant.id == "baby"
    } else {
        entity
            .data
            .get("IsBaby")
            .and_then(integer)
            .is_some_and(|v| v != 0)
            || entity
                .data
                .get("Age")
                .and_then(integer)
                .is_some_and(|v| v < 0)
    };
    let small = entity.id == "minecraft:armor_stand"
        && entity
            .data
            .get("Small")
            .and_then(integer)
            .is_some_and(|v| v != 0);
    let model = if small {
        "ARMOR_STAND_SMALL".into()
    } else if baby && data_version >= 4786 {
        format!("{base}_BABY")
    } else if historical_zombie && base == "HUSK" && data_version < 4080 {
        // The historical HuskRenderer scales the entire renderer, armor included.
        "ZOMBIE".into()
    } else {
        base.to_string()
    };
    for (slot, index, suffix) in [
        ("head", 3, "helmet"),
        ("chest", 2, "chestplate"),
        ("legs", 1, "leggings"),
        ("feet", 0, "boots"),
    ] {
        let Some((_, stack)) = armor_slot(entity, slot, index) else {
            continue;
        };
        let Some(material) = equippable_asset(stack, data_version, slot, || {
            default_armor_asset(stack, slot, suffix)
        }) else {
            continue;
        };
        let layer_type = if baby && data_version >= 4786 {
            "humanoid_baby"
        } else if slot == "legs" {
            "humanoid_leggings"
        } else {
            "humanoid"
        };
        // These built-in assets have matching atlas layers in the client JAR.
        // A custom asset ID is a recipe key, not a texture path.
        match material {
            "leather" | "chainmail" | "iron" | "gold" | "diamond" | "netherite" => {}
            "copper" if data_version >= 4554 => {}
            "turtle_scute" if layer_type != "humanoid_leggings" => {}
            _ => continue,
        }
        let key = format!("{model}_ARMOR.{slot}");
        let historical =
            crate::villager_state::armor_parts(entity, data_version, variant.id == "baby", slot);
        let (texture_size, armor_parts) = if let Some(parts) = historical.as_deref() {
            ([64, 32], parts)
        } else if let Some(layer) = layers().get(&key) {
            (layer.texture_size, layer.parts.as_slice())
        } else {
            continue;
        };
        let texture = if data_version >= EQUIPMENT_ASSETS {
            format!("entity/equipment/{layer_type}/{material}")
        } else {
            let name = if material == "turtle_scute" {
                "turtle"
            } else {
                material
            };
            format!(
                "models/armor/{name}_layer_{}",
                if slot == "legs" { 2 } else { 1 }
            )
        };
        let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
            return;
        };
        for overlay in 0..if material == "leather" { 2 } else { 1 } {
            let slot_index = parts.textures.len();
            parts.textures.push(if overlay == 0 {
                texture.clone()
            } else {
                format!("{texture}_overlay")
            });
            parts.texture_tints.resize(slot_index, None);
            parts
                .texture_tints
                .push(if material == "leather" && overlay == 0 {
                    Some(Tint::Fixed {
                        color: format!("#{:06x}", dyed_color(stack)),
                    })
                } else {
                    None
                });
            let family = Arc::make_mut(family);
            family.texture_sizes.insert(slot_index, texture_size);
            let prefix = format!("armor_{slot}_{overlay}_");
            for source in armor_parts {
                let mut part = source.clone();
                if historical_zombie {
                    zombie_armor::historical_part(
                        &mut part,
                        baby,
                        data_version,
                        base == "DROWNED" && slot != "legs",
                    );
                }
                rename_part(&mut part, &prefix, slot_index, pose);
                // Pre-26.1 babies use AgeableListModel group scales, independently of UVs.
                if historical.is_none() && !historical_zombie && baby && data_version < 4786 {
                    legacy_baby(&mut part);
                }
                family.parts.push(part);
            }
        }
    }
}

fn default_armor_asset<'a>(stack: &'a NbtCompound, slot: &str, suffix: &str) -> Option<&'a str> {
    let NbtValue::String(id) = stack.get("id")? else {
        return None;
    };
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    if slot == "head" && id == "turtle_helmet" {
        return Some("turtle_scute");
    }
    let (material, item_suffix) = id.rsplit_once('_')?;
    if item_suffix != suffix {
        return None;
    }
    match material {
        "golden" => Some("gold"),
        "leather" | "chainmail" | "iron" | "diamond" | "netherite" | "copper" => Some(material),
        _ => None,
    }
}

/// Top-level NBT keys this module reads for the given entity.
pub(crate) fn consumed_paths(entity: &Entity) -> &'static [&'static str] {
    if armor_base(entity).is_some() {
        &["ArmorItems", "equipment", "Age", "IsBaby", "Small"]
    } else {
        &[]
    }
}

fn armor_base(entity: &Entity) -> Option<&'static str> {
    Some(match entity.id.as_str() {
        "minecraft:zombie" => "ZOMBIE",
        "minecraft:husk" => "HUSK",
        "minecraft:drowned" => "DROWNED",
        "minecraft:zombie_villager" => "ZOMBIE_VILLAGER",
        "minecraft:zombified_piglin" => "ZOMBIFIED_PIGLIN",
        "minecraft:skeleton" => "SKELETON",
        "minecraft:stray" => "STRAY",
        "minecraft:bogged" => "BOGGED",
        "minecraft:parched" => "PARCHED",
        "minecraft:wither_skeleton" => "WITHER_SKELETON",
        "minecraft:piglin" => "PIGLIN",
        "minecraft:piglin_brute" => "PIGLIN_BRUTE",
        "minecraft:giant" => "GIANT",
        "minecraft:armor_stand" => "ARMOR_STAND",
        "minecraft:mannequin" => "PLAYER",
        _ => return None,
    })
}

fn rename_part(part: &mut ModelPart, prefix: &str, texture: usize, pose: &mut ResolvedPose) {
    let original = part.name.clone();
    part.name = format!("{prefix}{original}");
    let mut rotation = pose
        .part_rotations
        .get(&original)
        .copied()
        .unwrap_or(part.rotation);
    if pose.head_part.as_deref() == Some(original.as_str()) {
        rotation[0] -= pose.pitch;
    }
    pose.part_rotations.insert(part.name.clone(), rotation);
    for b in &mut part.boxes {
        b.texture = texture;
    }
    for child in &mut part.children {
        rename_part(child, prefix, texture, pose);
    }
}

fn legacy_baby(root: &mut ModelPart) {
    for part in &mut root.children {
        let head = part.name.ends_with("_head");
        let scale = if head { 0.75 } else { 0.5 };
        let pivot = part.pivot;
        let target = [
            pivot[0] * scale,
            if head {
                pivot[1] * scale - 6.0
            } else {
                pivot[1] * scale
            },
            pivot[2] * scale,
        ];
        // Move global authoring coordinates together; local per-part scaling keeps atlas dimensions intact.
        translate_part(
            part,
            [
                target[0] - pivot[0],
                target[1] - pivot[1],
                target[2] - pivot[2],
            ],
        );
        part.scale = part.scale.map(|v| v * scale);
    }
}
fn translate_part(part: &mut ModelPart, delta: [f32; 3]) {
    for (p, d) in part.pivot.iter_mut().zip(delta) {
        *p += d;
    }
    for b in &mut part.boxes {
        for (axis, value) in delta.iter().enumerate() {
            b.from[axis] += value;
            b.to[axis] += value;
        }
    }
    for child in &mut part.children {
        translate_part(child, delta);
    }
}
fn integer(value: &NbtValue) -> Option<i64> {
    match value {
        NbtValue::Byte(v) => Some(i64::from(*v)),
        NbtValue::Short(v) => Some(i64::from(*v)),
        NbtValue::Int(v) => Some(i64::from(*v)),
        NbtValue::Long(v) => Some(*v),
        _ => None,
    }
}
fn dyed_color(stack: &NbtCompound) -> u32 {
    for path in [
        "components.minecraft:dyed_color",
        "components.minecraft:dyed_color.rgb",
        "tag.display.color",
    ] {
        if let Some(color) = NbtPath::parse(path)
            .expect("fixed dye path")
            .get(stack)
            .and_then(integer)
        {
            return color as u32 & 0xffffff;
        }
    }
    0xa06540
}
