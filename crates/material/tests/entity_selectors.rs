use blockscope_material::{AssetSource, EntityMaterialSet, EntityTexture};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::sync::Arc;

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0],
        motion: None,
        data,
    }
}

fn villager_data(profession: &str, level: i32, baby: bool) -> NbtCompound {
    let mut data = NbtCompound::default();
    if baby {
        data.insert("IsBaby".to_string(), NbtValue::Byte(1));
    }
    let mut villager = NbtCompound::default();
    villager.insert(
        "type".to_string(),
        NbtValue::String("minecraft:desert".to_string()),
    );
    villager.insert(
        "profession".to_string(),
        NbtValue::String(format!("minecraft:{profession}")),
    );
    villager.insert("level".to_string(), NbtValue::Int(level));
    data.insert("VillagerData".to_string(), NbtValue::Compound(villager));
    data
}

fn set() -> EntityMaterialSet {
    EntityMaterialSet::open(AssetSource::new()).unwrap()
}

#[test]
fn villager_selectors_cover_type_profession_and_level_slots() {
    let set = set();
    let material = set.resolve(
        &entity("minecraft:villager", villager_data("librarian", 3, false)),
        4903,
    );

    assert_eq!(material.textures.len(), 4);
    assert_eq!(material.textures[0].path, "entity/villager/villager");
    assert_eq!(material.textures[1].path, "entity/villager/type/desert");
    assert_eq!(
        material.textures[2].path,
        "entity/villager/profession/librarian"
    );
    assert_eq!(
        material.textures[3].path,
        "entity/villager/profession_level/gold"
    );
    assert!(!material.textures[3].optional);
}

#[test]
fn skilled_profession_levels_clamp_to_the_badge_table() {
    let set = set();
    for (level, badge) in [
        (-2, "stone"),
        (0, "stone"),
        (1, "stone"),
        (2, "iron"),
        (3, "gold"),
        (4, "emerald"),
        (5, "diamond"),
        (9, "diamond"),
    ] {
        let material = set.resolve(
            &entity("minecraft:villager", villager_data("farmer", level, false)),
            4903,
        );
        assert_eq!(material.textures.len(), 4, "{level}");
        assert_eq!(
            material.textures[3].path,
            format!("entity/villager/profession_level/{badge}"),
            "{level}"
        );
        assert!(!material.textures[3].optional, "{level}");
    }
}

fn assert_absent_slot(texture: &EntityTexture) {
    assert!(texture.texture.is_none());
    assert!(texture.optional);
    assert!(!texture.missing);
    assert!(texture.path.is_empty());
}

#[test]
fn unassigned_adult_clothing_keeps_optional_slots_without_loading_textures() {
    let set = set();
    for species in ["villager", "zombie_villager"] {
        let id = format!("minecraft:{species}");
        for version in [3465, 4671, 4903] {
            for data in [NbtCompound::default(), villager_data("none", 5, false)] {
                let material = set.resolve(&entity(&id, data), version);
                assert_eq!(material.textures.len(), 4, "{id}/{version}");
                assert_absent_slot(&material.textures[2]);
                assert_absent_slot(&material.textures[3]);
            }

            let nitwit = set.resolve(&entity(&id, villager_data("nitwit", 5, false)), version);
            assert_eq!(nitwit.textures.len(), 4, "{id}/{version}");
            assert_eq!(
                nitwit.textures[2].path,
                format!("entity/{species}/profession/nitwit")
            );
            assert!(!nitwit.textures[2].optional);
            assert_absent_slot(&nitwit.textures[3]);
        }
    }
}

#[test]
fn baby_villagers_only_select_the_type_layer() {
    let set = set();
    let material = set.resolve(
        &entity("minecraft:villager", villager_data("librarian", 3, true)),
        4903,
    );

    assert_eq!(material.textures.len(), 2);
    assert_eq!(material.textures[0].path, "entity/villager/villager_baby");
    assert_eq!(material.textures[1].path, "entity/villager/baby/desert");
}

#[test]
fn zombie_villagers_use_their_own_texture_tree() {
    let set = set();
    let material = set.resolve(
        &entity(
            "minecraft:zombie_villager",
            villager_data("weaponsmith", 5, false),
        ),
        4903,
    );

    assert_eq!(
        material.textures[0].path,
        "entity/zombie_villager/zombie_villager"
    );
    assert_eq!(
        material.textures[1].path,
        "entity/zombie_villager/type/desert"
    );
    assert_eq!(
        material.textures[2].path,
        "entity/zombie_villager/profession/weaponsmith"
    );
    assert_eq!(
        material.textures[3].path,
        "entity/zombie_villager/profession_level/diamond"
    );
}

#[test]
fn zombie_villager_armor_follows_the_optional_clothing_slots() {
    let set = set();
    let mut data = villager_data("none", 5, false);
    let mut helmet = NbtCompound::default();
    helmet.insert(
        "id".into(),
        NbtValue::String("minecraft:iron_helmet".into()),
    );
    let mut equipment = NbtCompound::default();
    equipment.insert("head".into(), NbtValue::Compound(helmet));
    data.insert("equipment".into(), NbtValue::Compound(equipment));
    let material = set.resolve(&entity("minecraft:zombie_villager", data), 4903);

    assert_eq!(material.textures.len(), 5);
    assert_absent_slot(&material.textures[2]);
    assert_absent_slot(&material.textures[3]);
    assert_eq!(material.textures[4].path, "entity/equipment/humanoid/iron");
    assert!(!material.textures[4].optional);
}

#[test]
fn different_professions_do_not_share_material_cache_entries() {
    let set = set();
    let farmer = set.resolve(
        &entity("minecraft:villager", villager_data("farmer", 1, false)),
        4903,
    );
    let librarian = set.resolve(
        &entity("minecraft:villager", villager_data("librarian", 1, false)),
        4903,
    );

    assert!(!Arc::ptr_eq(&farmer, &librarian));
    assert_eq!(farmer.textures[2].path, "entity/villager/profession/farmer");
    assert_eq!(
        librarian.textures[2].path,
        "entity/villager/profession/librarian"
    );
}

#[test]
fn all_villager_selector_cases_resolve_to_jar_paths() {
    let set = set();
    let professions = [
        "armorer",
        "butcher",
        "cartographer",
        "cleric",
        "farmer",
        "fisherman",
        "fletcher",
        "leatherworker",
        "librarian",
        "mason",
        "nitwit",
        "shepherd",
        "toolsmith",
        "weaponsmith",
    ];

    for profession in professions {
        let material = set.resolve(
            &entity("minecraft:villager", villager_data(profession, 1, false)),
            4903,
        );
        assert_eq!(material.textures.len(), 4, "{profession}");
        assert_eq!(
            material.textures[2].path,
            format!("entity/villager/profession/{profession}")
        );
        assert!(!material.textures[2].optional);
    }
}
