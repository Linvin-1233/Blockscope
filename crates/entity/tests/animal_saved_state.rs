use blockscope_entity::{
    EntityCatalog, ModelFamily, PartsVariant, ResolvedEntity, Tint, VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

const MODERN: i32 = 4903;

fn entity(id: &str, baby: bool, fields: &[(&str, NbtValue)]) -> Entity {
    let mut data = NbtCompound::default();
    data.insert("Age".into(), NbtValue::Int(if baby { -1 } else { 0 }));
    for (key, value) in fields {
        data.insert((*key).into(), value.clone());
    }
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn resolve(id: &str, baby: bool, fields: &[(&str, NbtValue)]) -> ResolvedEntity {
    EntityCatalog::builtin()
        .unwrap()
        .resolve(&entity(id, baby, fields), MODERN)
}

fn parts(resolved: &ResolvedEntity) -> &PartsVariant {
    match &resolved.variant.model {
        VariantModel::Parts(parts) => parts,
        other => panic!("expected a parts variant, got {other:?}"),
    }
}

fn family(resolved: &ResolvedEntity) -> &ModelFamily {
    match &resolved.model {
        blockscope_entity::ResolvedModel::Parts { family } => family,
        other => panic!("expected a parts model, got {other:?}"),
    }
}

fn fixed_tint(parts: &PartsVariant, slot: usize) -> String {
    match parts.texture_tints.get(slot).and_then(Option::as_ref) {
        Some(Tint::Fixed { color }) => color.clone(),
        other => panic!("slot {slot} is not a fixed tint: {other:?}"),
    }
}

fn boxes_with_texture(family: &ModelFamily, entity: &Entity, slot: usize) -> usize {
    fn visit(part: &blockscope_entity::ModelPart, entity: &Entity, slot: usize) -> usize {
        part.boxes
            .iter()
            .filter(|model_box| model_box.texture == slot)
            .filter(|model_box| {
                model_box
                    .visible_when
                    .as_ref()
                    .is_none_or(|predicate| predicate.evaluate(entity))
            })
            .count()
            + part
                .children
                .iter()
                .map(|child| visit(child, entity, slot))
                .sum::<usize>()
    }
    family
        .parts
        .iter()
        .map(|part| visit(part, entity, slot))
        .sum()
}

/// Mirror of `blockscope_material`'s texture selector resolution.
fn selected_texture(parts: &PartsVariant, entity: &Entity, slot: usize) -> Option<String> {
    let selector = parts
        .texture_selectors
        .iter()
        .find(|selector| selector.slot == slot)?;
    let key = selector
        .source
        .get(&entity.data)
        .and_then(|value| match value {
            NbtValue::String(value) => Some(value.clone()),
            other => match selector.mask {
                Some(mask) => {
                    let integer = match other {
                        NbtValue::Byte(value) => i64::from(*value),
                        NbtValue::Short(value) => i64::from(*value),
                        NbtValue::Int(value) => i64::from(*value),
                        NbtValue::Long(value) => *value,
                        _ => return None,
                    };
                    Some(((integer as u64 & mask) >> selector.shift).to_string())
                }
                None => match other {
                    NbtValue::Byte(value) => Some(value.to_string()),
                    NbtValue::Short(value) => Some(value.to_string()),
                    NbtValue::Int(value) => Some(value.to_string()),
                    NbtValue::Long(value) => Some(value.to_string()),
                    _ => None,
                },
            },
        });
    let lookup = |key: &str| {
        selector.cases.get(key).or_else(|| {
            selector
                .cases
                .get(key.strip_prefix("minecraft:").unwrap_or(key))
        })
    };
    key.as_deref()
        .and_then(lookup)
        .cloned()
        .or_else(|| selector.default.clone())
}

fn owner() -> NbtValue {
    NbtValue::List(blockscope_nbt::NbtList::new(
        blockscope_nbt::NbtTagType::Int,
        vec![
            NbtValue::Int(1),
            NbtValue::Int(2),
            NbtValue::Int(3),
            NbtValue::Int(4),
        ],
    ))
}

#[test]
fn saved_anger_selects_the_angry_wolf_texture_and_tame_still_wins() {
    for baby in [false, true] {
        let suffix = if baby { "_baby" } else { "" };
        let wild = resolve("wolf", baby, &[]);
        assert_eq!(
            parts(&wild).textures[0],
            format!("entity/wolf/wolf{suffix}")
        );

        let angry = resolve("wolf", baby, &[("anger_end_time", NbtValue::Long(40))]);
        assert_eq!(
            parts(&angry).textures[0],
            format!("entity/wolf/wolf_angry{suffix}"),
            "a wolf whose saved anger timer has not expired uses the angry coat"
        );

        let legacy_anger = resolve("wolf", baby, &[("AngerTime", NbtValue::Int(40))]);
        assert_eq!(parts(&legacy_anger).textures[0], parts(&angry).textures[0]);

        let calm = resolve("wolf", baby, &[("anger_end_time", NbtValue::Long(0))]);
        assert_eq!(parts(&calm).textures[0], parts(&wild).textures[0]);

        let tame = resolve(
            "wolf",
            baby,
            &[("Owner", owner()), ("anger_end_time", NbtValue::Long(40))],
        );
        assert_eq!(
            parts(&tame).textures[0],
            format!("entity/wolf/wolf_tame{suffix}"),
            "vanilla checks tame before anger"
        );

        let spotted = resolve(
            "wolf",
            baby,
            &[
                ("variant", NbtValue::String("minecraft:spotted".into())),
                ("anger_end_time", NbtValue::Long(40)),
            ],
        );
        assert_eq!(
            parts(&spotted).textures[0],
            format!("entity/wolf/wolf_spotted_angry{suffix}")
        );
    }
}

#[test]
fn collar_tints_use_texture_diffuse_colors_and_default_to_red() {
    let wolf = resolve(
        "wolf",
        false,
        &[("Owner", owner()), ("CollarColor", NbtValue::Int(3))],
    );
    assert_eq!(fixed_tint(parts(&wolf), 1), "3ab3da");

    let default_wolf = resolve("wolf", false, &[("Owner", owner())]);
    assert_eq!(
        fixed_tint(parts(&default_wolf), 1),
        "b02e26",
        "an absent CollarColor falls back to the vanilla red default"
    );

    let cat = resolve(
        "cat",
        false,
        &[("Owner", owner()), ("CollarColor", NbtValue::Int(11))],
    );
    assert_eq!(fixed_tint(parts(&cat), 1), "3c44aa");

    let default_cat = resolve("cat", false, &[("Owner", owner())]);
    assert_eq!(fixed_tint(parts(&default_cat), 1), "b02e26");
}

#[test]
fn sleeping_fox_uses_the_sleep_texture_for_every_variant_and_age() {
    for baby in [false, true] {
        let suffix = if baby { "_baby" } else { "" };
        for (kind, base) in [("red", "entity/fox/fox"), ("snow", "entity/fox/fox_snow")] {
            let awake = resolve("fox", baby, &[("Type", NbtValue::String(kind.into()))]);
            assert_eq!(parts(&awake).textures[0], format!("{base}{suffix}"));

            let asleep = resolve(
                "fox",
                baby,
                &[
                    ("Type", NbtValue::String(kind.into())),
                    ("Sleeping", NbtValue::Byte(1)),
                ],
            );
            assert_eq!(
                parts(&asleep).textures[0],
                format!("{base}_sleep{suffix}"),
                "sleeping foxes swap to the closed-eye coat"
            );
        }
    }
}

#[test]
fn crouching_fox_pose_takes_precedence_over_sleeping_and_sitting() {
    for baby in [false, true] {
        let crouching = resolve(
            "fox",
            baby,
            &[
                ("Crouching", NbtValue::Byte(1)),
                ("Sleeping", NbtValue::Byte(1)),
                ("Sitting", NbtValue::Byte(1)),
            ],
        );
        let expected_body = if baby {
            [-6.0, 2.864789, 0.0]
        } else {
            [-96.0, 2.864789, 0.0]
        };
        let body = crouching
            .pose
            .part_rotations
            .get("body")
            .expect("body rotation");
        for axis in 0..3 {
            assert!(
                (body[axis] - expected_body[axis]).abs() < 0.001,
                "body rotation {body:?}"
            );
        }
        let head_drop = if baby { -0.5 } else { -1.0 };
        let head = crouching
            .pose
            .part_translations
            .get("head")
            .expect("head translation");
        assert!(
            (head[1] - head_drop).abs() < 0.001,
            "head translation {head:?}"
        );
        let body_drop = if baby { -0.166666 } else { -1.0 };
        let body_translation = crouching
            .pose
            .part_translations
            .get("body")
            .expect("body translation");
        assert!(
            (body_translation[1] - body_drop).abs() < 0.001,
            "body translation {body_translation:?}"
        );
        for leg in ["left_front_leg", "right_front_leg"] {
            let rotation = crouching
                .pose
                .part_rotations
                .get(leg)
                .expect("front leg rotation");
            assert!(
                (rotation[2] + 1.432394).abs() < 0.001,
                "{leg}: {rotation:?}"
            );
        }
        for leg in ["left_hind_leg", "right_hind_leg"] {
            let rotation = crouching
                .pose
                .part_rotations
                .get(leg)
                .expect("hind leg rotation");
            assert!(
                (rotation[2] + 2.864789).abs() < 0.001,
                "{leg}: {rotation:?}"
            );
        }
        assert!(
            !crouching.pose.hidden_parts.contains("left_front_leg"),
            "a crouching fox keeps its legs visible"
        );
        assert!(
            crouching.pose.head_part.is_none(),
            "vanilla skips the head look rotation while crouching"
        );
    }
}

#[test]
fn sheep_wool_uses_the_lerped_dye_palette() {
    let white = resolve("sheep", false, &[("Color", NbtValue::Byte(0))]);
    assert_eq!(fixed_tint(parts(&white), 1), "e6e6e6");

    let red = resolve("sheep", false, &[("Color", NbtValue::Byte(14))]);
    assert_eq!(fixed_tint(parts(&red), 1), "84221c");

    let orange = resolve("sheep", false, &[("Color", NbtValue::Byte(1))]);
    assert_eq!(fixed_tint(parts(&orange), 1), "ba6015");

    let missing = resolve("sheep", false, &[]);
    assert_eq!(
        fixed_tint(parts(&missing), 1),
        "e6e6e6",
        "an absent Color uses the vanilla white default"
    );
}

#[test]
fn sheep_wool_undercoat_layer_only_covers_adult_non_white_wool() {
    let white = resolve("sheep", false, &[]);
    assert_eq!(
        parts(&white).textures.len(),
        2,
        "white adults have no undercoat"
    );
    assert_eq!(
        boxes_with_texture(family(&white), &entity("sheep", false, &[]), 1),
        6
    );

    let red = resolve("sheep", false, &[("Color", NbtValue::Byte(14))]);
    assert_eq!(parts(&red).textures.len(), 3);
    assert_eq!(parts(&red).textures[2], "entity/sheep/sheep_wool_undercoat");
    assert_eq!(fixed_tint(parts(&red), 2), "84221c");
    assert_eq!(
        boxes_with_texture(
            family(&red),
            &entity("sheep", false, &[("Color", NbtValue::Byte(14))]),
            2
        ),
        6,
        "the undercoat re-draws the base sheep cuboids"
    );

    let sheared = resolve(
        "sheep",
        false,
        &[
            ("Color", NbtValue::Byte(14)),
            ("Sheared", NbtValue::Byte(1)),
        ],
    );
    assert_eq!(parts(&sheared).textures.len(), 2);
    assert_eq!(
        parts(&sheared).textures[1],
        "entity/sheep/sheep_wool_undercoat"
    );
    assert_eq!(
        boxes_with_texture(
            family(&sheared),
            &entity(
                "sheep",
                false,
                &[
                    ("Color", NbtValue::Byte(14)),
                    ("Sheared", NbtValue::Byte(1))
                ]
            ),
            1
        ),
        6
    );

    let jeb = resolve(
        "sheep",
        false,
        &[("CustomName", NbtValue::String("jeb_".into()))],
    );
    assert_eq!(
        parts(&jeb).textures.len(),
        3,
        "the magic name forces the undercoat even on white wool"
    );

    let baby = resolve("sheep", true, &[("Color", NbtValue::Byte(14))]);
    assert_eq!(
        parts(&baby).textures.len(),
        2,
        "babies never render the undercoat"
    );
}

#[test]
fn trader_llama_carpet_replaces_the_trader_decor() {
    let bare = entity("trader_llama", false, &[]);
    let bare_resolved = resolve("trader_llama", false, &[]);
    assert_eq!(
        selected_texture(parts(&bare_resolved), &bare, 1).as_deref(),
        Some("entity/equipment/llama_body/trader_llama")
    );

    let mut equipment = NbtCompound::default();
    let mut carpet = NbtCompound::default();
    carpet.insert("id".into(), NbtValue::String("minecraft:red_carpet".into()));
    equipment.insert("body".into(), NbtValue::Compound(carpet));
    let carpeted = entity(
        "trader_llama",
        false,
        &[("equipment", NbtValue::Compound(equipment.clone()))],
    );
    let carpeted_resolved = resolve(
        "trader_llama",
        false,
        &[("equipment", NbtValue::Compound(equipment))],
    );
    assert_eq!(
        selected_texture(parts(&carpeted_resolved), &carpeted, 1).as_deref(),
        Some("entity/equipment/llama_body/red"),
        "a carpeted trader llama shows the carpet instead of the trader decor"
    );

    let baby = resolve("trader_llama", true, &[]);
    assert_eq!(
        parts(&baby).textures[1],
        "entity/equipment/llama_body/trader_llama_baby"
    );
}

#[test]
fn llama_without_body_equipment_draws_no_carpet() {
    let bare = entity("llama", false, &[]);
    let bare_resolved = resolve("llama", false, &[]);
    assert_eq!(
        boxes_with_texture(family(&bare_resolved), &bare, 1),
        0,
        "no saved body equipment must mean no carpet geometry"
    );

    let mut equipment = NbtCompound::default();
    let mut carpet = NbtCompound::default();
    carpet.insert(
        "id".into(),
        NbtValue::String("minecraft:blue_carpet".into()),
    );
    equipment.insert("body".into(), NbtValue::Compound(carpet));
    let carpeted = entity(
        "llama",
        false,
        &[("equipment", NbtValue::Compound(equipment.clone()))],
    );
    let carpeted_resolved = resolve(
        "llama",
        false,
        &[("equipment", NbtValue::Compound(equipment))],
    );
    assert_eq!(
        selected_texture(parts(&carpeted_resolved), &carpeted, 1).as_deref(),
        Some("entity/equipment/llama_body/blue")
    );
    assert!(boxes_with_texture(family(&carpeted_resolved), &carpeted, 1) > 0);
}

#[test]
fn animal_state_reports_every_key_it_reads() {
    for (id, expected) in [
        (
            "wolf",
            &[
                "AngerTime",
                "BodyArmorItem",
                "CollarColor",
                "Invisible",
                "Owner",
                "Sitting",
                "anger_end_time",
                "body_armor_item",
                "equipment",
                "variant",
            ][..],
        ),
        ("cat", &["CollarColor", "Invisible", "Owner", "Sitting"][..]),
        (
            "fox",
            &[
                "Crouching",
                "HandItems",
                "Invisible",
                "Sitting",
                "Sleeping",
                "Type",
                "equipment",
            ][..],
        ),
        ("sheep", &["Color", "CustomName", "Invisible"][..]),
        ("cow", &["Invisible"][..]),
    ] {
        let resolved = resolve(id, false, &[]);
        let mut actual: Vec<&str> = resolved.code_paths.iter().copied().collect();
        actual.sort_unstable();
        let mut expected = expected.to_vec();
        expected.sort_unstable();
        assert_eq!(actual, expected, "{id}");
    }
}
