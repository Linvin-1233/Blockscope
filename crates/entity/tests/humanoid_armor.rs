use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

fn stack(id: &str) -> NbtValue {
    NbtValue::Compound(NbtCompound {
        entries: [
            ("id".into(), NbtValue::String(format!("minecraft:{id}"))),
            ("Count".into(), NbtValue::Byte(1)),
            ("count".into(), NbtValue::Int(1)),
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
                        ("head".into(), stack("iron_helmet")),
                        ("chest".into(), stack("iron_chestplate")),
                        ("legs".into(), stack("iron_leggings")),
                        ("feet".into(), stack("iron_boots")),
                    ]
                    .into(),
                }),
            )]
            .into(),
        }
    } else {
        NbtCompound {
            entries: [(
                "ArmorItems".into(),
                NbtValue::List(NbtList::new(
                    NbtTagType::Compound,
                    vec![
                        stack("iron_boots"),
                        stack("iron_leggings"),
                        stack("iron_chestplate"),
                        stack("iron_helmet"),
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
fn count(part: &blockscope_entity::ModelPart) -> usize {
    part.boxes.len() + part.children.iter().map(count).sum::<usize>()
}
#[test]
fn actual_armor_geometry_is_added_with_separate_per_slot_textures() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in ["zombie", "skeleton", "piglin", "armor_stand", "mannequin"] {
        for modern in [false, true] {
            let version = if modern || id == "mannequin" {
                4903
            } else {
                3465
            };
            let resolved = catalog.resolve(&entity(id, modern), version);
            let VariantModel::Parts(parts) = &resolved.variant.model else {
                panic!("parts")
            };
            let ResolvedModel::Parts { family } = resolved.model else {
                panic!("parts")
            };
            assert_eq!(
                parts.textures.iter().filter(|t| t.contains("iron")).count(),
                4,
                "{id} {modern}"
            );
            let armor: Vec<_> = family
                .parts
                .iter()
                .filter(|p| p.name.starts_with("armor_"))
                .collect();
            assert_eq!(armor.len(), 4, "{id} {modern}");
            assert!(armor.iter().map(|p| count(p)).sum::<usize>() >= 9);
            assert!(
                parts
                    .attachments
                    .iter()
                    .all(|a| !a.source.to_string().starts_with("ArmorItems"))
            );
        }
    }
}
#[test]
fn armor_is_scoped_to_the_equipped_slot_and_preserves_pose() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut entity = entity("armor_stand", true);
    entity.data.insert(
        "equipment".into(),
        NbtValue::Compound(NbtCompound {
            entries: [("head".into(), stack("diamond_helmet"))].into(),
        }),
    );
    let resolved = catalog.resolve(&entity, 4903);
    let ResolvedModel::Parts { family } = resolved.model else {
        panic!("parts")
    };
    let armor: Vec<_> = family
        .parts
        .iter()
        .filter(|p| p.name.starts_with("armor_"))
        .collect();
    assert_eq!(armor.len(), 1);
    assert_eq!(armor.iter().map(|p| count(p)).sum::<usize>(), 2);
}
