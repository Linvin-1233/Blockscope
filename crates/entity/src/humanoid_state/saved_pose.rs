use crate::{ModelFamily, ModelPart, ResolvedPose};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::sync::Arc;

/// ArmorStandArmorModel in all three supplied clients assigns the saved
/// rotations directly in Y-down space. Reflecting Y negates X and Z only.
pub(super) fn armor_stand(entity: &Entity, pose: &mut ResolvedPose) {
    if entity.id != "minecraft:armor_stand" {
        return;
    }
    for name in [
        "head",
        "body",
        "right_body_stick",
        "left_body_stick",
        "shoulder_stick",
        "right_arm",
        "left_arm",
        "right_leg",
        "left_leg",
    ] {
        if let Some(rotation) = pose.part_rotations.get_mut(name) {
            rotation[0] = -rotation[0];
            rotation[2] = -rotation[2];
        }
    }
}

/// Mannequin.POSE_CODEC accepts exactly these five poses. Crouching and
/// sleeping have immediate saved-state effects. Swimming and fall_flying do
/// not manufacture the unsaved swimAmount transition or fallFlyingTicks;
/// both start at zero on load. The independent FallFlying flag is handled by
/// HumanoidModel's head rule, not inferred from the mannequin pose enum.
pub(super) fn mannequin(entity: &Entity, family: &mut Arc<ModelFamily>, pose: &mut ResolvedPose) {
    if entity.id != "minecraft:mannequin" {
        return;
    }
    let slim = family.id == "mannequin_slim";
    match entity.data.get("pose") {
        Some(NbtValue::String(value)) if value == "crouching" => {
            pose.part_rotations
                .insert("body".into(), [-0.5f32.to_degrees(), 0.0, 0.0]);
            for name in ["right_arm", "left_arm"] {
                let rotation = pose.part_rotations.entry(name.into()).or_insert([0.0; 3]);
                rotation[0] -= 0.4f32.to_degrees();
            }
            for (name, offset) in [
                ("head", [0.0, -4.2, 0.0]),
                ("body", [0.0, -3.2, 0.0]),
                ("right_arm", [0.0, -3.2, 0.0]),
                ("left_arm", [0.0, -3.2, 0.0]),
                ("right_leg", [0.0, 0.0, 4.0]),
                ("left_leg", [0.0, 0.0, 4.0]),
            ] {
                pose.part_translations.insert(name.into(), offset);
            }
            // AvatarRenderer.getRenderOffset: scale * -2 / 16; this is
            // outside AvatarRenderer.scale's separate 0.9375 model scale.
            Arc::make_mut(family).translation[1] -= 0.125;
        }
        Some(NbtValue::String(value)) if value == "sleeping" => {
            // LivingEntityRenderer.setupRotations without a saved bed:
            // Ry(bodyYaw) * Rz(90) * Ry(270), conjugated into Y-up space.
            // Keep an actual parent so body, armor and hand anchors all follow.
            pose.yaw = 180.0 - pose.yaw;
            let family = Arc::make_mut(family);
            let children = std::mem::take(&mut family.parts);
            family.parts.push(ModelPart {
                name: "mannequin_sleep".into(),
                pivot: [0.0; 3],
                rotation: [0.0, 270.0, -90.0],
                scale: [1.0; 3],
                children,
                boxes: Vec::new(),
                visible_when: None,
            });
        }
        _ => {}
    }
    if slim {
        add_slim_hand_anchors(&mut Arc::make_mut(family).parts, pose);
    }
}

/// PlayerModel.translateToHand moves the slim arm pivot by half a model unit
/// in parent space, before rotating it. A sibling anchor preserves that order
/// without moving the visible arm, its sleeve, or its armor.
fn add_slim_hand_anchors(parts: &mut Vec<ModelPart>, pose: &ResolvedPose) {
    let mut anchors = Vec::new();
    for part in parts.iter_mut() {
        let (name, offset) = match part.name.as_str() {
            "right_arm" => ("right_hand", 0.5),
            "left_arm" => ("left_hand", -0.5),
            _ => {
                add_slim_hand_anchors(&mut part.children, pose);
                continue;
            }
        };
        let mut pivot = part.pivot;
        pivot[0] += offset;
        if let Some(translation) = pose.part_translations.get(&part.name) {
            for axis in 0..3 {
                pivot[axis] += translation[axis];
            }
        }
        anchors.push(ModelPart {
            name: name.into(),
            pivot,
            rotation: pose
                .part_rotations
                .get(&part.name)
                .copied()
                .unwrap_or(part.rotation),
            scale: part.scale,
            children: Vec::new(),
            boxes: Vec::new(),
            visible_when: None,
        });
    }
    parts.extend(anchors);
}

/// HumanoidArmorLayer copies the fully posed parent after setupAnim, not the
/// earlier catalog pose. Propagate late avatar/piglin/casting state as well.
pub(super) fn sync_armor(family: &ModelFamily, pose: &mut ResolvedPose) {
    fn visit(part: &ModelPart, pose: &mut ResolvedPose) {
        if part.name.starts_with("armor_")
            && let Some(original) = part.name.splitn(4, '_').nth(3)
        {
            if let Some(rotation) = pose.part_rotations.get(original).copied() {
                pose.part_rotations.insert(part.name.clone(), rotation);
            }
            if let Some(offset) = pose.part_translations.get(original).copied() {
                pose.part_translations.insert(part.name.clone(), offset);
            }
        }
        for child in &part.children {
            visit(child, pose);
        }
    }
    for part in &family.parts {
        visit(part, pose);
    }
}
