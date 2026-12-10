use crate::{
    Attachment, AttachmentItemContext, AttachmentKind, EntityVariant, NbtPath, ResolvedPose,
    TransformSpec, VariantModel,
};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::sync::Arc;

// The renderer reads saved equipment once, so collection and meshing share identical sources.
pub(crate) fn apply_hands(
    entity: &Entity,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
) {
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
        parts.attachments.push(Attachment {
            part: Some(if left { "left_arm" } else { "right_arm" }.into()),
            kind: AttachmentKind::Item,
            source: path,
            when: None,
            transform: TransformSpec::default(),
            default_state: None,
            display_offset: None,
            centered: true,
            item_context: if left {
                AttachmentItemContext::ThirdPersonLeftHand
            } else {
                AttachmentItemContext::ThirdPersonRightHand
            },
        });
        // Static ordinary held-item arm pose. Crossbow and armor-stand poses are supplied separately.
        if !matches!(
            entity.id.as_str(),
            "minecraft:pillager" | "minecraft:armor_stand"
        ) {
            pose.part_rotations
                .entry(if left { "left_arm" } else { "right_arm" }.into())
                .or_insert([18.0, 0.0, 0.0]);
        }
        // Illagers expose individual arms when visibly carrying equipment in a static saved scene.
        if entity.id.ends_with("vindicator") || entity.id.ends_with("illusioner") {
            pose.hidden_parts.insert("arms".into());
            pose.hidden_parts
                .remove(if left { "left_arm" } else { "right_arm" });
        }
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
