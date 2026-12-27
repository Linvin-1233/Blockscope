use crate::{
    Attachment, AttachmentItemContext, AttachmentKind, EntityVariant, ModelFamily, ModelPart,
    NbtPath, ResolvedPose, TransformSpec, VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::sync::Arc;

pub(crate) const EQUIPMENT_ASSETS: i32 = 4080;
const EQUIPPABLE_ASSET_ID: i32 = 4189;

pub(crate) fn armor_slot<'a>(
    entity: &'a Entity,
    slot: &str,
    legacy_index: usize,
) -> Option<(NbtPath, &'a NbtCompound)> {
    let source = if entity.data.get("equipment").is_some() {
        format!("equipment.{slot}")
    } else {
        format!("ArmorItems[{legacy_index}]")
    };
    let path = NbtPath::parse(&source).expect("fixed armor slot");
    let NbtValue::Compound(stack) = path
        .get(&entity.data)
        .filter(|value| nonempty_stack(value))?
    else {
        return None;
    };
    Some((path, stack))
}

/// Explicit patches replace (or remove) the item's default Equippable.
pub(crate) fn equippable_asset<'a>(
    stack: &'a NbtCompound,
    data_version: i32,
    slot: &str,
    default: impl FnOnce() -> Option<&'a str>,
) -> Option<&'a str> {
    if data_version < EQUIPMENT_ASSETS {
        return default();
    }
    let Some(components) = stack.get("components") else {
        return default();
    };
    let NbtValue::Compound(components) = components else {
        return None;
    };
    if components.get("!minecraft:equippable").is_some() {
        return None;
    }
    let Some(component) = components.get("minecraft:equippable") else {
        return default();
    };
    let NbtValue::Compound(component) = component else {
        return None;
    };
    if !matches!(component.get("slot"), Some(NbtValue::String(value)) if value == slot) {
        return None;
    }
    // 1.21.4's EquippableAssetRenameFix renamed `model` to `asset_id`.
    let field = if data_version < EQUIPPABLE_ASSET_ID {
        "model"
    } else {
        "asset_id"
    };
    match component.get(field) {
        Some(NbtValue::String(asset)) if !asset.is_empty() => {
            Some(asset.strip_prefix("minecraft:").unwrap_or(asset))
        }
        _ => None,
    }
}

// The renderer reads saved equipment once, so collection and meshing share identical sources.
pub(crate) fn apply_hands(entity: &Entity, variant: &mut Arc<EntityVariant>) {
    if !hands_apply(entity) {
        return;
    }
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    // Legacy armor-stand placeholders incorrectly displayed inventory sprites as armor.
    if entity.id == "minecraft:armor_stand" {
        parts.attachments.retain(|a| {
            !a.source.to_string().starts_with("HandItems")
                && !a.source.to_string().starts_with("ArmorItems")
        });
    }
    let left_handed = entity
        .data
        .get("LeftHanded")
        .is_some_and(|v| matches!(v, NbtValue::Byte(n) if *n != 0))
        || entity
            .data
            .get("main_hand")
            .is_some_and(|v| matches!(v, NbtValue::String(s) if s == "left"));
    for (offhand, legacy, modern) in [
        (false, "HandItems[0]", "equipment.mainhand"),
        (true, "HandItems[1]", "equipment.offhand"),
    ] {
        let source = if entity.data.get("equipment").is_some() {
            modern
        } else {
            legacy
        };
        let path = NbtPath::parse(source).expect("fixed hand path");
        if !path.get(&entity.data).is_some_and(nonempty_stack) {
            continue;
        }
        let left = offhand != left_handed;
        let hand_part = match (entity.id.as_str(), parts.family.as_str(), left) {
            ("minecraft:allay", _, _) => "body",
            (_, "mannequin_slim", false) => "right_hand",
            (_, "mannequin_slim", true) => "left_hand",
            (_, _, false) => "right_arm",
            (_, _, true) => "left_arm",
        };
        // ArmedModel.translateToHand runs before the shared ItemInHandLayer.
        // Allay anchors to the body, not the arm; Vex scales its arm space.
        let transform = match entity.id.as_str() {
            "minecraft:allay" => TransformSpec {
                translation: [0.7, -1.0, 3.0],
                scale: [0.7; 3],
                ..Default::default()
            },
            "minecraft:vex" => TransformSpec {
                translation: [
                    if left { -0.75 * 0.55 } else { 0.75 * 0.55 },
                    2.5 * 0.55,
                    1.25 * 0.55,
                ],
                scale: [0.55; 3],
                ..Default::default()
            },
            _ => TransformSpec::default(),
        };
        parts.attachments.push(Attachment {
            part: Some(hand_part.into()),
            kind: AttachmentKind::Item,
            source: path,
            when: None,
            transform,
            default_state: None,
            fixed_state: None,
            display_offset: None,
            centered: true,
            item_context: if left {
                AttachmentItemContext::ThirdPersonLeftHand
            } else {
                AttachmentItemContext::ThirdPersonRightHand
            },
        });
        // Hand equipment does not imply HumanoidModel.ArmPose.ITEM.
        // Avatar, piglin and illager saved poses are resolved separately.
    }
}

/// `SkeletonModel.translateToHand` moves the arm pivot inward in parent space
/// before applying its rotation. Keep the mesh and armor on the original pivot.
pub(crate) fn apply_skeleton_grips(
    entity: &Entity,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &ResolvedPose,
) {
    let model_scale = match entity.id.as_str() {
        "minecraft:skeleton" | "minecraft:stray" | "minecraft:bogged" | "minecraft:parched" => 1.0,
        // The catalog flattens the renderer/baked root scale into the body mesh.
        "minecraft:wither_skeleton" => 1.2,
        _ => return,
    };
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    for attachment in &mut parts.attachments {
        let (arm, name, shift) = match (attachment.part.as_deref(), attachment.item_context) {
            (Some("right_arm"), AttachmentItemContext::ThirdPersonRightHand) => {
                ("right_arm", "right_hand", model_scale)
            }
            (Some("left_arm"), AttachmentItemContext::ThirdPersonLeftHand) => {
                ("left_arm", "left_hand", -model_scale)
            }
            _ => continue,
        };
        let Some(arm_part) = family.parts.iter().find(|part| part.name == arm) else {
            continue;
        };
        let mut pivot = arm_part.pivot;
        pivot[0] += shift;
        if let Some(offset) = pose.part_translations.get(arm) {
            for (coordinate, delta) in pivot.iter_mut().zip(offset) {
                *coordinate += delta;
            }
        }
        let grip = ModelPart {
            name: name.into(),
            pivot,
            rotation: pose
                .part_rotations
                .get(arm)
                .copied()
                .unwrap_or(arm_part.rotation),
            scale: arm_part.scale.map(|axis| axis * model_scale),
            boxes: Vec::new(),
            children: Vec::new(),
            visible_when: None,
        };
        Arc::make_mut(family).parts.push(grip);
        attachment.part = Some(name.into());
    }
}

/// Entities whose renderer reads saved hand equipment.
pub(crate) fn hands_apply(entity: &Entity) -> bool {
    matches!(
        entity.id.as_str(),
        "minecraft:zombie"
            | "minecraft:husk"
            | "minecraft:drowned"
            | "minecraft:zombie_villager"
            | "minecraft:zombified_piglin"
            | "minecraft:skeleton"
            | "minecraft:stray"
            | "minecraft:bogged"
            | "minecraft:parched"
            | "minecraft:wither_skeleton"
            | "minecraft:piglin"
            | "minecraft:piglin_brute"
            | "minecraft:pillager"
            | "minecraft:vindicator"
            | "minecraft:evoker"
            | "minecraft:illusioner"
            | "minecraft:giant"
            | "minecraft:mannequin"
            | "minecraft:armor_stand"
            | "minecraft:allay"
            | "minecraft:vex"
    )
}

/// Top-level NBT keys this module reads for the given entity.
pub(crate) fn consumed_paths(entity: &Entity) -> &'static [&'static str] {
    if hands_apply(entity) {
        &["HandItems", "equipment", "LeftHanded", "main_hand"]
    } else {
        &[]
    }
}

pub(crate) fn nonempty_stack(value: &NbtValue) -> bool {
    let NbtValue::Compound(stack) = value else {
        return false;
    };
    let Some(NbtValue::String(id)) = stack.get("id") else {
        return false;
    };
    if matches!(id.as_str(), "minecraft:air" | "air" | "") {
        return false;
    }
    let count = stack.get("count").or_else(|| stack.get("Count"));
    count.is_none_or(|value| match value {
        NbtValue::Byte(n) => *n > 0,
        NbtValue::Short(n) => *n > 0,
        NbtValue::Int(n) => *n > 0,
        NbtValue::Long(n) => *n > 0,
        _ => false,
    })
}
