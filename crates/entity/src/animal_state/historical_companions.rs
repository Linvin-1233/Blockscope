use super::{
    cat_sitting, collar_color, flag, hex, historical_kitten_sitting, integer, legacy_wolf_angry,
    overlay_boxes, part, wolf_angry, wolf_variant,
};
use crate::animal_historical::layer;
use crate::{
    EntityVariant, ModelFamily, ModelPart, PartsVariant, ResolvedPose, Tint, VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::collections::BTreeSet;
use std::sync::Arc;

const WOLF_ARMOR_AND_COATS: i32 = 3837;
const BAKED_BABIES: i32 = 4080;
const BAKED_KITTEN_SCALE: i32 = 4189;
const EQUIPMENT_MAP: i32 = 4325;
const MIRRORED_WOLF_LEGS: i32 = 4435;
const ANGER_END_TIME: i32 = 4671;

fn release(entity_id: &str, version: i32) -> Option<&'static str> {
    if !matches!(entity_id, "minecraft:cat" | "minecraft:wolf") {
        return None;
    }
    Some(match version {
        3463 => "1.20",
        3465 => "1.20.1",
        3578 => "1.20.2",
        3698 => "1.20.3",
        3700 => "1.20.4",
        3837 => "1.20.5",
        3839 => "1.20.6",
        3953 => "1.21",
        3955 => "1.21.1",
        4080 => "1.21.2",
        4082 => "1.21.3",
        4189 => "1.21.4",
        4325 => "1.21.5",
        4435 => "1.21.6",
        4438 => "1.21.7",
        4440 => "1.21.8",
        4554 => "1.21.9",
        4556 => "1.21.10",
        4671 => "1.21.11",
        _ => return None,
    })
}

pub(super) fn consumed_paths(entity: &Entity, version: i32) -> Option<&'static [&'static str]> {
    if release(&entity.id, version).is_none() && !modern_wolf(entity, version) {
        return None;
    }
    Some(match entity.id.as_str() {
        "minecraft:cat" => &["Sitting", "Owner", "CollarColor", "variant"],
        _ if version < WOLF_ARMOR_AND_COATS => &["Sitting", "Owner", "CollarColor", "AngerTime"],
        _ if version < EQUIPMENT_MAP => &[
            "Sitting",
            "Owner",
            "CollarColor",
            "AngerTime",
            "variant",
            "body_armor_item",
        ],
        _ if version < ANGER_END_TIME => &[
            "Sitting",
            "Owner",
            "CollarColor",
            "AngerTime",
            "variant",
            "equipment",
        ],
        _ => &[
            "Sitting",
            "Owner",
            "CollarColor",
            "anger_end_time",
            "AngerTime",
            "variant",
            "equipment",
            "body_armor_item",
            "BodyArmorItem",
        ],
    })
}

pub(super) fn modern_wolf(entity: &Entity, version: i32) -> bool {
    entity.id == "minecraft:wolf" && matches!(version, 4786 | 4788 | 4790 | 4903 | 5023)
}

pub(super) fn apply_wolf_tail(
    entity: &Entity,
    version: i32,
    pose: &mut ResolvedPose,
    code_paths: &mut BTreeSet<&'static str>,
) {
    let tame = entity.data.get("Owner").is_some();
    let tail = tail_pitch(entity, version, tame, wolf_angry(entity), code_paths);
    pose.part_rotations.insert("tail".into(), [tail, 0.0, 0.0]);
}

pub(super) fn separate_wolf_overlays(nodes: &mut [ModelPart]) {
    // Vanilla submits these passes in order. Make the same texels survive
    // Blockscope's strict depth test without visibly growing the cuboids.
    for part in nodes {
        let lift = if part.name.starts_with("animal_armor_overlay_") {
            0.001
        } else if part.name.starts_with("animal_armor_cracks_") {
            0.002
        } else {
            0.0
        };
        for cube in &mut part.boxes {
            cube.inflate += if cube.texture == 1 { 0.001 } else { lift };
        }
        separate_wolf_overlays(&mut part.children);
    }
}

pub(super) fn apply(
    entity: &Entity,
    version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
    code_paths: &mut BTreeSet<&'static str>,
) -> bool {
    let Some(release) = release(&entity.id, version) else {
        return false;
    };
    // Built-in variant families are also used as the fallback templates when a
    // catalog entry's version range predates the requested release.
    let baby = match family.id.as_str() {
        "cat_baby" | "cat_baby_legacy" | "wolf_baby" | "wolf_baby_legacy" => true,
        "cat_adult" | "wolf_adult" | "wolf_legacy" => false,
        _ => return false,
    };
    let variant = Arc::make_mut(variant);
    let VariantModel::Parts(parts) = &mut variant.model else {
        return false;
    };
    let family = Arc::make_mut(family);
    let tame = entity.data.get("Owner").is_some();
    let sitting = flag(entity, "Sitting");
    parts.texture_selectors.clear();
    parts.texture_overlays.clear();
    parts.texture_tints.clear();
    let cat = entity.id == "minecraft:cat";
    let source = layer(match (cat, baby) {
        (true, true) => "cat_baby_1_21_11",
        (true, false) => "cat_1_21_11",
        (false, true) => "wolf_baby_1_21_11",
        (false, false) => "wolf_1_21_11",
    });
    family.parts.clone_from(&source.parts);
    family.texture_size = source.texture_size;
    family.texture_sizes.clear();
    family.translation = source.translation;
    family.notes = None;
    let geometry_release = if version < BAKED_BABIES {
        "1.20"
    } else if cat && baby && version >= BAKED_KITTEN_SCALE {
        "1.21.4"
    } else if !cat && version >= MIRRORED_WOLF_LEGS {
        "1.21.6"
    } else {
        "1.21.2"
    };
    family.source_version = geometry_release.into();
    variant.source_version = release.into();
    variant.notes = None;
    let legacy = version < BAKED_BABIES;
    pose.scale = if cat && legacy { 0.8 } else { 1.0 };
    parts.scale = pose.scale;

    if cat {
        let unscaled_root = legacy || (baby && version < BAKED_KITTEN_SCALE);
        if unscaled_root {
            unscale_cat_root(&mut family.parts);
        }
        parts.textures = vec![format!("entity/cat/{}", cat_coat(entity))];
        if sitting {
            if baby {
                historical_kitten_sitting(
                    if legacy {
                        [0.0, 2.475, 0.75]
                    } else {
                        [0.0, 1.65, 0.5]
                    },
                    pose,
                );
            } else {
                cat_sitting(false, pose);
            }
        } else {
            pose.part_rotations
                .insert("tail2".into(), [-99.0, 0.0, 0.0]);
        }
        if tame {
            let collar = layer(if baby {
                "cat_baby_collar_1_21_11"
            } else {
                "cat_collar_1_21_11"
            });
            let mut nodes = collar.parts.clone();
            if unscaled_root {
                unscale_cat_root(&mut nodes);
            }
            let slot = add_texture(
                parts,
                "entity/cat/cat_collar".into(),
                Some(collar_color(entity)),
            );
            bind_layer(&mut nodes, pose, "collar", slot);
            family.parts.extend(nodes);
        }
    } else {
        let angry = if version < ANGER_END_TIME {
            legacy_wolf_angry(entity)
        } else {
            wolf_angry(entity)
        };
        let unmirrored = version < MIRRORED_WOLF_LEGS;
        if unmirrored {
            unmirror_wolf_legs(&mut family.parts);
        }
        let coat = if version >= WOLF_ARMOR_AND_COATS {
            wolf_variant(entity)
        } else {
            "pale"
        };
        let coat = if coat == "pale" {
            "entity/wolf/wolf".into()
        } else {
            format!("entity/wolf/wolf_{coat}")
        };
        let suffix = if tame {
            "_tame"
        } else if angry {
            "_angry"
        } else {
            ""
        };
        parts.textures = vec![format!("{coat}{suffix}")];
        let tail = tail_pitch(entity, version, tame, angry, code_paths);
        if sitting {
            sit_wolf(pose, baby, legacy, tail);
        } else {
            pose.part_rotations.insert("tail".into(), [tail, 0.0, 0.0]);
        }
        if tame {
            let slot = add_texture(
                parts,
                "entity/wolf/wolf_collar".into(),
                Some(collar_color(entity)),
            );
            // WolfCollarLayer uses the parent model; separate the coincident faces
            // by a subpixel offset for the strict depth test.
            overlay_boxes(&mut family.parts, 0, slot, 0.001);
        }
        if version >= WOLF_ARMOR_AND_COATS
            && let Some(stack) = armor_stack(entity, version)
        {
            add_armor(family, parts, pose, stack, version, baby);
        }
    }
    true
}

fn cat_coat(entity: &Entity) -> &str {
    let Some(NbtValue::String(coat)) = entity.data.get("variant") else {
        return "black";
    };
    match coat.strip_prefix("minecraft:").unwrap_or(coat) {
        coat @ ("tabby" | "black" | "red" | "siamese" | "british_shorthair" | "calico"
        | "persian" | "ragdoll" | "white" | "jellie" | "all_black") => coat,
        _ => "black",
    }
}

fn unscale_cat_root(parts: &mut [ModelPart]) {
    // The baked 0.8 layer starts at 24 - 4.8032 in Y-up space. Older
    // CatRenderer scales outside the layer, and 1.21.2–3 never scales CAT_BABY.
    parts[0].scale = [1.0; 3];
    fn shift(parts: &mut [ModelPart], y: f32) {
        for part in parts {
            part.pivot[1] += y;
            for cube in &mut part.boxes {
                cube.from[1] += y;
                cube.to[1] += y;
            }
            shift(&mut part.children, y);
        }
    }
    shift(parts, 4.8032);
}

fn unmirror_wolf_legs(parts: &mut [ModelPart]) {
    for part in parts {
        if matches!(part.name.as_str(), "right_front_leg" | "right_hind_leg") {
            for cube in &mut part.boxes {
                cube.mirror = false;
            }
        }
    }
}

fn tail_pitch(
    entity: &Entity,
    version: i32,
    tame: bool,
    angry: bool,
    code_paths: &mut BTreeSet<&'static str>,
) -> f32 {
    if angry {
        return -88.2;
    }
    if !tame {
        return -36.0;
    }
    let max_health = if version < WOLF_ARMOR_AND_COATS {
        20.0
    } else {
        40.0
    };
    let health = match entity.data.get("Health") {
        Some(NbtValue::Float(health)) if health.is_finite() => {
            code_paths.insert("Health");
            *health
        }
        _ => max_health,
    };
    -99.0 + 72.0 * (1.0 - health.clamp(0.0, max_health) / max_health)
}

fn sit_wolf(pose: &mut ResolvedPose, baby: bool, legacy: bool, tail: f32) {
    let size = if baby { 0.5 } else { 1.0 };
    part(
        pose,
        "body",
        [0.0, -4.0 * size, -2.0 * size],
        [-45.0, 0.0, 0.0],
    );
    part(
        pose,
        "upper_body",
        [0.0, -2.0 * size, 0.0],
        [-72.0, 0.0, 0.0],
    );
    part(
        pose,
        "tail",
        [0.0, -9.0 * size, -2.0 * size],
        [tail, 0.0, 0.0],
    );
    // WolfModel.prepareMobModel shifts both front legs right; setupAnim on
    // the baked models offsets them in opposite directions.
    let left_x = if legacy { 0.01 } else { -0.01 };
    for (name, x) in [("right_front_leg", 0.01), ("left_front_leg", left_x)] {
        part(pose, name, [x * size, -size, 0.0], [27.0, 0.0, 0.0]);
    }
    for name in ["right_hind_leg", "left_hind_leg"] {
        part(
            pose,
            name,
            [0.0, -6.7 * size, -5.0 * size],
            [90.0, 0.0, 0.0],
        );
    }
}

fn armor_stack(entity: &Entity, version: i32) -> Option<&NbtCompound> {
    let stack = if version < EQUIPMENT_MAP {
        entity.data.get("body_armor_item")?
    } else if let Some(NbtValue::Compound(equipment)) = entity.data.get("equipment") {
        equipment.get("body")?
    } else if version == ANGER_END_TIME && entity.data.get("equipment").is_none() {
        // Preserve the legacy compatibility accepted for the existing 1.21.11 entry.
        entity
            .data
            .get("body_armor_item")
            .filter(|value| crate::equipment::nonempty_stack(value))
            .or_else(|| entity.data.get("BodyArmorItem"))?
    } else {
        return None;
    };
    if !crate::equipment::nonempty_stack(stack) {
        return None;
    }
    let NbtValue::Compound(stack) = stack else {
        return None;
    };
    matches!(stack.get("id"), Some(NbtValue::String(id)) if id.strip_prefix("minecraft:").unwrap_or(id) == "wolf_armor")
        .then_some(stack)
}

fn add_armor(
    family: &mut ModelFamily,
    parts: &mut PartsVariant,
    pose: &mut ResolvedPose,
    stack: &NbtCompound,
    version: i32,
    baby: bool,
) {
    let source = layer(if baby {
        "wolf_baby_armor_1_21_11"
    } else {
        "wolf_armor_1_21_11"
    });
    let texture = if version < BAKED_BABIES {
        "entity/wolf/wolf_armor"
    } else {
        "entity/equipment/wolf_body/armadillo_scute"
    };
    let slot = add_texture(parts, texture.into(), None);
    let mut nodes = source.parts.clone();
    if version < MIRRORED_WOLF_LEGS {
        unmirror_wolf_legs(&mut nodes);
    }
    bind_layer(&mut nodes, pose, "armor", slot);

    let legacy_tags = compound(stack, "tag");
    let legacy_dye = legacy_tags
        .and_then(|tag| compound(tag, "display"))
        .and_then(|display| integer(display.get("color")));
    if let Some(color) = armor_component(stack, "minecraft:dyed_color").or(legacy_dye) {
        let dye = add_texture(
            parts,
            format!("{texture}_overlay"),
            Some(Tint::Fixed {
                color: hex(color as u32 & 0xffffff),
            }),
        );
        overlay_boxes(&mut nodes, slot, dye, 0.001);
    }
    let durability = armor_component(stack, "minecraft:max_damage").unwrap_or(64);
    let damage = armor_component(stack, "minecraft:damage")
        .or_else(|| legacy_tags.and_then(|tag| integer(tag.get("Damage"))))
        .unwrap_or(0);
    let unbreakable = compound(stack, "components")
        .is_some_and(|map| map.get("minecraft:unbreakable").is_some())
        || matches!(
            legacy_tags.and_then(|tag| tag.get("Unbreakable")),
            Some(NbtValue::Byte(value)) if *value != 0
        );
    if !unbreakable && durability > 0 {
        let remaining = 1.0 - damage.clamp(0, durability) as f32 / durability as f32;
        let cracks = if remaining < 0.32 {
            Some("high")
        } else if remaining < 0.69 {
            Some("medium")
        } else if remaining < 0.95 {
            Some("low")
        } else {
            None
        };
        if let Some(cracks) = cracks {
            let crack = add_texture(
                parts,
                format!("entity/wolf/wolf_armor_crackiness_{cracks}"),
                None,
            );
            overlay_boxes(&mut nodes, slot, crack, 0.002);
        }
    }
    family.parts.extend(nodes);
}

fn compound<'a>(data: &'a NbtCompound, key: &str) -> Option<&'a NbtCompound> {
    match data.get(key)? {
        NbtValue::Compound(components) => Some(components),
        _ => None,
    }
}

fn armor_component(stack: &NbtCompound, key: &str) -> Option<i64> {
    let value = compound(stack, "components")?.get(key)?;
    match value {
        NbtValue::Compound(data) if key == "minecraft:dyed_color" => integer(data.get("rgb")),
        _ => integer(Some(value)),
    }
}

fn add_texture(parts: &mut PartsVariant, path: String, tint: Option<Tint>) -> usize {
    let slot = parts.textures.len();
    parts.textures.push(path);
    parts.texture_tints.resize(slot, None);
    parts.texture_tints.push(tint);
    slot
}

fn bind_layer(nodes: &mut [ModelPart], pose: &mut ResolvedPose, prefix: &str, slot: usize) {
    for part in nodes {
        let name = format!("animal_{prefix}_{}", part.name);
        let original = std::mem::replace(&mut part.name, name);
        if let Some(offset) = pose.part_translations.get(&original).copied() {
            pose.part_translations.insert(part.name.clone(), offset);
        }
        let mut rotation = pose
            .part_rotations
            .get(&original)
            .copied()
            .unwrap_or(part.rotation);
        if pose.head_part.as_deref() == Some(&original) {
            rotation[0] -= pose.pitch;
        }
        pose.part_rotations.insert(part.name.clone(), rotation);
        for cube in &mut part.boxes {
            cube.texture = slot;
        }
        bind_layer(&mut part.children, pose, prefix, slot);
    }
}
