use crate::equipment::nonempty_stack;
use crate::{
    AttachmentItemContext, EntityVariant, ModelFamily, NbtPath, ResolvedPose, VariantModel,
};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::sync::Arc;

#[path = "armor_stand_equipment.rs"]
mod armor_stand_equipment;
#[path = "humanoid_profile.rs"]
mod profile;
pub(crate) use profile::prepare_mannequin;
#[path = "humanoid_pose.rs"]
mod saved_pose;
#[path = "humanoid_wings.rs"]
mod wings;

/// `minecraft:piglin_loved` from the 26.2 jar, with `#minecraft:gold_ores`
/// already expanded. `PiglinAi.isLovedItem` only tests membership.
const PIGLIN_LOVED: &[&str] = &[
    "gold_ore",
    "nether_gold_ore",
    "deepslate_gold_ore",
    "gold_block",
    "gilded_blackstone",
    "light_weighted_pressure_plate",
    "gold_ingot",
    "bell",
    "clock",
    "golden_carrot",
    "glistering_melon_slice",
    "golden_apple",
    "enchanted_golden_apple",
    "golden_helmet",
    "golden_chestplate",
    "golden_leggings",
    "golden_boots",
    "golden_horse_armor",
    "golden_nautilus_armor",
    "golden_sword",
    "golden_spear",
    "golden_pickaxe",
    "golden_shovel",
    "golden_axe",
    "golden_hoe",
    "raw_gold",
    "raw_gold_block",
    "golden_dandelion",
];

const FALL_FLYING_KEYS: &[&str] = &["FallFlying"];
const BOGGED_KEYS: &[&str] = &["sheared", "FallFlying"];
const PIGLIN_KEYS: &[&str] = &[
    "HandItems",
    "equipment",
    "LeftHanded",
    "main_hand",
    "FallFlying",
];
const MANNEQUIN_KEYS: &[&str] = &[
    "profile",
    "pose",
    "hidden_layers",
    "HandItems",
    "equipment",
    "LeftHanded",
    "main_hand",
    "FallFlying",
];

/// HumanoidModel arm poses reachable from saved state. Vanilla resolves more
/// poses from live-only inputs (swinging, using an item, bow drawing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArmPose {
    Empty,
    Item,
    CrossbowHold,
}

impl ArmPose {
    /// `HumanoidModel.ArmPose.isTwoHanded`
    const fn two_handed(self) -> bool {
        matches!(self, Self::CrossbowHold)
    }

    /// `HumanoidModel.ArmPose.affectsOffhandPose`
    const fn affects_offhand(self) -> bool {
        matches!(self, Self::CrossbowHold)
    }
}

/// Saved state that changes how a humanoid entity is drawn.
///
/// Every behaviour added here needs its own NBT-to-geometry regression and a
/// vanilla renderer reference; unverified approximations must not be added.
pub(crate) fn apply(
    entity: &Entity,
    data_version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
) {
    saved_pose::armor_stand(entity, pose);
    if entity.id == "minecraft:armor_stand" {
        armor_stand_equipment::apply(entity, data_version, family, variant, pose);
    }
    wings::apply(entity, data_version, family, variant);
    apply_bogged(entity, pose);
    apply_illagers(entity, variant, pose);

    // HumanoidModel pins the head before it poses the arms, so a fall-flying
    // crossbow hold reads the pinned pitch instead of the saved one.
    let fall_flying = fall_flying_applies(entity) && flag(entity, "FallFlying");
    let head_x = if fall_flying {
        -std::f32::consts::FRAC_PI_4.to_degrees()
    } else {
        pose.pitch
    };
    if fall_flying {
        set_head_rotation(pose, [-head_x, 0.0, 0.0]);
    }
    apply_piglin(entity, data_version, head_x, pose);
    apply_mannequin(entity, data_version, head_x, pose);
    saved_pose::mannequin(entity, family, pose);
    crate::equipment::apply_skeleton_grips(entity, family, variant, pose);
    if crate::equipment::hands_apply(entity) {
        saved_pose::sync_armor(family, pose);
    }
}

/// Top-level NBT keys this module reads for the given entity.
pub(crate) fn consumed_paths(entity: &Entity) -> &'static [&'static str] {
    match entity.id.as_str() {
        "minecraft:armor_stand" => &["Invisible"],
        "minecraft:bogged" => BOGGED_KEYS,
        "minecraft:evoker" | "minecraft:illusioner" => &["SpellTicks"],
        "minecraft:piglin" => PIGLIN_KEYS,
        "minecraft:mannequin" => MANNEQUIN_KEYS,
        _ if fall_flying_applies(entity) => FALL_FLYING_KEYS,
        _ => &[],
    }
}

/// `BoggedModel.setupAnim` hides the mushroom group once `sheared` is saved.
fn apply_bogged(entity: &Entity, pose: &mut ResolvedPose) {
    if entity.id == "minecraft:bogged" && flag(entity, "sheared") {
        pose.hidden_parts.insert("mushrooms".into());
    }
}

/// `VindicatorRenderer$1`, `EvokerRenderer$1` and `IllusionerRenderer$1` gate the
/// item layer on `isAggressive` / `isCastingSpell`. The aggressive flag is a
/// transient mob flag that `Mob` never saves, so only a saved `SpellTicks`
/// counter can open the layer for a spellcaster.
fn apply_illagers(entity: &Entity, variant: &mut Arc<EntityVariant>, pose: &mut ResolvedPose) {
    let casting = integer(entity.data.get("SpellTicks")).is_some_and(|ticks| ticks > 0);
    match entity.id.as_str() {
        "minecraft:evoker" | "minecraft:illusioner" if casting => spellcasting(pose),
        "minecraft:evoker" | "minecraft:illusioner" | "minecraft:vindicator" => {
            crossed_arms(variant, pose)
        }
        _ => {}
    }
}

/// `IllagerModel.setupAnim` for `IllagerArmPose.SPELLCASTING`, evaluated at rest
/// (ageInTicks 0, so `cos(ageInTicks * 0.6662F) * 0.25F` is exactly 0.25 rad).
fn spellcasting(pose: &mut ResolvedPose) {
    pose.hidden_parts.insert("arms".into());
    for name in ["right_arm", "left_arm"] {
        pose.hidden_parts.remove(name);
    }
    let x = -0.25f32.to_degrees();
    let z = 2.356_194_5f32.to_degrees();
    pose.part_rotations.insert("right_arm".into(), [x, 0.0, -z]);
    pose.part_rotations.insert("left_arm".into(), [x, 0.0, z]);
}

/// `IllagerModel.setupAnim` for `IllagerArmPose.CROSSED`: the crossed `arms`
/// group is visible, both single arms are hidden, and no item is drawn.
fn crossed_arms(variant: &mut Arc<EntityVariant>, pose: &mut ResolvedPose) {
    let variant = Arc::make_mut(variant);
    if let VariantModel::Parts(parts) = &mut variant.model {
        parts.attachments.retain(|attachment| {
            !matches!(
                attachment.item_context,
                AttachmentItemContext::ThirdPersonRightHand
                    | AttachmentItemContext::ThirdPersonLeftHand
            )
        });
    }
    pose.hidden_parts.remove("arms");
    for name in ["right_arm", "left_arm"] {
        pose.hidden_parts.insert(name.into());
        clear_part_rotation(pose, name);
    }
}

/// `Piglin.getArmPose` reads saved equipment twice: a loved offhand item wins
/// over everything else. Before 1.21.2, crossbow hold also required the
/// transient aggressive flag; since 1.21.2, saved main-hand charge suffices.
fn apply_piglin(entity: &Entity, data_version: i32, head_x: f32, pose: &mut ResolvedPose) {
    if entity.id != "minecraft:piglin" {
        return;
    }
    // HumanoidModel bobs both arms before PiglinModel changes pitch or yaw.
    for (name, roll) in [("right_arm", -0.1f32), ("left_arm", 0.1f32)] {
        pose.part_rotations
            .entry(name.into())
            .or_insert([0.0, 0.0, roll.to_degrees()]);
    }
    if hand_stack(entity, true).is_some_and(loved_item) {
        admiring_item(entity, pose);
        return;
    }
    if data_version >= 4080
        && hand_stack(entity, false).is_some_and(|stack| charged_crossbow(stack, data_version))
    {
        crossbow_hold(pose, main_hand_right(entity), head_x);
    }
}

/// `PiglinModel.setupAnim` for `PiglinArmPose.ADMIRING_ITEM`. The head rotation
/// replaces the pitch entirely, and the arm opposite the main hand is raised.
fn admiring_item(entity: &Entity, pose: &mut ResolvedPose) {
    set_head_rotation(pose, [-0.5f32.to_degrees(), 0.0, 0.0]);
    let (name, y) = if main_hand_right(entity) {
        ("left_arm", 0.5f32)
    } else {
        ("right_arm", -0.5f32)
    };
    set_arm_pitch_yaw(pose, name, 0.9f32.to_degrees(), y.to_degrees());
}

/// `Mannequin.readAdditionalSaveData` stores the hidden `PlayerModelPart` list
/// that `PlayerModel.setupAnim` turns into overlay visibility, and
/// `AvatarRenderer.getArmPose` resolves each hand from the saved stacks.
fn apply_mannequin(entity: &Entity, data_version: i32, head_x: f32, pose: &mut ResolvedPose) {
    if entity.id != "minecraft:mannequin" {
        return;
    }
    if let Some(NbtValue::List(layers)) = entity.data.get("hidden_layers") {
        for value in &layers.values {
            let NbtValue::String(name) = value else {
                continue;
            };
            if let Some(part) = overlay_part(name) {
                pose.hidden_parts.insert(part.into());
            }
        }
    }
    avatar_arm_poses(entity, data_version, head_x, pose);
}

/// `AvatarRenderer.getArmPose` resolves each hand on its own and then lets a
/// two-handed main-hand pose override the off-hand pose.
fn avatar_arm_poses(entity: &Entity, data_version: i32, head_x: f32, pose: &mut ResolvedPose) {
    let main_right = main_hand_right(entity);
    let main = avatar_hand_pose(hand_stack(entity, false), data_version);
    let offhand = hand_stack(entity, true);
    let mut off = avatar_hand_pose(offhand, data_version);
    if main.two_handed() {
        off = if offhand.is_some() {
            ArmPose::Item
        } else {
            ArmPose::Empty
        };
    }
    let (right, left) = if main_right { (main, off) } else { (off, main) };
    // HumanoidModel.setupAnim order, with the main arm deciding who leads.
    let two_handed = if main_right { left } else { right }.two_handed();
    if main_right != two_handed {
        pose_arm(pose, "left_arm", left, head_x);
        if !left.affects_offhand() {
            pose_arm(pose, "right_arm", right, head_x);
        }
    } else {
        pose_arm(pose, "right_arm", right, head_x);
        if !right.affects_offhand() {
            pose_arm(pose, "left_arm", left, head_x);
        }
    }
}

fn avatar_hand_pose(stack: Option<&NbtValue>, data_version: i32) -> ArmPose {
    let Some(stack) = stack else {
        return ArmPose::Empty;
    };
    if charged_crossbow(stack, data_version) {
        ArmPose::CrossbowHold
    } else {
        ArmPose::Item
    }
}

fn pose_arm(pose: &mut ResolvedPose, arm: &str, arm_pose: ArmPose, head_x: f32) {
    match arm_pose {
        // EMPTY only clears the yaw; the walk cycle is idle for a saved scene.
        ArmPose::Empty => clear_part_rotation(pose, arm),
        // xRot * 0.5F - 0.31415927F at rest, negated for the Y-up model space.
        ArmPose::Item => {
            pose.part_rotations.insert(arm.into(), [18.0, 0.0, 0.0]);
        }
        ArmPose::CrossbowHold => crossbow_hold(pose, arm == "right_arm", head_x),
    }
}

/// `AnimationUtils.animateCrossbowHold`, which swaps the two arms for a
/// left-handed hold. The head yaw is zero for a static saved scene.
fn crossbow_hold(pose: &mut ResolvedPose, right_handed: bool, head_x: f32) {
    let (lead, support) = if right_handed {
        ("right_arm", "left_arm")
    } else {
        ("left_arm", "right_arm")
    };
    let (lead_y, support_y) = if right_handed {
        (-0.3f32, 0.6f32)
    } else {
        (0.3f32, -0.6f32)
    };
    set_arm_pitch_yaw(
        pose,
        lead,
        (std::f32::consts::FRAC_PI_2 - 0.1).to_degrees() - head_x,
        lead_y.to_degrees(),
    );
    set_arm_pitch_yaw(
        pose,
        support,
        1.5f32.to_degrees() - head_x,
        support_y.to_degrees(),
    );
}

fn set_arm_pitch_yaw(pose: &mut ResolvedPose, arm: &str, pitch: f32, yaw: f32) {
    let rotation = pose.part_rotations.entry(arm.into()).or_default();
    rotation[0] = pitch;
    rotation[1] = yaw;
}

/// Only models derived from `HumanoidModel` read the flag: `VillagerModel` and
/// `IllagerModel` extend `EntityModel`, and `ArmorStandArmorModel` overwrites the
/// head from the saved `Pose` compound right after calling its superclass.
fn fall_flying_applies(entity: &Entity) -> bool {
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
            | "minecraft:giant"
            | "minecraft:mannequin"
    )
}

/// Vanilla models assign the head rotation outright, so the saved pitch must
/// stop applying and the armor layers cloned from `head` must follow.
fn set_head_rotation(pose: &mut ResolvedPose, rotation: [f32; 3]) {
    pose.head_part = None;
    pose.part_rotations.insert("head".into(), rotation);
    for (name, value) in pose.part_rotations.iter_mut() {
        if name.starts_with("armor_head_") && name.ends_with("_head") {
            *value = rotation;
        }
    }
}

/// Drop a part rotation together with every armor layer part cloned from it.
fn clear_part_rotation(pose: &mut ResolvedPose, part: &str) {
    let suffix = format!("_{part}");
    pose.part_rotations
        .retain(|name, _| name != part && !(name.starts_with("armor_") && name.ends_with(&suffix)));
}

fn hand_stack(entity: &Entity, offhand: bool) -> Option<&NbtValue> {
    let source = match (entity.data.get("equipment").is_some(), offhand) {
        (true, false) => "equipment.mainhand",
        (true, true) => "equipment.offhand",
        (false, false) => "HandItems[0]",
        (false, true) => "HandItems[1]",
    };
    let path = NbtPath::parse(source).expect("fixed hand path");
    path.get(&entity.data).filter(|value| nonempty_stack(value))
}

fn stack_id(value: &NbtValue) -> Option<&str> {
    let NbtValue::Compound(stack) = value else {
        return None;
    };
    match stack.get("id")? {
        NbtValue::String(id) => Some(id.strip_prefix("minecraft:").unwrap_or(id)),
        _ => None,
    }
}

fn loved_item(value: &NbtValue) -> bool {
    stack_id(value).is_some_and(|id| PIGLIN_LOVED.contains(&id))
}

/// 1.20.1 CrossbowItem.isCharged reads tag.Charged. Since item components
/// (1.20.5), ChargedProjectiles.CODEC stores the charge as an item-template list.
fn charged_crossbow(value: &NbtValue, data_version: i32) -> bool {
    if stack_id(value) != Some("crossbow") {
        return false;
    }
    let NbtValue::Compound(stack) = value else {
        return false;
    };
    if data_version < 3837 {
        return NbtPath::parse("tag.Charged")
            .expect("fixed legacy charge path")
            .get(stack)
            .is_some_and(|value| matches!(value, NbtValue::Byte(value) if *value != 0));
    }
    NbtPath::parse("components.minecraft:charged_projectiles")
        .expect("fixed component path")
        .get(stack)
        .is_some_and(|value| matches!(value, NbtValue::List(list) if !list.values.is_empty()))
}

fn main_hand_right(entity: &Entity) -> bool {
    !(matches!(entity.data.get("LeftHanded"), Some(NbtValue::Byte(value)) if *value != 0)
        || matches!(entity.data.get("main_hand"), Some(NbtValue::String(hand)) if hand == "left"))
}

/// `PlayerModelPart` ids that map onto mannequin overlay parts; the model has no
/// cape geometry, so a hidden cape changes nothing.
fn overlay_part(name: &str) -> Option<&'static str> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "hat" => "hat",
        "jacket" => "jacket",
        "left_sleeve" => "left_sleeve",
        "right_sleeve" => "right_sleeve",
        "left_pants_leg" => "left_pants",
        "right_pants_leg" => "right_pants",
        _ => return None,
    })
}

fn flag(entity: &Entity, key: &str) -> bool {
    matches!(entity.data.get(key), Some(NbtValue::Byte(value)) if *value != 0)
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
