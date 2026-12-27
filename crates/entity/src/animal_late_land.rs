use crate::ResolvedPose;
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;

const BAKED_BABIES: i32 = 4080;
const HORN_DEFAULTS: i32 = 4325;
const LEGS: [&str; 4] = [
    "right_front_leg",
    "left_front_leg",
    "right_hind_leg",
    "left_hind_leg",
];

pub(crate) fn version_fallback(entity_id: &str, version: i32) -> Option<bool> {
    let range = match entity_id {
        "minecraft:armadillo" => 3837..=4671,
        "minecraft:fox" | "minecraft:goat" | "minecraft:ocelot" | "minecraft:panda" => 3578..=4556,
        _ => return None,
    };
    range.contains(&version).then_some(!matches!(
        version,
        3578 | 3698
            | 3700
            | 3837
            | 3839
            | 3953
            | 3955
            | 4080
            | 4082
            | 4189
            | 4325
            | 4435
            | 4438
            | 4440
            | 4554
            | 4556
            | 4671
    ))
}

pub(crate) fn apply_pose(
    entity: &Entity,
    version: i32,
    family: &str,
    pose: &mut ResolvedPose,
) -> bool {
    if !(3578..=4556).contains(&version) {
        return false;
    }
    match (entity.id.as_str(), family) {
        ("minecraft:fox", "fox_adult" | "fox_baby") => {
            fox_pose(entity, family == "fox_baby", version, pose);
            true
        }
        ("minecraft:goat", "goat_adult" | "goat_baby") if version < HORN_DEFAULTS => {
            // CompoundTag#getBoolean reads absent horn tags as false before 1.21.5.
            for (key, part) in [("HasLeftHorn", "left_horn"), ("HasRightHorn", "right_horn")] {
                if !flag(entity, key) {
                    pose.hidden_parts.insert(part.into());
                }
            }
            true
        }
        ("minecraft:armadillo", "armadillo_adult" | "armadillo_baby")
            if (3837..=4554).contains(&version) =>
        {
            if family == "armadillo_baby" && version < BAKED_BABIES {
                // AgeableHierarchicalModel's 16.02 px offset at 0.6 scale,
                // compared with the baked root's 9.6064 px offset.
                translate(pose, "__jar_root__", [0.0, -0.0056, 0.0]);
            }
            rotate(pose, "head", [-pose.pitch.clamp(-22.5, 25.0), 0.0, 0.0]);
            pose.head_part = None;
            true
        }
        _ => false,
    }
}

fn fox_pose(entity: &Entity, baby: bool, version: i32, pose: &mut ResolvedPose) {
    let sleeping = flag(entity, "Sleeping");
    let crouching = flag(entity, "Crouching");
    let baby_scale = if baby { 0.5 } else { 1.0 };
    let legacy_baby = baby && version < BAKED_BABIES;
    let head_scale = if legacy_baby { 0.75 } else { baby_scale };

    if crouching {
        // Tick approaches a settled 3 px of crouch. The model's idle sway
        // evaluates cos(0) * 0.01 rad at the static render's zero phase.
        translate(pose, "body", [0.0, -3.0 * baby_scale, 0.0]);
        translate(pose, "head", [0.0, -3.0 * head_scale, 0.0]);
        let sway = 0.01_f32.to_degrees();
        rotate(pose, "body", [-96.0, sway, 0.0]);
        for (leg, roll) in LEGS
            .into_iter()
            .zip([-sway / 2.0, -sway / 2.0, -sway, -sway])
        {
            rotate(pose, leg, [0.0, 0.0, roll]);
        }
        pose.head_part = None;
    } else if sleeping {
        translate(
            pose,
            "body",
            [0.0, -5.0 * baby_scale, if baby { 2.0 } else { 0.0 }],
        );
        rotate(pose, "body", [-90.0, 0.0, 90.0]);
        rotate(pose, "tail", [if baby { 125.0 } else { 150.0 }, 0.0, 0.0]);
        translate(pose, "head", [2.0 * head_scale, -2.99 * head_scale, 0.0]);
        pose.hidden_parts.extend(LEGS.map(str::to_owned));
    } else if flag(entity, "Sitting") {
        translate(pose, "body", [0.0, 7.0 * baby_scale, 3.0 * baby_scale]);
        rotate(pose, "body", [-30.0, 0.0, 0.0]);
        // The baby tail inherits its parent body's scale; only the baked
        // model multiplies its local offset by ageScale a second time.
        let tail_step = if legacy_baby { 1.0 } else { baby_scale };
        translate(pose, "tail", [0.0, 0.0, -tail_step]);
        rotate(pose, "tail", [-45.0, 0.0, 0.0]);
        let head_step = match (baby, legacy_baby) {
            (true, true) => [0.0, 2.625, -0.5625],
            (true, false) => [0.0, 1.75, -0.375],
            _ => [0.0, 6.5, 2.75],
        };
        translate(pose, "head", head_step);
        for leg in &LEGS[..2] {
            rotate(pose, leg, [15.0, 0.0, 0.0]);
        }
        for leg in &LEGS[2..] {
            translate(pose, leg, [0.0, -4.0 * baby_scale, -0.25 * baby_scale]);
            rotate(pose, leg, [75.0, 0.0, 0.0]);
        }
    }

    if sleeping {
        // The renderer applies the sleep head rotation independently, even
        // if the saved crouch flag won the body pose.
        rotate(pose, "head", [0.0, -120.0, -(1.0_f32 / 22.0).to_degrees()]);
        pose.head_part = None;
    }
}

fn flag(entity: &Entity, key: &str) -> bool {
    matches!(entity.data.get(key), Some(NbtValue::Byte(value)) if *value != 0)
}

fn translate(pose: &mut ResolvedPose, part: &str, translation: [f32; 3]) {
    pose.part_translations.insert(part.into(), translation);
}

fn rotate(pose: &mut ResolvedPose, part: &str, rotation: [f32; 3]) {
    pose.part_rotations.insert(part.into(), rotation);
}
