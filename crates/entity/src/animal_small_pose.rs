use crate::ResolvedPose;
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::collections::BTreeSet;

pub(crate) fn apply(
    entity: &Entity,
    data_version: i32,
    family: &str,
    variant: &str,
    pose: &mut ResolvedPose,
    code_paths: &mut BTreeSet<&'static str>,
) {
    if entity.id != "minecraft:bee"
        || !matches!(data_version, 3463..=4671 | 4786..=5023)
        || !matches!(family, "bee_adult" | "bee_baby")
    {
        return;
    }

    // BeeRenderer uses the squared speed. A missing OnGround loads as false.
    let [x, y, z] = entity.motion.unwrap_or([0.0; 3]);
    code_paths.insert("OnGround");
    let on_ground =
        matches!(entity.data.get("OnGround"), Some(NbtValue::Byte(value)) if *value != 0);
    if on_ground && x * x + y * y + z * z < 1.0e-7 {
        return;
    }

    // Sample BeeModel.setupAnim at tick zero and convert Java's Y-down rotations.
    // The calm bob is skipped when angry; the transient attack roll is not saved.
    let angry = variant.starts_with("angry");
    let baby_model = family == "bee_baby";
    // setupAnim keeps the right wing's baked X rotation on both wings.
    let wing_pitch = if baby_model { -12.5019 } else { 0.0 };
    for (part, rotation) in [
        ("right_wing", [wing_pitch, 0.0, -27.0]),
        ("left_wing", [wing_pitch, 0.0, 27.0]),
        ("front_legs", [if angry { -45.0 } else { -4.5 }, 0.0, 0.0]),
        ("middle_legs", [-45.0, 0.0, 0.0]),
        ("back_legs", [if angry { -45.0 } else { -36.0 }, 0.0, 0.0]),
    ] {
        pose.part_rotations.insert(part.into(), rotation);
    }
    if !angry {
        let pitch = -(0.1 + std::f32::consts::PI * 0.025).to_degrees();
        pose.part_rotations.insert("bone".into(), [pitch, 0.0, 0.0]);
        if !baby_model {
            pose.part_rotations
                .insert("left_antenna".into(), [-5.4, 0.0, 0.0]);
            pose.part_rotations
                .insert("right_antenna".into(), [-5.4, 0.0, 0.0]);
        }
        pose.part_translations
            .insert("bone".into(), [0.0, 0.9, 0.0]);
    }
}
