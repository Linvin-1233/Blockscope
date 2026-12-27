use blockscope_entity::{EntityCatalog, ModelPart, ResolvedEntity, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

fn equipped(catalog: &EntityCatalog, id: &str, baby: bool, version: i32) -> ResolvedEntity {
    let mut data = NbtCompound::default();
    if baby {
        data.insert("IsBaby".into(), NbtValue::Byte(1));
    }
    let helmet = NbtValue::Compound(NbtCompound {
        entries: [
            (
                "id".into(),
                NbtValue::String("minecraft:iron_helmet".into()),
            ),
            ("Count".into(), NbtValue::Byte(1)),
            ("count".into(), NbtValue::Int(1)),
        ]
        .into(),
    });
    if version >= 4325 {
        data.insert(
            "equipment".into(),
            NbtValue::Compound(NbtCompound {
                entries: [("head".into(), helmet)].into(),
            }),
        );
    } else {
        data.insert(
            "ArmorItems".into(),
            NbtValue::List(NbtList::new(
                NbtTagType::Compound,
                vec![NbtValue::Compound(NbtCompound::default()); 3]
                    .into_iter()
                    .chain([helmet])
                    .collect(),
            )),
        );
    }
    catalog.resolve(
        &Entity {
            id: format!("minecraft:{id}"),
            local_pos: [0.0; 3],
            rotation: [0.0, 25.0],
            motion: None,
            data,
        },
        version,
    )
}

fn root(entity: &ResolvedEntity) -> &ModelPart {
    let ResolvedModel::Parts { family } = &entity.model else {
        panic!("expected a parts model");
    };
    family
        .parts
        .iter()
        .find(|part| part.name == "armor_head_0_root")
        .expect("equipped helmet model")
}

fn helmet(root: &ModelPart) -> &ModelPart {
    root.children
        .iter()
        .find(|part| part.name == "armor_head_0_head")
        .expect("helmet head")
}

#[test]
fn drowned_helmet_switches_from_legacy_outer_armor_to_separate_helmet_mesh() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, inflate) in [(3578, 0.5), (4080, 0.5), (4554, 1.0), (4671, 1.0)] {
        for baby in [false, true] {
            let entity = equipped(&catalog, "drowned", baby, version);
            let helmet = helmet(root(&entity));
            assert_eq!(helmet.boxes[0].inflate, inflate, "{version} baby={baby}");
            assert_eq!(helmet.scale, [if baby { 0.75 } else { 1.0 }; 3]);
            assert_eq!(entity.pose.part_rotations[&helmet.name][0], -25.0);
            let VariantModel::Parts(model) = &entity.variant.model else {
                panic!("expected parts");
            };
            let texture = if version < 4080 {
                "models/armor/iron_layer_1"
            } else {
                "entity/equipment/humanoid/iron"
            };
            assert_eq!(model.textures[2], texture);
        }
    }
}

#[test]
fn historical_husk_armor_only_applies_the_husk_scale_once() {
    let catalog = EntityCatalog::builtin().unwrap();
    for baby in [false, true] {
        let legacy = equipped(&catalog, "husk", baby, 3955);
        assert_eq!(legacy.pose.scale, 1.0625);
        assert_eq!(root(&legacy).scale, [1.0; 3]);
        assert_eq!(
            helmet(root(&legacy)).pivot[1],
            if baby { 12.0 } else { 24.0 }
        );

        for version in [4671, 4080] {
            let baked = equipped(&catalog, "husk", baby, version);
            assert_eq!(baked.pose.scale, 1.0);
            assert_eq!(root(&baked).scale, [1.0625; 3]);
            let pivot = helmet(root(&baked)).pivot[1];
            let expected = if baby { 13.501 } else { 25.501 };
            assert!(
                (pivot - expected).abs() < 0.00001,
                "{version} baby={baby}: {pivot} != {expected}"
            );
        }
    }
}
