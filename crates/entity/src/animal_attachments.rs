use crate::{
    Attachment, AttachmentItemContext, AttachmentKind, EntityVariant, ModelFamily, ModelPart,
    NbtPath, ResolvedEntity, ResolvedPose, TransformSpec, VariantModel,
};
use crate::{animal_equipment::record_stack_paths, equipment::nonempty_stack};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::collections::BTreeSet;
use std::sync::Arc;

const FOX_HELD_ITEM_ANCHOR: &str = "animal_held_item_anchor";

impl crate::EntityCatalog {
    /// Exact stack fields used by the built-in fox and dolphin held-item layers.
    /// Use the resolved attachment, which already reflects saved version, hand,
    /// nonempty stack and model availability.
    pub fn held_animal_item_consumed_paths(
        &self,
        entity: &Entity,
        data_version: i32,
        resolved: &ResolvedEntity,
    ) -> Option<BTreeSet<String>> {
        if !self.is_builtin() || entity.id != resolved.entity_type.id {
            return None;
        }
        let anchor = match entity.id.as_str() {
            "minecraft:fox" => Some(FOX_HELD_ITEM_ANCHOR),
            "minecraft:dolphin" => None,
            _ => return None,
        };
        let mut paths = BTreeSet::new();
        let VariantModel::Parts(parts) = &resolved.variant.model else {
            return Some(paths);
        };
        for attachment in &parts.attachments {
            if attachment.kind != AttachmentKind::Item
                || attachment.item_context != AttachmentItemContext::Ground
                || attachment.part.as_deref() != anchor
            {
                continue;
            }
            if let Some(NbtValue::Compound(stack)) = attachment.source.get(&entity.data) {
                record_stack_paths(&mut paths, &attachment.source.to_string(), stack);
                if anchor.is_none() && dolphin_saved_offhand(entity, data_version).is_some() {
                    paths.insert("LeftHanded".into());
                }
            }
        }
        Some(paths)
    }
}

pub(crate) fn apply(
    entity: &Entity,
    data_version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &ResolvedPose,
) {
    match entity.id.as_str() {
        "minecraft:mooshroom" => mushrooms(entity, family, variant),
        "minecraft:fox"
            if (3463..=3465).contains(&data_version)
                || (3578..=4556).contains(&data_version)
                || data_version >= 4786 =>
        {
            fox_item(entity, data_version, family, variant, pose);
        }
        "minecraft:dolphin" if (3463..=4671).contains(&data_version) || data_version >= 4786 => {
            dolphin_item(entity, data_version, variant, pose);
        }
        // PandaHoldsItemLayer requires isSitting && !isScared. Neither flag is
        // saved (Panda saves only its two genes); equipment cannot imply them.
        _ => {}
    }
}

/// Local MushroomCowMushroomLayer uses three block models, never item sprites.
/// The second placement collapses Ry(42)*T(0.1,0,-0.6)*Ry(-48), and the head
/// placement follows its independently posed transform. Blocks retain their
/// resource-pack geometry, including the crossed mushroom planes.
fn mushrooms(entity: &Entity, family: &ModelFamily, variant: &mut Arc<EntityVariant>) {
    if family.id.contains("_baby")
        || matches!(entity.data.get("Invisible"), Some(NbtValue::Byte(value)) if *value != 0)
    {
        return;
    }
    let brown =
        matches!(entity.data.get("Type"), Some(NbtValue::String(value)) if value == "brown");
    let state = format!("minecraft:{}_mushroom", if brown { "brown" } else { "red" });
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    for (part, translation, yaw) in [
        (None, [3.2, 21.6, 8.0], -48.0),
        (None, [-2.0346222, 21.6, -0.2047993], -6.0),
        (Some("head".to_string()), [0.0, 3.2, -3.2], -78.0),
    ] {
        parts.attachments.push(Attachment {
            part,
            kind: AttachmentKind::Block,
            source: NbtPath::parse("Type").expect("saved mooshroom variant"),
            when: None,
            transform: TransformSpec {
                translation,
                rotation: [0.0, yaw, 0.0],
                scale: [-1.0, 1.0, 1.0],
            },
            default_state: None,
            fixed_state: Some(state.clone()),
            display_offset: None,
            centered: true,
            item_context: AttachmentItemContext::Fixed,
        });
    }
}

fn held_source(entity: &Entity, offhand: bool) -> Option<NbtPath> {
    let source = if entity.data.get("equipment").is_some() {
        if offhand {
            "equipment.offhand"
        } else {
            "equipment.mainhand"
        }
    } else if offhand {
        "HandItems[1]"
    } else {
        "HandItems[0]"
    };
    nonempty_hand_path(entity, source)
}

fn nonempty_hand_path(entity: &Entity, path: &str) -> Option<NbtPath> {
    let source = NbtPath::parse(path).expect("fixed animal hand path");
    source
        .get(&entity.data)
        .is_some_and(nonempty_stack)
        .then_some(source)
}

fn item_attachment(source: NbtPath, part: Option<String>, transform: TransformSpec) -> Attachment {
    Attachment {
        part,
        kind: AttachmentKind::Item,
        source,
        when: None,
        transform,
        default_state: None,
        fixed_state: None,
        display_offset: None,
        centered: true,
        item_context: AttachmentItemContext::Ground,
    }
}

/// FoxHeldItemLayer reads the posed head position, but NOT its sleeping/crouching
/// rotations. It applies the saved pitch itself. A separate anchor preserves
/// that distinction instead of inheriting the head part's -120 degree sleep yaw.
fn fox_item(
    entity: &Entity,
    data_version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &ResolvedPose,
) {
    // Mob saved HandItems through 1.21.4; LivingEntity switched to
    // equipment in 1.21.5. FoxHeldItemLayer reads mainhand in both eras.
    let source = match data_version {
        3578..=4324 => nonempty_hand_path(entity, "HandItems[0]"),
        4325..=4556 => nonempty_hand_path(entity, "equipment.mainhand"),
        _ => held_source(entity, false),
    };
    let Some(source) = source else {
        return;
    };
    let baby = family.id.contains("_baby");
    let sleeping =
        matches!(entity.data.get("Sleeping"), Some(NbtValue::Byte(value)) if *value != 0);
    let Some(head) = family.parts.iter().find(|part| part.name == "head") else {
        return;
    };
    let offset = pose
        .part_translations
        .get("head")
        .copied()
        .unwrap_or([0.0; 3]);
    let pivot = std::array::from_fn(|axis| head.pivot[axis] + offset[axis]);
    Arc::make_mut(family).parts.push(ModelPart {
        name: FOX_HELD_ITEM_ANCHOR.into(),
        pivot,
        rotation: [-pose.pitch, 0.0, 0.0],
        scale: [1.0; 3],
        children: Vec::new(),
        boxes: Vec::new(),
        visible_when: None,
    });
    let scale = if baby { 0.75 } else { 1.0 };
    let offset = match (baby, sleeping) {
        (false, false) => [0.06, -0.27, -0.5],
        (true, false) => [0.06, -0.26, -0.5],
        (false, true) => [0.46, -0.26, 0.22],
        (true, true) => [0.4, -0.26, 0.15],
    };
    let transform = TransformSpec {
        translation: offset.map(|value| value * scale * 16.0),
        // Vanilla Rx(90)*Rz(90) becomes Rz(-90)*Ry(-90) in the
        // attachment's XYZ Euler order after Y-up conversion.
        rotation: if sleeping {
            [0.0, -90.0, -90.0]
        } else {
            [-90.0, 0.0, 0.0]
        },
        scale: [scale, -scale, scale],
    };
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    parts.attachments.push(item_attachment(
        source,
        Some(FOX_HELD_ITEM_ANCHOR.into()),
        transform,
    ));
}

/// DolphinCarryingItemLayer translates by the saved pitch, without rotating
/// the held item with the dolphin's animated body. Model-space Y=24 is the
/// living-renderer's origin before its Y-down conversion.
fn dolphin_item(
    entity: &Entity,
    data_version: i32,
    variant: &mut Arc<EntityVariant>,
    pose: &ResolvedPose,
) {
    // Through 1.21.1 the layer reads the physical right hand. The 1.21.2
    // renderer reads getMainHandItem from its render state regardless of handedness.
    let offhand = dolphin_saved_offhand(entity, data_version).unwrap_or(false);
    let Some(source) = held_source(entity, offhand) else {
        return;
    };
    let amount = pose.pitch.abs() / 60.0;
    let (y, z) = if pose.pitch < 0.0 {
        (1.0 - amount * 0.5, -1.0 + amount * 0.5)
    } else {
        (1.0 + amount * 0.8, -1.0 + amount * 0.2)
    };
    let transform = TransformSpec {
        translation: [0.0, 24.0 - y * 16.0, z * 16.0],
        rotation: [0.0; 3],
        scale: [1.0, -1.0, 1.0],
    };
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    parts
        .attachments
        .push(item_attachment(source, None, transform));
}

fn dolphin_saved_offhand(entity: &Entity, data_version: i32) -> Option<bool> {
    if data_version >= 4080 {
        return None;
    }
    match entity.data.get("LeftHanded") {
        Some(NbtValue::Byte(flag)) => Some(*flag != 0),
        _ => None,
    }
}
