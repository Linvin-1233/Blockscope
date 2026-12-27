use blockscope_entity::{EntityCatalog, ModelPart, ResolvedEntity, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

const RELEASES: [i32; 16] = [
    3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554, 4556,
];

fn villager(species: &str, biome: &str, profession: &str, level: i32) -> Entity {
    Entity {
        id: format!("minecraft:{species}"),
        local_pos: [0.0; 3],
        rotation: [35.0, 20.0],
        motion: None,
        data: compound([(
            "VillagerData".into(),
            NbtValue::Compound(compound([
                ("type".into(), NbtValue::String(biome.into())),
                ("profession".into(), NbtValue::String(profession.into())),
                ("level".into(), NbtValue::Int(level)),
            ])),
        )]),
    }
}

fn compound<const N: usize>(entries: [(String, NbtValue); N]) -> NbtCompound {
    NbtCompound {
        entries: entries.into_iter().collect(),
    }
}

fn textures(resolved: &ResolvedEntity) -> &[String] {
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("expected villager texture slots");
    };
    &parts.textures
}

fn part<'a>(resolved: &'a ResolvedEntity, name: &str) -> Option<&'a ModelPart> {
    fn find<'a>(parts: &'a [ModelPart], name: &str) -> Option<&'a ModelPart> {
        parts.iter().find_map(|part| {
            if part.name == name {
                Some(part)
            } else {
                find(&part.children, name)
            }
        })
    }
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("expected villager parts");
    };
    find(&family.parts, name)
}

#[test]
fn saved_villager_ages_resolve_without_fallback_in_the_historical_releases() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut living = villager("villager", "snow", "none", 1);
    let mut zombie = villager("zombie_villager", "snow", "none", 1);
    for version in RELEASES {
        for entity in [&living, &zombie] {
            let resolved = catalog.resolve(entity, version);
            assert!(!resolved.version_fallback, "{}/{version}", entity.id);
            assert_eq!(resolved.variant.id, "default", "{}/{version}", entity.id);
        }
        living.data.insert("Age".into(), NbtValue::Int(-1));
        zombie.data.insert("IsBaby".into(), NbtValue::Byte(1));
        for entity in [&living, &zombie] {
            let resolved = catalog.resolve(entity, version);
            assert!(!resolved.variant_fallback, "{}/{version}", entity.id);
            assert_eq!(resolved.variant.id, "baby", "{}/{version}", entity.id);
        }
        living.data.entries.remove("Age");
        zombie.data.entries.remove("IsBaby");
    }
}

#[test]
fn clothing_follows_profession_level_age_and_hat_metadata() {
    let catalog = EntityCatalog::builtin().unwrap();
    for species in ["villager", "zombie_villager"] {
        for version in [3578, 4556] {
            let none = catalog.resolve(&villager(species, "minecraft:snow", "none", 5), version);
            assert_eq!(textures(&none).len(), 2);
            assert!(textures(&none)[1].ends_with("/type/snow"));

            let nitwit = catalog.resolve(&villager(species, "snow", "nitwit", 5), version);
            assert_eq!(textures(&nitwit).len(), 3);
            assert!(textures(&nitwit)[2].ends_with("/profession/nitwit"));

            for (biome, profession, level, badge, type_has_hat) in [
                ("snow", "minecraft:farmer", 9, "diamond", false),
                ("snow", "butcher", 0, "stone", species == "zombie_villager"),
                ("swamp", "butcher", 3, "gold", true),
                ("snow", "cleric", 2, "iron", true),
            ] {
                let mut entity = villager(species, biome, profession, level);
                let adult = catalog.resolve(&entity, version);
                assert!(textures(&adult)[3].ends_with(&format!("/profession_level/{badge}")));
                let hat = part(&adult, "hat").unwrap();
                assert_eq!(hat.boxes.iter().any(|b| b.texture == 1), type_has_hat);
                assert!(hat.boxes.iter().any(|b| b.texture == 2));
                assert_eq!(
                    part(&adult, "head")
                        .unwrap()
                        .boxes
                        .iter()
                        .any(|b| b.texture == 1),
                    type_has_hat,
                    "vanilla suppresses the biome pass for the entire head"
                );
                entity.data.insert(
                    if species == "villager" {
                        "Age"
                    } else {
                        "IsBaby"
                    }
                    .into(),
                    if species == "villager" {
                        NbtValue::Int(-1)
                    } else {
                        NbtValue::Byte(1)
                    },
                );
                let child = catalog.resolve(&entity, version);
                assert_eq!(textures(&child).len(), 2);
                assert_eq!(
                    part(&child, "hat")
                        .unwrap()
                        .boxes
                        .iter()
                        .any(|b| b.texture == 1),
                    type_has_hat
                );
            }
        }
    }
}

#[test]
fn child_geometry_and_armor_preserve_atlas_dimensions_and_saved_rotation() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut child = villager("zombie_villager", "snow", "none", 1);
    child.data.insert("IsBaby".into(), NbtValue::Byte(1));
    let helmet = NbtValue::Compound(compound([
        (
            "id".into(),
            NbtValue::String("minecraft:iron_helmet".into()),
        ),
        ("Count".into(), NbtValue::Byte(1)),
    ]));
    child.data.insert(
        "ArmorItems".into(),
        NbtValue::List(NbtList::new(
            NbtTagType::Compound,
            vec![NbtValue::Compound(NbtCompound::default()); 3]
                .into_iter()
                .chain([helmet.clone()])
                .collect(),
        )),
    );
    for (version, armor_texture, has_armor_hat) in [
        (3578, "models/armor/iron_layer_1", true),
        (4080, "entity/equipment/humanoid/iron", true),
        (4556, "entity/equipment/humanoid/iron", false),
    ] {
        if version == 4556 {
            child.data.entries.remove("ArmorItems");
            child.data.insert(
                "equipment".into(),
                NbtValue::Compound(compound([("head".into(), helmet.clone())])),
            );
        }
        let resolved = catalog.resolve(&child, version);
        assert_eq!([resolved.pose.yaw, resolved.pose.pitch], child.rotation);
        let right_arm = resolved.pose.part_rotations["right_arm"];
        assert!((right_arm[0] - 80.0).abs() < 0.001 && right_arm[1] < 0.0 && right_arm[2] < 0.0);
        let head = part(&resolved, "head").unwrap();
        assert_eq!(head.pivot, [0.0, 12.0, 0.0]);
        assert_eq!(head.scale, [0.75; 3]);
        assert_eq!(head.boxes[0].to[0] - head.boxes[0].from[0], 8.0);
        assert_eq!(textures(&resolved).last().unwrap(), armor_texture);
        let armor = part(&resolved, "armor_head_0_head").unwrap();
        assert_eq!(armor.pivot, head.pivot);
        assert_eq!(armor.scale, head.scale);
        assert_eq!(armor.boxes[0].to[1] - armor.boxes[0].from[1], 8.0);
        assert_eq!(part(&resolved, "armor_head_0_hat").is_some(), has_armor_hat);
    }
    child.data.insert("ConversionTime".into(), NbtValue::Int(0));
    let curing = catalog.resolve(&child, 4556);
    assert!((curing.pose.yaw - child.rotation[0] - std::f32::consts::PI * 0.4).abs() < 0.001);
}
