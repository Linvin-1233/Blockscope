use blockscope_material::{AssetSource, EntityMaterialSet};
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
fn level_zero_leaves_the_badge_slot_optional() {
    let set = set();
    let material = set.resolve(
        &entity("minecraft:villager", villager_data("farmer", 0, false)),
        4903,
    );

    assert_eq!(material.textures.len(), 4);
    assert!(material.textures[3].texture.is_none());
    assert!(material.textures[3].optional);
    assert!(!material.textures[3].missing);
    assert!(material.textures[3].path.is_empty());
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
        "none",
    ];

    for profession in professions {
        let material = set.resolve(
            &entity("minecraft:villager", villager_data(profession, 1, false)),
            4903,
        );
        let expected = if profession == "none" {
            "nitwit"
        } else {
            profession
        };
        assert_eq!(
            material.textures[2].path,
            format!("entity/villager/profession/{expected}")
        );
    }

    for level in 1..=5 {
        let material = set.resolve(
            &entity("minecraft:villager", villager_data("farmer", level, false)),
            4903,
        );
        assert!(
            material.textures[3]
                .path
                .starts_with("entity/villager/profession_level/")
        );
    }
}
