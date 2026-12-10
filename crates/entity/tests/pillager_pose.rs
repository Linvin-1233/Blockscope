use blockscope_entity::{EntityCatalog, ResolvedModel};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

fn compound<const N: usize>(entries: [(String, NbtValue); N]) -> NbtCompound {
    NbtCompound {
        entries: entries.into_iter().collect(),
    }
}

fn pillager(data: NbtCompound) -> Entity {
    Entity {
        id: "minecraft:pillager".into(),
        local_pos: [0.0; 3],
        rotation: [37.0, -12.7958],
        motion: None,
        data,
    }
}

fn stack(id: &str, count: i32) -> NbtValue {
    NbtValue::Compound(compound([
        ("id".into(), NbtValue::String(id.into())),
        ("Count".into(), NbtValue::Byte(count as i8)),
        ("count".into(), NbtValue::Int(count)),
    ]))
}

fn equipment(modern: bool, offhand: bool, id: &str, count: i32) -> NbtCompound {
    let empty = NbtValue::Compound(NbtCompound::default());
    let held = stack(id, count);
    if modern {
        compound([(
            "equipment".into(),
            NbtValue::Compound(compound([
                (
                    "mainhand".into(),
                    if offhand { empty.clone() } else { held.clone() },
                ),
                ("offhand".into(), if offhand { held } else { empty }),
            ])),
        )])
    } else {
        compound([(
            "HandItems".into(),
            NbtValue::List(NbtList {
                element_type: NbtTagType::Compound,
                values: if offhand {
                    vec![empty, held]
                } else {
                    vec![held, empty]
                },
            }),
        )])
    }
}

#[test]
fn neutral_pillager_uses_independent_arms_while_other_illagers_stay_crossed() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3465, 4671, 4903, 5023] {
        for id in ["pillager", "vindicator", "evoker", "illusioner"] {
            let mut entity = pillager(Default::default());
            entity.id = format!("minecraft:{id}");
            let resolved = catalog.resolve(&entity, version);
            let ResolvedModel::Parts { family } = resolved.model else {
                panic!("parts required")
            };
            for name in ["right_arm", "left_arm"] {
                assert!(
                    family.parts.iter().any(|p| p.name == name),
                    "missing {name}"
                );
                assert_eq!(resolved.pose.hidden_parts.contains(name), id != "pillager");
            }
            assert_eq!(
                resolved.pose.hidden_parts.contains("arms"),
                id == "pillager"
            );
            assert!(resolved.pose.part_rotations.is_empty());
        }
    }
}

#[test]
fn crossbow_hold_uses_original_angles_and_head_pitch_in_both_equipment_formats() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, modern) in [(3465, false), (4671, true), (4903, true), (5023, true)] {
        for offhand in [false, true] {
            let entity = pillager(equipment(modern, offhand, "minecraft:crossbow", 1));
            let pose = catalog.resolve(&entity, version).pose;
            // IllagerModel always calls animateCrossbowHold with rightHanded=true.
            for (name, raw_x, raw_y) in [
                ("right_arm", -std::f32::consts::FRAC_PI_2 + 0.1, -0.3f32),
                ("left_arm", -1.5, 0.6f32),
            ] {
                let rotation = pose.part_rotations.get(name).expect("crossbow arm pose");
                assert!((rotation[0] - (-raw_x.to_degrees() - entity.rotation[1])).abs() < 0.0001);
                assert!((rotation[1] - raw_y.to_degrees()).abs() < 0.0001);
                assert_eq!(rotation[2], 0.0);
                assert!(!pose.hidden_parts.contains(name));
            }
            assert!(pose.hidden_parts.contains("arms"));
        }
    }
}

#[test]
fn empty_stacks_and_non_crossbows_do_not_raise_pillager_arms() {
    let catalog = EntityCatalog::builtin().unwrap();
    for modern in [false, true] {
        for (id, count) in [("minecraft:crossbow", 0), ("minecraft:bow", 1)] {
            let entity = pillager(equipment(modern, false, id, count));
            let pose = catalog
                .resolve(&entity, if modern { 5023 } else { 3465 })
                .pose;
            assert!(pose.hidden_parts.contains("arms"));
            assert!(pose.part_rotations.is_empty());
        }
    }
}

#[test]
fn modern_equipment_takes_precedence_over_stale_legacy_hand_items() {
    let mut data = equipment(false, false, "minecraft:crossbow", 1);
    data.entries
        .extend(equipment(true, false, "minecraft:air", 1).entries);
    let resolved = EntityCatalog::builtin()
        .unwrap()
        .resolve(&pillager(data), 5023);
    assert!(resolved.pose.part_rotations.is_empty());
}
