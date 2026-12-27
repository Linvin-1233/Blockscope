use blockscope_entity::{EntityCatalog, VariantModel};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

fn stack(id: &str, count: i32) -> NbtValue {
    NbtValue::Compound(NbtCompound {
        entries: [
            ("id".into(), NbtValue::String(id.into())),
            ("Count".into(), NbtValue::Byte(count as i8)),
            ("count".into(), NbtValue::Int(count)),
        ]
        .into(),
    })
}

fn entity(id: &str, modern: bool) -> Entity {
    let data = if modern {
        NbtCompound {
            entries: [(
                "equipment".into(),
                NbtValue::Compound(NbtCompound {
                    entries: [
                        ("mainhand".into(), stack("minecraft:iron_sword", 1)),
                        ("offhand".into(), stack("minecraft:torch", 1)),
                    ]
                    .into(),
                }),
            )]
            .into(),
        }
    } else {
        NbtCompound {
            entries: [(
                "HandItems".into(),
                NbtValue::List(NbtList::new(
                    NbtTagType::Compound,
                    vec![
                        stack("minecraft:iron_sword", 1),
                        stack("minecraft:torch", 1),
                    ],
                )),
            )]
            .into(),
        }
    };
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

#[test]
fn humanoid_hands_are_collected_in_both_saved_equipment_formats() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in [
        "zombie",
        "husk",
        "drowned",
        "skeleton",
        "stray",
        "wither_skeleton",
        "piglin",
        "piglin_brute",
        "pillager",
        "mannequin",
    ] {
        for modern in [false, true] {
            let version = if modern || id == "mannequin" {
                4903
            } else {
                3465
            };
            let resolved = catalog.resolve(&entity(id, modern), version);
            let VariantModel::Parts(parts) = &resolved.variant.model else {
                panic!("parts required")
            };
            assert_eq!(
                parts
                    .attachments
                    .iter()
                    .filter(|a| a
                        .part
                        .as_deref()
                        .is_some_and(|p| p.ends_with("_arm") || p.ends_with("_hand")))
                    .count(),
                2,
                "{id}, modern={modern}"
            );
        }
    }
}

// 1.20.1 HumanoidModel constructor initializes EMPTY; HumanoidMobRenderer
// does not replace it. 1.21.11 hxi.a and 26.2 HumanoidMobRenderer.getArmPose
// also return EMPTY for ordinary items. Only the avatar renderer uses ITEM.
#[test]
fn ordinary_mob_equipment_does_not_replace_the_saved_rest_pose() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3465, 4671, 4903] {
        for id in [
            "skeleton",
            "piglin",
            "piglin_brute",
            "zombie",
            "husk",
            "drowned",
        ] {
            let held = catalog.resolve(&entity(id, version >= 4671), version);
            let mut empty = entity(id, version >= 4671);
            empty.data = NbtCompound::default();
            let rest = catalog.resolve(&empty, version);
            assert_eq!(
                held.pose.part_rotations, rest.pose.part_rotations,
                "{id} {version}"
            );
        }
    }
}

#[test]
fn modern_empty_equipment_suppresses_stale_legacy_stacks() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut entity = entity("zombie", false);
    entity
        .data
        .insert("equipment".into(), NbtValue::Compound(Default::default()));
    let resolved = catalog.resolve(&entity, 4903);
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts required")
    };
    assert!(parts.attachments.is_empty());
}

#[test]
fn invalid_or_zero_count_stacks_never_create_missing_item_attachments() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut entity = entity("zombie", true);
    entity.data.insert(
        "equipment".into(),
        NbtValue::Compound(NbtCompound {
            entries: [
                ("mainhand".into(), stack("minecraft:iron_sword", 0)),
                ("offhand".into(), stack("minecraft:air", 1)),
            ]
            .into(),
        }),
    );
    let resolved = catalog.resolve(&entity, 4903);
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts required")
    };
    assert!(parts.attachments.is_empty());
}
