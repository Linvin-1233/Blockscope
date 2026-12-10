use blockscope_entity::{EntityCatalog, ResolvedEntity};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

fn resolve(id: &str, baby: bool, fields: &[(&str, NbtValue)]) -> ResolvedEntity {
    let mut data = NbtCompound::default();
    data.insert("Age".into(), NbtValue::Int(if baby { -1 } else { 0 }));
    for (key, value) in fields {
        data.insert((*key).into(), value.clone());
    }
    EntityCatalog::builtin().unwrap().resolve(
        &Entity {
            id: format!("minecraft:{id}"),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data,
        },
        4903,
    )
}

fn rotation(entity: &ResolvedEntity, part: &str, expected: [f32; 3]) {
    let actual = entity
        .pose
        .part_rotations
        .get(part)
        .expect("saved pose rotation");
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 0.001,
            "{part}: {actual:?}"
        );
    }
}

#[test]
fn saved_sitting_wolf_and_cat_use_distinct_adult_and_baby_poses() {
    for baby in [false, true] {
        let wolf = resolve("wolf", baby, &[("Sitting", NbtValue::Byte(1))]);
        rotation(&wolf, "body", [if baby { 45.0 } else { -45.0 }, 0.0, 0.0]);
        rotation(&wolf, "right_hind_leg", [90.0, 0.0, 0.0]);
        let cat = resolve("cat", baby, &[("Sitting", NbtValue::Byte(1))]);
        rotation(&cat, "body", [if baby { 25.0 } else { -45.0 }, 0.0, 0.0]);
    }
}

#[test]
fn saved_sleeping_fox_hides_legs_and_takes_precedence_over_sitting() {
    for baby in [false, true] {
        let fox = resolve(
            "fox",
            baby,
            &[
                ("Sleeping", NbtValue::Byte(1)),
                ("Sitting", NbtValue::Byte(1)),
            ],
        );
        rotation(&fox, "body", [if baby { 10.0 } else { -90.0 }, 0.0, 90.0]);
        for leg in [
            "left_front_leg",
            "right_front_leg",
            "left_hind_leg",
            "right_hind_leg",
        ] {
            assert!(fox.pose.hidden_parts.contains(leg));
        }
        assert!(fox.pose.head_part.is_none());
    }
}

#[test]
fn invalid_or_absent_saved_pose_flags_keep_default_pose() {
    for id in ["wolf", "cat", "fox"] {
        let baseline = resolve(id, false, &[]);
        let invalid = resolve(
            id,
            false,
            &[
                ("Sitting", NbtValue::String("true".into())),
                ("Sleeping", NbtValue::Byte(0)),
            ],
        );
        assert_eq!(baseline.pose, invalid.pose);
    }
}
