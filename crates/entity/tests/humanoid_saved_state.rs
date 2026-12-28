//! Regressions for saved humanoid NBT that changes geometry or visibility.
//!
//! Every expectation here is transcribed from the 26.2 client jar; see the
//! comments on each test for the class and method it comes from.

use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

#[path = "humanoid_saved_state/armor_stands.rs"]
mod armor_stands;
#[path = "humanoid_saved_state/mannequin_profiles.rs"]
mod mannequin_profiles;

const MODERN: i32 = 4903;
const LEGACY: i32 = 3465;

fn compound<const N: usize>(entries: [(String, NbtValue); N]) -> NbtCompound {
    NbtCompound {
        entries: entries.into_iter().collect(),
    }
}

fn stack(id: &str) -> NbtValue {
    NbtValue::Compound(compound([
        ("id".into(), NbtValue::String(format!("minecraft:{id}"))),
        ("Count".into(), NbtValue::Byte(1)),
        ("count".into(), NbtValue::Int(1)),
    ]))
}

fn charged_crossbow() -> NbtValue {
    NbtValue::Compound(compound([
        ("id".into(), NbtValue::String("minecraft:crossbow".into())),
        ("count".into(), NbtValue::Int(1)),
        (
            "components".into(),
            NbtValue::Compound(compound([(
                "minecraft:charged_projectiles".into(),
                NbtValue::List(NbtList::new(
                    NbtTagType::Compound,
                    vec![NbtValue::Compound(compound([(
                        "id".into(),
                        NbtValue::String("minecraft:arrow".into()),
                    )]))],
                )),
            )])),
        ),
    ]))
}

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn equipment(entries: [(&str, NbtValue); 2]) -> NbtValue {
    NbtValue::Compound(compound(
        entries.map(|(slot, value)| (slot.to_string(), value)),
    ))
}

fn close(actual: [f32; 3], expected: [f32; 3]) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 1e-3,
            "axis {axis}: {actual:?} != {expected:?}"
        );
    }
}

// BoggedModel.setupAnim sets mushrooms.visible = !isSheared.
#[test]
fn sheared_bogged_drops_the_mushroom_cluster() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (sheared, hidden) in [(NbtValue::Byte(1), true), (NbtValue::Byte(0), false)] {
        let data = compound([("sheared".into(), sheared)]);
        let resolved = catalog.resolve(&entity("bogged", data), MODERN);
        assert_eq!(resolved.pose.hidden_parts.contains("mushrooms"), hidden);
        assert!(!resolved.pose.hidden_parts.contains("head"));
    }
}

// IllagerModel.setupAnim with IllagerArmPose.SPELLCASTING at rest (ageInTicks 0).
#[test]
fn spell_ticks_switch_spellcasters_to_the_casting_pose_and_reveal_items() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in ["evoker", "illusioner"] {
        let data = compound([
            ("SpellTicks".into(), NbtValue::Int(20)),
            (
                "equipment".into(),
                equipment([
                    ("mainhand", stack("totem_of_undying")),
                    ("offhand", stack("air")),
                ]),
            ),
        ]);
        let resolved = catalog.resolve(&entity(id, data), MODERN);
        assert!(resolved.pose.hidden_parts.contains("arms"), "{id}");
        for name in ["right_arm", "left_arm"] {
            assert!(!resolved.pose.hidden_parts.contains(name), "{id} {name}");
        }
        close(
            resolved.pose.part_rotations["right_arm"],
            [-0.25f32.to_degrees(), 0.0, -2.356_194_5f32.to_degrees()],
        );
        close(
            resolved.pose.part_rotations["left_arm"],
            [-0.25f32.to_degrees(), 0.0, 2.356_194_5f32.to_degrees()],
        );
        let VariantModel::Parts(parts) = &resolved.variant.model else {
            panic!("parts required");
        };
        assert!(
            parts
                .attachments
                .iter()
                .any(|attachment| attachment.part.as_deref() == Some("right_arm")),
            "{id} keeps the item layer while casting"
        );
    }
}

// VindicatorRenderer$1 and EvokerRenderer$1 only submit ItemInHandLayer while
// isAggressive / isCastingSpell is set; neither flag is saved.
#[test]
fn idle_spellcasters_and_vindicators_stay_crossed_without_hand_items() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in ["vindicator", "evoker", "illusioner"] {
        for version in [LEGACY, MODERN] {
            let data = compound([
                ("SpellTicks".into(), NbtValue::Int(0)),
                (
                    "equipment".into(),
                    equipment([("mainhand", stack("iron_axe")), ("offhand", stack("air"))]),
                ),
            ]);
            let resolved = catalog.resolve(&entity(id, data), version);
            let VariantModel::Parts(parts) = &resolved.variant.model else {
                panic!("parts required");
            };
            assert!(
                parts.attachments.is_empty(),
                "{id} {version} must not draw hand items"
            );
            assert!(!resolved.pose.hidden_parts.contains("arms"), "{id}");
            for name in ["right_arm", "left_arm"] {
                assert!(resolved.pose.hidden_parts.contains(name), "{id} {name}");
                assert!(
                    !resolved.pose.part_rotations.contains_key(name),
                    "{id} {name} must keep the model pose"
                );
            }
        }
    }
}

// Piglin.getArmPose returns ADMIRING_ITEM when the offhand stack is in
// minecraft:piglin_loved; PiglinModel then overwrites head and one arm.
#[test]
fn piglin_admires_a_loved_offhand_item() {
    let catalog = EntityCatalog::builtin().unwrap();
    let data = compound([(
        "equipment".into(),
        equipment([("mainhand", stack("air")), ("offhand", stack("gold_ingot"))]),
    )]);
    let resolved = catalog.resolve(&entity("piglin", data), MODERN);
    assert_eq!(resolved.pose.head_part, None);
    close(
        resolved.pose.part_rotations["head"],
        [-0.5f32.to_degrees(), 0.0, 0.0],
    );
    close(
        resolved.pose.part_rotations["left_arm"],
        [
            0.9f32.to_degrees(),
            0.5f32.to_degrees(),
            0.1f32.to_degrees(),
        ],
    );
    close(
        resolved.pose.part_rotations["right_arm"],
        [0.0, 0.0, -0.1f32.to_degrees()],
    );

    let plain = catalog.resolve(
        &entity(
            "piglin",
            compound([(
                "equipment".into(),
                equipment([("mainhand", stack("air")), ("offhand", stack("stone"))]),
            )]),
        ),
        MODERN,
    );
    assert_eq!(plain.pose.head_part.as_deref(), Some("head"));
    assert!(!plain.pose.part_rotations.contains_key("head"));
}

// Piglin.getArmPose returns CROSSBOW_HOLD for a charged crossbow in the main hand.
#[test]
fn piglin_holds_a_charged_crossbow() {
    let catalog = EntityCatalog::builtin().unwrap();
    let data = compound([(
        "equipment".into(),
        equipment([("mainhand", charged_crossbow()), ("offhand", stack("air"))]),
    )]);
    let resolved = catalog.resolve(&entity("piglin", data), MODERN);
    close(
        resolved.pose.part_rotations["right_arm"],
        [
            (std::f32::consts::FRAC_PI_2 - 0.1).to_degrees(),
            -0.3f32.to_degrees(),
            -0.1f32.to_degrees(),
        ],
    );
    close(
        resolved.pose.part_rotations["left_arm"],
        [
            1.5f32.to_degrees(),
            0.6f32.to_degrees(),
            0.1f32.to_degrees(),
        ],
    );

    let uncharged = catalog.resolve(
        &entity(
            "piglin",
            compound([(
                "equipment".into(),
                equipment([("mainhand", stack("crossbow")), ("offhand", stack("air"))]),
            )]),
        ),
        MODERN,
    );
    close(
        uncharged.pose.part_rotations["left_arm"],
        [0.0, 0.0, 0.1f32.to_degrees()],
    );
}

// 1.21.2 removed the live aggression requirement and instead checks the
// charged main-hand stack. 1.21.1 already stores charge as a component.
#[test]
fn saved_charge_only_raises_the_piglin_crossbow_starting_in_1_21_2() {
    let catalog = EntityCatalog::builtin().unwrap();
    let legacy_crossbow = NbtValue::Compound(compound([
        ("id".into(), NbtValue::String("minecraft:crossbow".into())),
        ("Count".into(), NbtValue::Byte(1)),
        (
            "tag".into(),
            NbtValue::Compound(compound([("Charged".into(), NbtValue::Byte(1))])),
        ),
    ]));
    let data = compound([(
        "HandItems".into(),
        NbtValue::List(NbtList::new(
            NbtTagType::Compound,
            vec![legacy_crossbow, stack("air")],
        )),
    )]);
    for version in [LEGACY, 4080, 4671, MODERN] {
        let stale_tag = catalog.resolve(&entity("piglin", data.clone()), version);
        close(
            stale_tag.pose.part_rotations["right_arm"],
            [0.0, 0.0, -0.1f32.to_degrees()],
        );
    }
    for version in [3955, 4080] {
        let data = compound([(
            "HandItems".into(),
            NbtValue::List(NbtList::new(
                NbtTagType::Compound,
                vec![charged_crossbow(), stack("air")],
            )),
        )]);
        let component = catalog.resolve(&entity("piglin", data), version);
        close(
            component.pose.part_rotations["right_arm"],
            if version == 4080 {
                [
                    (std::f32::consts::FRAC_PI_2 - 0.1).to_degrees(),
                    -0.3f32.to_degrees(),
                    -0.1f32.to_degrees(),
                ]
            } else {
                [0.0, 0.0, -0.1f32.to_degrees()]
            },
        );
    }
}

// Mannequin.readAdditionalSaveData stores the hidden PlayerModelPart list;
// PlayerModel.setupAnim hides the matching overlay parts.
#[test]
fn mannequin_hidden_layers_hide_the_matching_overlay_parts() {
    let catalog = EntityCatalog::builtin().unwrap();
    let names = [
        "hat",
        "jacket",
        "left_sleeve",
        "right_sleeve",
        "left_pants_leg",
        "right_pants_leg",
        "cape",
    ];
    let data = compound([(
        "hidden_layers".into(),
        NbtValue::List(NbtList::new(
            NbtTagType::String,
            names
                .iter()
                .map(|name| NbtValue::String((*name).to_string()))
                .collect(),
        )),
    )]);
    let resolved = catalog.resolve(&entity("mannequin", data), MODERN);
    for (layer, part) in [
        ("hat", "hat"),
        ("jacket", "jacket"),
        ("left_sleeve", "left_sleeve"),
        ("right_sleeve", "right_sleeve"),
        ("left_pants_leg", "left_pants"),
        ("right_pants_leg", "right_pants"),
    ] {
        assert!(
            resolved.pose.hidden_parts.contains(part),
            "{layer} must hide {part}"
        );
    }
    for part in [
        "head",
        "body",
        "right_arm",
        "left_arm",
        "right_leg",
        "left_leg",
    ] {
        assert!(!resolved.pose.hidden_parts.contains(part), "{part}");
    }

    let shown = catalog.resolve(&entity("mannequin", Default::default()), MODERN);
    assert!(shown.pose.hidden_parts.is_empty());
}

// AvatarRenderer.getArmPose returns CROSSBOW_HOLD for a charged crossbow and
// lets the two-handed main-hand pose override the off-hand pose.
#[test]
fn mannequin_holds_a_charged_crossbow_and_keeps_the_offhand_item_pose() {
    let catalog = EntityCatalog::builtin().unwrap();
    let data = compound([(
        "equipment".into(),
        equipment([
            ("mainhand", charged_crossbow()),
            ("offhand", stack("torch")),
        ]),
    )]);
    let resolved = catalog.resolve(&entity("mannequin", data.clone()), MODERN);
    close(
        resolved.pose.part_rotations["right_arm"],
        [
            (std::f32::consts::FRAC_PI_2 - 0.1).to_degrees(),
            -0.3f32.to_degrees(),
            0.0,
        ],
    );
    close(
        resolved.pose.part_rotations["left_arm"],
        [1.5f32.to_degrees(), 0.6f32.to_degrees(), 0.0],
    );

    // A left-handed mannequin mirrors the hold onto the other arm.
    let mut left = data;
    left.insert("main_hand".into(), NbtValue::String("left".into()));
    let resolved = catalog.resolve(&entity("mannequin", left), MODERN);
    close(
        resolved.pose.part_rotations["left_arm"],
        [
            (std::f32::consts::FRAC_PI_2 - 0.1).to_degrees(),
            0.3f32.to_degrees(),
            0.0,
        ],
    );
    close(
        resolved.pose.part_rotations["right_arm"],
        [1.5f32.to_degrees(), -0.6f32.to_degrees(), 0.0],
    );
}

// HumanoidModel.setupAnim pins the head pitch before it poses the arms, and
// PiglinModel.setupAnim runs afterwards and overwrites the head again.
#[test]
fn fall_flying_pins_the_head_pitch_for_humanoid_models() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in [
        "zombie",
        "husk",
        "drowned",
        "zombie_villager",
        "zombified_piglin",
        "skeleton",
        "stray",
        "bogged",
        "parched",
        "wither_skeleton",
        "piglin",
        "piglin_brute",
        "giant",
        "mannequin",
    ] {
        let mut data = compound([("FallFlying".into(), NbtValue::Byte(1))]);
        data.insert(
            "equipment".into(),
            equipment([("head", stack("iron_helmet")), ("mainhand", stack("air"))]),
        );
        let resolved = catalog.resolve(&entity(id, data), MODERN);
        assert_eq!(resolved.pose.head_part, None, "{id}");
        close(
            resolved.pose.part_rotations["head"],
            [std::f32::consts::FRAC_PI_4.to_degrees(), 0.0, 0.0],
        );
    }

    // VillagerModel and IllagerModel extend EntityModel, and ArmorStandArmorModel
    // overwrites the head from the saved Pose compound, so none of them react.
    for id in [
        "villager",
        "wandering_trader",
        "pillager",
        "evoker",
        "armor_stand",
    ] {
        let resolved = catalog.resolve(
            &entity(id, compound([("FallFlying".into(), NbtValue::Byte(1))])),
            MODERN,
        );
        let head = resolved
            .pose
            .part_rotations
            .get("head")
            .copied()
            .unwrap_or([0.0; 3]);
        assert!(
            (head[0] - std::f32::consts::FRAC_PI_4.to_degrees()).abs() > 1.0,
            "{id} must not pin the head pitch"
        );
    }
}

#[test]
fn fall_flying_feeds_the_pinned_pitch_into_the_crossbow_hold() {
    let catalog = EntityCatalog::builtin().unwrap();
    let data = compound([
        ("FallFlying".into(), NbtValue::Byte(1)),
        (
            "equipment".into(),
            equipment([("mainhand", charged_crossbow()), ("offhand", stack("air"))]),
        ),
    ]);
    for id in ["mannequin", "piglin"] {
        let resolved = catalog.resolve(&entity(id, data.clone()), MODERN);
        let roll = if id == "piglin" {
            0.1f32.to_degrees()
        } else {
            0.0
        };
        close(
            resolved.pose.part_rotations["right_arm"],
            [
                (std::f32::consts::FRAC_PI_2 - 0.1).to_degrees()
                    + std::f32::consts::FRAC_PI_4.to_degrees(),
                -0.3f32.to_degrees(),
                -roll,
            ],
        );
        close(
            resolved.pose.part_rotations["left_arm"],
            [
                1.5f32.to_degrees() + std::f32::consts::FRAC_PI_4.to_degrees(),
                0.6f32.to_degrees(),
                roll,
            ],
        );
    }

    // PiglinModel runs after HumanoidModel, so admiring an item wins the head.
    let admiring = compound([
        ("FallFlying".into(), NbtValue::Byte(1)),
        (
            "equipment".into(),
            equipment([("mainhand", stack("air")), ("offhand", stack("gold_ingot"))]),
        ),
    ]);
    let resolved = catalog.resolve(&entity("piglin", admiring), MODERN);
    close(
        resolved.pose.part_rotations["head"],
        [-0.5f32.to_degrees(), 0.0, 0.0],
    );
}

#[test]
fn mannequin_crouching_offsets_body_equipment_and_arms_after_item_pose() {
    let catalog = EntityCatalog::builtin().unwrap();
    let data = compound([
        ("pose".into(), NbtValue::String("crouching".into())),
        (
            "equipment".into(),
            equipment([
                ("mainhand", stack("torch")),
                ("chest", stack("iron_chestplate")),
            ]),
        ),
    ]);
    let resolved = catalog.resolve(&entity("mannequin", data), MODERN);
    close(
        resolved.pose.part_rotations["body"],
        [-0.5f32.to_degrees(), 0.0, 0.0],
    );
    close(
        resolved.pose.part_rotations["right_arm"],
        [18.0 - 0.4f32.to_degrees(), 0.0, 0.0],
    );
    close(
        resolved.pose.part_rotations["armor_chest_0_right_arm"],
        [18.0 - 0.4f32.to_degrees(), 0.0, 0.0],
    );
    close(resolved.pose.part_translations["head"], [0.0, -4.2, 0.0]);
    close(
        resolved.pose.part_translations["armor_chest_0_body"],
        [0.0, -3.2, 0.0],
    );
    let ResolvedModel::Parts { family } = resolved.model else {
        panic!("parts")
    };
    assert_eq!(family.translation, [0.0, -0.125, 0.0]);
}

#[test]
fn reported_code_paths_match_the_keys_this_module_reads() {
    let catalog = EntityCatalog::builtin().unwrap();
    let cases: [(&str, &[&str], &[&str]); 7] = [
        (
            "armor_stand",
            &["Invisible"],
            &["Marker", "DisabledSlots", "FallFlying"],
        ),
        (
            "bogged",
            &["sheared", "FallFlying"],
            &["StrayConversionTime"],
        ),
        ("evoker", &["SpellTicks"], &["Johnny", "FallFlying"]),
        (
            "illusioner",
            &["SpellTicks"],
            &["PatrolLeader", "FallFlying"],
        ),
        ("vindicator", &[], &["Johnny", "PatrolLeader", "FallFlying"]),
        (
            "piglin",
            &[
                "HandItems",
                "equipment",
                "LeftHanded",
                "main_hand",
                "FallFlying",
            ],
            &["CannotHunt"],
        ),
        (
            "mannequin",
            &[
                "hidden_layers",
                "HandItems",
                "equipment",
                "FallFlying",
                "profile",
                "pose",
            ],
            &[],
        ),
    ];
    for (id, expected, absent) in cases {
        let resolved = catalog.resolve(&entity(id, Default::default()), MODERN);
        for key in expected {
            assert!(resolved.code_paths.contains(key), "{id} must report {key}");
        }
        for key in absent {
            assert!(
                !resolved.code_paths.contains(key),
                "{id} must not report {key}"
            );
        }
    }
    let zombie = catalog.resolve(&entity("zombie", Default::default()), MODERN);
    assert!(zombie.code_paths.contains("FallFlying"));
}
