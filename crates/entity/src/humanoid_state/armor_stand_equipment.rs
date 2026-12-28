use crate::equipment::{EQUIPMENT_ASSETS, armor_slot, equippable_asset};
use crate::{
    Attachment, AttachmentItemContext, AttachmentKind, EntityVariant, ModelFamily, ModelPart,
    ResolvedPose, TransformSpec, VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::sync::Arc;

pub(super) fn apply(
    entity: &Entity,
    data_version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &ResolvedPose,
) {
    let small = variant.id == "small";
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    if let Some((source, stack)) = armor_slot(entity, "head", 3)
        && is_item(stack, "carved_pumpkin")
        && equippable_asset(stack, data_version, "head", || None).is_none()
        && !has_custom_item_model(stack, data_version)
    {
        let anchor = if small && data_version < EQUIPMENT_ASSETS {
            // Old CustomHeadLayer uses T(0,0.03125,0) S(0.7) T(0,1,0)
            // before the unscaled ArmorStandModel head at (0,1,0).
            Arc::make_mut(family).parts.push(ModelPart {
                name: "pumpkin_head".into(),
                pivot: [0.0, 11.6, 0.0],
                rotation: pose.part_rotations.get("head").copied().unwrap_or_default(),
                scale: [0.7; 3],
                boxes: Vec::new(),
                children: Vec::new(),
                visible_when: None,
            });
            "pumpkin_head"
        } else {
            "head"
        };
        parts.attachments.push(Attachment {
            part: Some(anchor.into()),
            kind: AttachmentKind::Block,
            source,
            when: None,
            // The stock HEAD item model is the carved block with the default
            // item display transform, not the smaller FIXED item transform.
            transform: TransformSpec {
                // CustomHeadLayer centers it 4 px above the head pivot. Block
                // attachments center X/Z only, so subtract the scaled half-height.
                translation: [0.0, -1.0, 0.0],
                scale: [-0.625, 0.625, 0.625],
                ..Default::default()
            },
            default_state: None,
            fixed_state: Some("minecraft:carved_pumpkin[facing=north]".into()),
            display_offset: None,
            centered: true,
            item_context: AttachmentItemContext::Fixed,
        });
    }
}

fn is_item(stack: &NbtCompound, item: &str) -> bool {
    matches!(stack.get("id"), Some(NbtValue::String(id)) if id.strip_prefix("minecraft:").unwrap_or(id) == item)
}

fn has_custom_item_model(stack: &NbtCompound, data_version: i32) -> bool {
    // An explicit item model can replace the built-in pumpkin block model.
    data_version >= EQUIPMENT_ASSETS
        && matches!(stack.get("components"), Some(NbtValue::Compound(components))
            if matches!(components.get("minecraft:item_model"),
                Some(NbtValue::String(model)) if !matches!(model.as_str(), "minecraft:carved_pumpkin" | "carved_pumpkin"))
                || components.get("!minecraft:item_model").is_some())
}
