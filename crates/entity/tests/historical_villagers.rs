use blockscope_entity::{EntityCatalog, ModelPart, ResolvedEntity, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

const RELEASES: [i32; 16] = [
    3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554, 4556,
];
const BOUNDARIES: [i32; 8] = [3463, 3465, 4671, 4786, 4788, 4790, 4903, 5023];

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

fn drawn_textures(resolved: &ResolvedEntity) -> Vec<&str> {
    fn mark_slots(parts: &[ModelPart], used: &mut [bool]) {
        for part in parts {
            for cuboid in &part.boxes {
                used[cuboid.texture] = true;
            }
            mark_slots(&part.children, used);
        }
    }
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("expected villager texture slots");
    };
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("expected villager parts");
    };
    let mut used = vec![false; parts.textures.len()];
    mark_slots(&family.parts, &mut used);
    parts
        .textures
        .iter()
        .zip(used)
        .filter_map(|(texture, used)| used.then_some(texture.as_str()))
        .collect()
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
            assert_eq!(drawn_textures(&none).len(), 2);
            assert!(drawn_textures(&none)[1].ends_with("/type/snow"));

            let nitwit = catalog.resolve(&villager(species, "snow", "nitwit", 5), version);
            assert_eq!(drawn_textures(&nitwit).len(), 3);
            assert!(drawn_textures(&nitwit)[2].ends_with("/profession/nitwit"));

            for (biome, profession, level, badge, type_has_hat) in [
                ("snow", "minecraft:farmer", 9, "diamond", false),
                ("snow", "butcher", 0, "stone", species == "zombie_villager"),
                ("swamp", "butcher", 3, "gold", true),
                ("snow", "cleric", 2, "iron", true),
            ] {
                let mut entity = villager(species, biome, profession, level);
                let adult = catalog.resolve(&entity, version);
                assert!(drawn_textures(&adult)[3].ends_with(&format!("/profession_level/{badge}")));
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
                assert_eq!(drawn_textures(&child).len(), 2);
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
    let armor_items = NbtValue::List(NbtList::new(
        NbtTagType::Compound,
        vec![NbtValue::Compound(NbtCompound::default()); 3]
            .into_iter()
            .chain([helmet.clone()])
            .collect(),
    ));
    child.data.insert("ArmorItems".into(), armor_items.clone());
    let mut widths = Vec::new();
    let mut expected_widths = Vec::new();
    for (version, armor_texture, expected) in [
        (3578, "models/armor/iron_layer_1", [4.5, 8.0, 7.5, 5.5]),
        (3955, "models/armor/iron_layer_1", [4.5, 8.0, 7.5, 5.5]),
        (
            4080,
            "entity/equipment/humanoid/iron",
            [6.75, 12.0, 7.5, 8.25],
        ),
        (
            4440,
            "entity/equipment/humanoid/iron",
            [6.75, 12.0, 7.5, 8.25],
        ),
        (
            4554,
            "entity/equipment/humanoid/iron",
            [6.75, 12.0, 7.5, 8.25],
        ),
        (
            4556,
            "entity/equipment/humanoid/iron",
            [6.75, 12.0, 7.5, 8.25],
        ),
    ] {
        if version == 4440 {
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
        assert_eq!(
            drawn_textures(&resolved).last().copied(),
            Some(armor_texture)
        );
        let armor = part(&resolved, "armor_head_0_head").unwrap();
        assert_eq!(armor.pivot, head.pivot);
        assert_eq!(armor.scale, head.scale);
        assert_eq!(armor.boxes[0].to[1] - armor.boxes[0].from[1], 8.0);
        widths.push((
            version,
            [
                base_cube_width(&resolved, "hat"),
                base_cube_width(&resolved, "hat_rim"),
                base_cube_width(&resolved, "armor_head_0_head"),
                base_cube_width(&resolved, "armor_head_0_hat"),
            ],
        ));
        expected_widths.push((version, expected.map(Some)));
    }
    assert_eq!(
        widths, expected_widths,
        "scaled hat, brim, helmet and helmet overlay widths"
    );
    for version in [4671, 3463, 3465] {
        if version == 3463 {
            child.data.entries.remove("equipment");
            child.data.insert("ArmorItems".into(), armor_items.clone());
        }
        let resolved = catalog.resolve(&child, version);
        assert_eq!(
            base_cube_width(&resolved, "armor_head_0_hat"),
            Some(if version == 4671 { 8.25 } else { 5.5 }),
            "{version}"
        );
    }
    child.data.insert("ConversionTime".into(), NbtValue::Int(0));
    let curing = catalog.resolve(&child, 4556);
    assert!((curing.pose.yaw - child.rotation[0] - std::f32::consts::PI * 0.4).abs() < 0.001);
}

fn base_cube_width(resolved: &ResolvedEntity, name: &str) -> Option<f32> {
    fn find(parts: &[ModelPart], name: &str, parent_scale: f32) -> Option<f32> {
        parts.iter().find_map(|part| {
            let scale = parent_scale * part.scale[0];
            if part.name == name {
                part.boxes
                    .first()
                    .map(|cube| scale * (cube.to[0] - cube.from[0] + 2.0 * cube.inflate))
            } else {
                find(&part.children, name, scale)
            }
        })
    }
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("expected villager parts");
    };
    find(&family.parts, name, resolved.pose.scale)
}

#[test]
fn saved_babies_use_the_atlas_of_their_release() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in BOUNDARIES {
        for species in ["villager", "zombie_villager"] {
            let mut child = villager(species, "minecraft:desert", "minecraft:farmer", 5);
            if species == "villager" {
                child.data.insert("Age".into(), NbtValue::Int(-24000));
                child.data.insert("IsBaby".into(), NbtValue::Byte(0));
            } else {
                child.data.insert("IsBaby".into(), NbtValue::Byte(1));
            }
            let resolved = catalog.resolve(&child, version);
            let (suffix, type_dir) = if version >= 4786 {
                ("_baby", "baby")
            } else {
                ("", "type")
            };
            assert!(!resolved.version_fallback && !resolved.variant_fallback);
            assert_eq!(resolved.variant.id, "baby", "{species}/{version}");
            assert_eq!(
                drawn_textures(&resolved),
                [
                    format!("entity/{species}/{species}{suffix}"),
                    format!("entity/{species}/{type_dir}/desert"),
                ],
                "{species}/{version}"
            );
            assert!(
                !part(&resolved, "head")
                    .unwrap()
                    .boxes
                    .iter()
                    .any(|b| b.texture == 1)
            );
        }

        let mut importer = villager("villager", "snow", "none", 1);
        importer.data.insert("IsBaby".into(), NbtValue::Byte(1));
        assert_eq!(catalog.resolve(&importer, version).variant.id, "baby");
        importer.data.insert("Age".into(), NbtValue::Int(0));
        assert_eq!(catalog.resolve(&importer, version).variant.id, "default");
    }
}

#[test]
fn adult_profession_and_level_controls_work_at_both_atlas_boundaries() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in BOUNDARIES {
        for species in ["villager", "zombie_villager"] {
            for (profession, level, badge) in [
                ("none", 5, None),
                ("nitwit", 5, None),
                ("farmer", -2, Some("stone")),
                ("farmer", 2, Some("iron")),
                ("farmer", 3, Some("gold")),
                ("farmer", 4, Some("emerald")),
                ("farmer", 20, Some("diamond")),
            ] {
                let adult = villager(species, "minecraft:swamp", profession, level);
                let resolved = catalog.resolve(&adult, version);
                let expected: Vec<_> = [
                    Some(format!("entity/{species}/{species}")),
                    Some(format!("entity/{species}/type/swamp")),
                    (profession != "none")
                        .then(|| format!("entity/{species}/profession/{profession}")),
                    badge.map(|name| format!("entity/{species}/profession_level/{name}")),
                ]
                .into_iter()
                .flatten()
                .collect();
                assert_eq!(
                    drawn_textures(&resolved),
                    expected,
                    "{species}/{profession}/{level}/{version}"
                );
            }
        }
    }
}
