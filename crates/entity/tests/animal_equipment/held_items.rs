use super::*;

#[test]
fn fox_and_dolphin_held_items_require_nonempty_mainhand_and_panda_flags_are_not_invented() {
    for id in ["fox", "dolphin"] {
        for baby in [false, true] {
            for modern in [false, true] {
                for count in [0, 1, -1] {
                    let hand = stack("cod", count, modern);
                    let fields = if modern {
                        vec![("equipment", compound(&[("mainhand", hand)]))]
                    } else {
                        vec![(
                            "HandItems",
                            NbtValue::List(blockscope_nbt::NbtList::new(
                                blockscope_nbt::NbtTagType::Compound,
                                vec![hand],
                            )),
                        )]
                    };
                    let entity = resolve(id, if baby { -1 } else { 0 }, 4903, &fields);
                    let VariantModel::Parts(parts) = &entity.variant.model else {
                        panic!("parts required")
                    };
                    assert_eq!(
                        parts.attachments.len(),
                        usize::from(count > 0),
                        "{id} baby={baby} modern={modern}"
                    );
                    if count > 0 {
                        assert_eq!(
                            parts.attachments[0].item_context,
                            blockscope_entity::AttachmentItemContext::Ground
                        );
                    }
                }
            }
        }
    }
    let panda = resolve(
        "panda",
        0,
        4903,
        &[
            (
                "equipment",
                compound(&[("mainhand", stack("bamboo", 1, true))]),
            ),
            ("Sitting", NbtValue::Byte(1)),
        ],
    );
    let VariantModel::Parts(parts) = &panda.variant.model else {
        panic!("parts required")
    };
    assert!(
        parts.attachments.is_empty(),
        "Panda.Sitting is not a saved field"
    );
}

#[test]
fn historical_fox_uses_the_release_mainhand_at_its_posed_head() {
    for (version, source, equipment) in [
        (3578, "HandItems[0]", false),
        (4080, "HandItems[0]", false),
        (4189, "HandItems[0]", false),
        (4325, "equipment.mainhand", true),
        (4556, "equipment.mainhand", true),
    ] {
        for has_item in [true, false] {
            let main_count = i32::from(has_item);
            let fox = resolve(
                "fox",
                -24000,
                version,
                &[
                    ("Sleeping", NbtValue::Byte(1)),
                    ("LeftHanded", NbtValue::Byte(1)),
                    (
                        "HandItems",
                        NbtValue::List(blockscope_nbt::NbtList::new(
                            blockscope_nbt::NbtTagType::Compound,
                            vec![
                                stack(
                                    "sweet_berries",
                                    if equipment { 1 } else { main_count },
                                    version >= 3837,
                                ),
                                stack("cod", 1, version >= 3837),
                            ],
                        )),
                    ),
                    (
                        "equipment",
                        compound(&[
                            (
                                "mainhand",
                                stack(
                                    "sweet_berries",
                                    if equipment { main_count } else { 1 },
                                    true,
                                ),
                            ),
                            ("offhand", stack("cod", 1, true)),
                        ]),
                    ),
                ],
            );
            let VariantModel::Parts(parts) = &fox.variant.model else {
                panic!("expected fox model");
            };
            assert_eq!(
                parts.attachments.len(),
                usize::from(has_item),
                "version={version}"
            );
            if let Some(item) = parts.attachments.first() {
                assert_eq!(item.source.to_string(), source);
                assert_eq!(
                    item.item_context,
                    blockscope_entity::AttachmentItemContext::Ground
                );
                assert_eq!(item.transform.rotation, [0.0, -90.0, -90.0]);
                assert_eq!(item.transform.scale, [0.75, -0.75, 0.75]);
                let model = family(&fox);
                let anchor = model
                    .parts
                    .iter()
                    .find(|p| Some(p.name.as_str()) == item.part.as_deref())
                    .unwrap();
                let head = model.parts.iter().find(|p| p.name == "head").unwrap();
                let saved = fox
                    .pose
                    .part_translations
                    .get("head")
                    .copied()
                    .unwrap_or_default();
                assert_eq!(
                    anchor.pivot,
                    std::array::from_fn(|axis| head.pivot[axis] + saved[axis])
                );
            }
        }
    }
}

#[test]
fn dolphin_selects_physical_right_until_1_21_2_then_mainhand_at_the_same_mouth_anchor() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, right_handed_source, left_handed_source, uses_equipment) in [
        (3465, "HandItems[0]", "HandItems[1]", false),
        (3578, "HandItems[0]", "HandItems[1]", false),
        (3955, "HandItems[0]", "HandItems[1]", false),
        (4080, "HandItems[0]", "HandItems[0]", false),
        (4189, "HandItems[0]", "HandItems[0]", false),
        (4325, "equipment.mainhand", "equipment.mainhand", true),
        (4556, "equipment.mainhand", "equipment.mainhand", true),
        (4671, "equipment.mainhand", "equipment.mainhand", true),
        (4903, "equipment.mainhand", "equipment.mainhand", true),
    ] {
        for (left_handed, expected_source) in
            [(false, right_handed_source), (true, left_handed_source)]
        {
            for (main, off) in [(1, 1), (1, 0), (0, 1), (0, 0)] {
                let mut data = NbtCompound::default();
                data.insert("LeftHanded".into(), NbtValue::Byte(i8::from(left_handed)));
                if uses_equipment {
                    data.insert(
                        "equipment".into(),
                        compound(&[
                            ("mainhand", stack("cod", main, true)),
                            ("offhand", stack("salmon", off, true)),
                        ]),
                    );
                } else {
                    data.insert(
                        "HandItems".into(),
                        NbtValue::List(blockscope_nbt::NbtList::new(
                            blockscope_nbt::NbtTagType::Compound,
                            vec![
                                stack("cod", main, version >= 3837),
                                stack("salmon", off, version >= 3837),
                            ],
                        )),
                    );
                }
                let selected_count = if expected_source == "HandItems[1]" {
                    off
                } else {
                    main
                };
                for (pitch, anchor) in [
                    (-30.0, [0.0, 12.0, -12.0]),
                    (0.0, [0.0, 8.0, -16.0]),
                    (30.0, [0.0, 1.6, -14.4]),
                ] {
                    let dolphin = catalog.resolve(
                        &Entity {
                            id: "minecraft:dolphin".into(),
                            local_pos: [0.0; 3],
                            rotation: [0.0, pitch],
                            motion: None,
                            data: data.clone(),
                        },
                        version,
                    );
                    let VariantModel::Parts(parts) = &dolphin.variant.model else {
                        panic!("parts required")
                    };
                    assert_eq!(
                        parts.attachments.len(),
                        selected_count as usize,
                        "version={version} left_handed={left_handed} main={main} off={off}"
                    );
                    if let Some(item) = parts.attachments.first() {
                        assert_eq!(
                            item.source.to_string(),
                            expected_source,
                            "version={version}"
                        );
                        assert_eq!(
                            item.item_context,
                            blockscope_entity::AttachmentItemContext::Ground
                        );
                        assert_eq!(
                            item.part, None,
                            "the animated body must not rotate the item"
                        );
                        assert_eq!(item.transform.rotation, [0.0; 3]);
                        assert_eq!(item.transform.scale, [1.0, -1.0, 1.0]);
                        for (actual, expected) in item.transform.translation.into_iter().zip(anchor)
                        {
                            assert!((actual - expected).abs() < 0.00001, "pitch={pitch}");
                        }
                    }
                }
            }
        }
    }
}
