use super::*;
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType};

fn compound(fields: impl IntoIterator<Item = (&'static str, NbtValue)>) -> NbtCompound {
    NbtCompound {
        entries: fields.into_iter().map(|(k, v)| (k.into(), v)).collect(),
    }
}

fn stack(item: &str, count: i32) -> NbtValue {
    NbtValue::Compound(compound([
        ("id", NbtValue::String(item.into())),
        ("count", NbtValue::Int(count)),
    ]))
}

#[test]
fn report_keeps_unselected_and_invalid_equine_paths_visible() {
    let catalog = EntityCatalog::builtin().unwrap();
    let entity = Entity {
        id: "minecraft:horse".into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: compound([
            ("SaddleItem", stack("minecraft:saddle", 1)),
            (
                "equipment",
                NbtValue::Compound(compound([
                    (
                        "saddle",
                        NbtValue::Compound(compound([
                            ("id", NbtValue::String("minecraft:saddle".into())),
                            ("count", NbtValue::Int(1)),
                            ("Count", NbtValue::Byte(1)),
                        ])),
                    ),
                    ("body", stack("minecraft:iron_horse_armor", 0)),
                    ("mainhand", stack("minecraft:stick", 1)),
                    (
                        "hidden_fixture_key",
                        NbtValue::String("keep private".into()),
                    ),
                ])),
            ),
            (
                "attributes",
                NbtValue::List(NbtList::new(
                    NbtTagType::Compound,
                    ["minecraft:scale", "minecraft:movement_speed"]
                        .into_iter()
                        .map(|id| {
                            NbtValue::Compound(compound([
                                ("id", NbtValue::String(id.into())),
                                ("base", NbtValue::Double(1.25)),
                            ]))
                        })
                        .collect(),
                )),
            ),
        ]),
    };
    let mut report = AuditReport::default();
    report.record(
        catalog,
        &entity,
        &catalog.resolve(&entity, 4556),
        4556,
        None,
    );
    assert_eq!(
        report
            .unhandled_keys
            .values()
            .map(|gap| gap.key.as_str())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "SaddleItem.count",
            "SaddleItem.id",
            "attributes[1].base",
            "attributes[1].id",
            "equipment.<other>",
            "equipment.body.count",
            "equipment.body.id",
            "equipment.mainhand.count",
            "equipment.mainhand.id",
            "equipment.saddle.Count",
        ])
    );
}

#[test]
fn held_item_audit_follows_the_attachment_selected_by_each_renderer() {
    let catalog = EntityCatalog::builtin().unwrap();
    let data = compound([
        (
            "HandItems",
            NbtValue::List(NbtList::new(
                NbtTagType::Compound,
                vec![stack("minecraft:cod", 1), stack("minecraft:salmon", 1)],
            )),
        ),
        ("LeftHanded", NbtValue::Byte(1)),
    ]);
    for (species, version, gaps) in [
        (
            "fox",
            3578,
            BTreeSet::from(["HandItems[1].count", "HandItems[1].id", "LeftHanded"]),
        ),
        (
            "dolphin",
            3955,
            BTreeSet::from(["HandItems[0].count", "HandItems[0].id"]),
        ),
        (
            "dolphin",
            4080,
            BTreeSet::from(["HandItems[1].count", "HandItems[1].id", "LeftHanded"]),
        ),
    ] {
        let entity = Entity {
            id: format!("minecraft:{species}"),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data: data.clone(),
        };
        let mut report = AuditReport::default();
        report.record(
            catalog,
            &entity,
            &catalog.resolve(&entity, version),
            version,
            None,
        );
        assert_eq!(
            report
                .unhandled_keys
                .values()
                .map(|gap| gap.key.as_str())
                .collect::<BTreeSet<_>>(),
            gaps,
            "{species}/{version}",
        );
    }
}
