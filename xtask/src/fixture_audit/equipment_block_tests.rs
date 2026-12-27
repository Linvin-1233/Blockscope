use super::*;
use blockscope_nbt::NbtCompound;

fn compound(fields: &[(&str, NbtValue)]) -> NbtCompound {
    NbtCompound {
        entries: fields
            .iter()
            .map(|(key, value)| ((*key).into(), value.clone()))
            .collect(),
    }
}

#[test]
fn block_equipment_audit_keeps_other_slots_and_stack_components_visible() {
    let catalog = EntityCatalog::builtin().unwrap();
    let stack = NbtValue::Compound(compound(&[
        ("id", NbtValue::String("minecraft:oak_log".into())),
        ("count", NbtValue::Int(1)),
        (
            "components",
            NbtValue::Compound(compound(&[(
                "minecraft:block_state",
                NbtValue::Compound(compound(&[
                    ("axis", NbtValue::String("x".into())),
                    ("private_test_key", NbtValue::String("keep private".into())),
                ])),
            )])),
        ),
    ]));
    for (id, slot, unused_slot) in [
        ("minecraft:sulfur_cube", "body", "saddle"),
        ("minecraft:copper_golem", "saddle", "body"),
    ] {
        let entity = Entity {
            id: id.into(),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data: compound(&[(
                "equipment",
                NbtValue::Compound(compound(&[
                    (slot, stack.clone()),
                    (
                        unused_slot,
                        NbtValue::Compound(compound(&[(
                            "id",
                            NbtValue::String("minecraft:stick".into()),
                        )])),
                    ),
                ])),
            )]),
        };
        let mut report = AuditReport::default();
        report.record(
            catalog,
            &entity,
            &catalog.resolve(&entity, 5023),
            5023,
            None,
        );
        assert_eq!(
            report
                .unhandled_keys
                .values()
                .map(|gap| gap.key.clone())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([
                format!("equipment.{slot}.components.minecraft:block_state.<other>"),
                format!("equipment.{unused_slot}.id"),
            ]),
            "{id}"
        );
    }
}
