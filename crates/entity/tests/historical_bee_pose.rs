use blockscope_entity::{EntityCatalog, ResolvedEntity};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

fn bee(
    data_version: i32,
    baby: bool,
    angry: bool,
    on_ground: Option<bool>,
    motion: Option<[f64; 3]>,
) -> ResolvedEntity {
    let mut data = NbtCompound::default();
    data.insert("Age".into(), NbtValue::Int(if baby { -24_000 } else { 0 }));
    if data_version >= 4671 {
        data.insert(
            "anger_end_time".into(),
            NbtValue::Long(if angry { 400 } else { -1 }),
        );
    } else {
        data.insert(
            "AngerTime".into(),
            NbtValue::Int(if angry { 200 } else { 0 }),
        );
    }
    if let Some(on_ground) = on_ground {
        data.insert("OnGround".into(), NbtValue::Byte(i8::from(on_ground)));
    }
    let entity = Entity {
        id: "minecraft:bee".into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion,
        data,
    };
    EntityCatalog::builtin()
        .unwrap()
        .resolve(&entity, data_version)
}

#[test]
fn historical_bee_flight_uses_the_zero_frame_for_each_age_and_anger_state() {
    for version in [3463, 3465, 3578, 3955, 4080, 4556, 4671] {
        for baby in [false, true] {
            for angry in [false, true] {
                // Vanilla loads a missing OnGround as false.
                let bee = bee(version, baby, angry, None, None);
                let pose = &bee.pose;
                for (name, rotation) in [
                    ("right_wing", [0.0, 0.0, -27.0]),
                    ("left_wing", [0.0, 0.0, 27.0]),
                    ("middle_legs", [-45.0, 0.0, 0.0]),
                    ("front_legs", [if angry { -45.0 } else { -4.5 }, 0.0, 0.0]),
                    ("back_legs", [if angry { -45.0 } else { -36.0 }, 0.0, 0.0]),
                ] {
                    assert_eq!(
                        pose.part_rotations.get(name),
                        Some(&rotation),
                        "DataVersion {version}, baby={baby}, angry={angry}, part={name}"
                    );
                }
                assert_eq!(pose.scale, if baby { 0.5 } else { 1.0 });
                if angry {
                    assert!(!pose.part_rotations.contains_key("bone"));
                    assert!(!pose.part_translations.contains_key("bone"));
                } else {
                    let bone_pitch = pose.part_rotations["bone"][0];
                    assert!((bone_pitch + 10.229_578).abs() < 0.000_01);
                    assert_eq!(pose.part_translations["bone"], [0.0, 0.9, 0.0]);
                    assert_eq!(pose.part_rotations["left_antenna"], [-5.4, 0.0, 0.0]);
                    assert_eq!(pose.part_rotations["right_antenna"], [-5.4, 0.0, 0.0]);
                }
            }
        }
    }
}

#[test]
fn historical_bee_uses_ground_pose_only_when_grounded_with_negligible_motion() {
    for version in [3463, 3465, 4556, 4671, 4786, 5023] {
        for baby in [false, true] {
            for (on_ground, motion, flying) in [
                (true, None, false),
                (true, Some([0.0002, 0.0002, 0.0]), false),
                (true, Some([0.0002, 0.0002, 0.0002]), true),
                (false, Some([0.0; 3]), true),
            ] {
                let bee = bee(version, baby, false, Some(on_ground), motion);
                assert_eq!(bee.pose.part_rotations.contains_key("right_wing"), flying);
                assert_eq!(bee.pose.part_translations.contains_key("bone"), flying);
            }
        }
    }
}

#[test]
fn spring_bee_flight_keeps_baby_wing_pitch_without_adult_antenna_motion() {
    for version in [4786, 4788, 4790, 4903, 5023] {
        for baby in [false, true] {
            for angry in [false, true] {
                let bee = bee(version, baby, angry, None, Some([0.0; 3]));
                let pose = bee.pose;
                let wing_pitch = if baby { -12.5019 } else { 0.0 };
                assert_eq!(pose.scale, 1.0);
                assert_eq!(pose.part_rotations["right_wing"], [wing_pitch, 0.0, -27.0]);
                assert_eq!(pose.part_rotations["left_wing"], [wing_pitch, 0.0, 27.0]);
                assert_eq!(pose.part_rotations["middle_legs"], [-45.0, 0.0, 0.0]);
                assert_eq!(
                    pose.part_rotations["front_legs"][0],
                    if angry { -45.0 } else { -4.5 }
                );
                assert_eq!(pose.part_translations.contains_key("bone"), !angry);
                assert_eq!(
                    pose.part_rotations.get("left_antenna"),
                    (!baby && !angry).then_some(&[-5.4, 0.0, 0.0])
                );
            }
        }
    }
}
