use super::*;

// LivingEntityRenderer.isBodyVisible hides the model while the layers
// (HumanoidArmorLayer, ItemInHandLayer) are still submitted.
#[test]
fn invisible_armor_stand_hides_the_body_but_keeps_armor_and_hand_items() {
    let catalog = EntityCatalog::builtin().unwrap();
    let data = compound([
        ("Invisible".into(), NbtValue::Byte(1)),
        (
            "equipment".into(),
            equipment([
                ("head", stack("iron_helmet")),
                ("mainhand", stack("iron_sword")),
            ]),
        ),
    ]);
    for version in [LEGACY, MODERN] {
        let resolved = catalog.resolve(&entity("armor_stand", data.clone()), version);
        let ResolvedModel::Parts { family } = &resolved.model else {
            panic!("parts required");
        };
        let VariantModel::Parts(parts) = &resolved.variant.model else {
            panic!("parts required");
        };
        let body: Vec<&str> = family
            .all_part_names()
            .into_iter()
            .filter(|name| !name.starts_with("armor_"))
            .collect();
        assert!(body.len() >= 10, "unexpected armor stand body: {body:?}");
        assert!(resolved.pose.body_hidden, "body hidden at {version}");
        // Invisible must not erase the hand matrices; ShowArms independently
        // controls the wooden arm geometry.
        for name in body {
            if !matches!(name, "right_arm" | "left_arm") {
                assert!(
                    !resolved.pose.hidden_parts.contains(name),
                    "{name} at {version}"
                );
            }
        }
        assert!(
            resolved
                .pose
                .hidden_parts
                .iter()
                .all(|name| !name.starts_with("armor_"))
        );
        assert!(
            family
                .parts
                .iter()
                .any(|part| part.name.starts_with("armor_head_"))
        );
        assert!(
            parts
                .attachments
                .iter()
                .any(|attachment| attachment.part.as_deref() == Some("right_arm"))
        );
    }

    let visible = catalog.resolve(&entity("armor_stand", Default::default()), MODERN);
    assert!(!visible.pose.hidden_parts.contains("body"));
    assert!(!visible.pose.hidden_parts.contains("head"));
}

// ArmorStandArmorModel assigns vanilla X/Y/Z directly. Reflection across Y
// conjugates those rotations to [-X, Y, -Z], including the default poses.
#[test]
fn armor_stand_saved_rotations_convert_x_and_z_for_body_and_armor() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [LEGACY, 4671, MODERN] {
        let mut data = compound([
            ("ShowArms".into(), NbtValue::Byte(1)),
            (
                "Pose".into(),
                NbtValue::Compound(compound([
                    (
                        "Head".into(),
                        NbtValue::List(NbtList::new(
                            NbtTagType::Float,
                            vec![
                                NbtValue::Float(30.0),
                                NbtValue::Float(20.0),
                                NbtValue::Float(-40.0),
                            ],
                        )),
                    ),
                    (
                        "RightArm".into(),
                        NbtValue::List(NbtList::new(
                            NbtTagType::Float,
                            vec![
                                NbtValue::Float(15.0),
                                NbtValue::Float(-25.0),
                                NbtValue::Float(35.0),
                            ],
                        )),
                    ),
                ])),
            ),
        ]);
        data.insert(
            "equipment".into(),
            equipment([
                ("head", stack("iron_helmet")),
                ("chest", stack("iron_chestplate")),
            ]),
        );
        let resolved = catalog.resolve(&entity("armor_stand", data), version);
        close(resolved.pose.part_rotations["head"], [-30.0, 20.0, 40.0]);
        close(
            resolved.pose.part_rotations["right_arm"],
            [-15.0, -25.0, -35.0],
        );
        close(resolved.pose.part_rotations["left_arm"], [10.0, 0.0, 10.0]);
        close(
            resolved.pose.part_rotations["armor_head_0_head"],
            [-30.0, 20.0, 40.0],
        );
        close(
            resolved.pose.part_rotations["armor_chest_0_right_arm"],
            [-15.0, -25.0, -35.0],
        );
    }
}
