use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0],
        motion: None,
        data,
    }
}

fn set() -> EntityMaterialSet {
    EntityMaterialSet::open(AssetSource::new()).unwrap()
}

#[test]
fn armor_stand_uses_the_vanilla_armor_stand_texture() {
    let set = set();

    let full = set.resolve(
        &entity("minecraft:armor_stand", NbtCompound::default()),
        4903,
    );
    assert_eq!(full.textures[0].path, "entity/armorstand/armorstand");

    let mut small = NbtCompound::default();
    small.insert("Small".to_string(), NbtValue::Byte(1));
    let small = set.resolve(&entity("minecraft:armor_stand", small), 4903);
    assert_eq!(small.textures[0].path, "entity/armorstand/armorstand");
}

#[test]
fn boats_and_chest_boats_select_their_wood_textures() {
    let set = set();
    let boats = [
        ("acacia_boat", "acacia"),
        ("birch_boat", "birch"),
        ("cherry_boat", "cherry"),
        ("dark_oak_boat", "dark_oak"),
        ("jungle_boat", "jungle"),
        ("mangrove_boat", "mangrove"),
        ("oak_boat", "oak"),
        ("pale_oak_boat", "pale_oak"),
        ("spruce_boat", "spruce"),
        ("bamboo_raft", "bamboo"),
    ];
    for (entity_id, texture) in boats {
        let material = set.resolve(
            &entity(&format!("minecraft:{entity_id}"), NbtCompound::default()),
            4903,
        );
        assert_eq!(
            material.textures[0].path,
            format!("entity/boat/{texture}"),
            "{entity_id}"
        );
    }

    let chest_boats = [
        ("acacia_chest_boat", "acacia"),
        ("birch_chest_boat", "birch"),
        ("cherry_chest_boat", "cherry"),
        ("dark_oak_chest_boat", "dark_oak"),
        ("jungle_chest_boat", "jungle"),
        ("mangrove_chest_boat", "mangrove"),
        ("oak_chest_boat", "oak"),
        ("pale_oak_chest_boat", "pale_oak"),
        ("spruce_chest_boat", "spruce"),
        ("bamboo_chest_raft", "bamboo"),
    ];
    for (entity_id, texture) in chest_boats {
        let material = set.resolve(
            &entity(&format!("minecraft:{entity_id}"), NbtCompound::default()),
            4903,
        );
        assert_eq!(
            material.textures[0].path,
            format!("entity/chest_boat/{texture}"),
            "{entity_id}"
        );
    }
}

#[test]
fn minecarts_use_the_vanilla_minecart_texture() {
    let set = set();
    for entity_id in [
        "minecart",
        "chest_minecart",
        "furnace_minecart",
        "tnt_minecart",
        "hopper_minecart",
        "spawner_minecart",
        "command_block_minecart",
    ] {
        let material = set.resolve(
            &entity(&format!("minecraft:{entity_id}"), NbtCompound::default()),
            4903,
        );
        assert_eq!(
            material.textures[0].path, "entity/minecart/minecart",
            "{entity_id}"
        );
    }
}

#[test]
fn projectiles_use_their_vanilla_textures() {
    let set = set();

    let arrow = set.resolve(&entity("minecraft:arrow", NbtCompound::default()), 4903);
    assert_eq!(arrow.textures[0].path, "entity/projectiles/arrow");

    let spectral = set.resolve(
        &entity("minecraft:spectral_arrow", NbtCompound::default()),
        4903,
    );
    assert_eq!(
        spectral.textures[0].path,
        "entity/projectiles/arrow_spectral"
    );

    let trident = set.resolve(&entity("minecraft:trident", NbtCompound::default()), 4903);
    assert_eq!(trident.textures[0].path, "entity/trident/trident");

    let fangs = set.resolve(
        &entity("minecraft:evoker_fangs", NbtCompound::default()),
        4903,
    );
    assert_eq!(fangs.textures[0].path, "entity/illager/evoker_fangs");
}

#[test]
fn wither_skull_dangerous_variant_uses_the_invulnerable_texture() {
    let set = set();

    let normal = set.resolve(
        &entity("minecraft:wither_skull", NbtCompound::default()),
        4903,
    );
    assert_eq!(normal.textures[0].path, "entity/wither/wither");

    let mut data = NbtCompound::default();
    data.insert("dangerous".to_string(), NbtValue::Byte(1));
    let dangerous = set.resolve(&entity("minecraft:wither_skull", data), 4903);
    assert_eq!(
        dangerous.textures[0].path,
        "entity/wither/wither_invulnerable"
    );
}

#[test]
fn billboard_misc_entities_resolve_their_entity_textures() {
    let set = set();

    let dragon = set.resolve(
        &entity("minecraft:dragon_fireball", NbtCompound::default()),
        4903,
    );
    assert_eq!(
        dragon.textures[0].path,
        "entity/enderdragon/dragon_fireball"
    );

    let hook = set.resolve(
        &entity("minecraft:fishing_bobber", NbtCompound::default()),
        4903,
    );
    assert_eq!(hook.textures[0].path, "entity/fishing/fishing_hook");
}

#[test]
fn thrown_projectiles_have_no_entity_texture_slots() {
    let set = set();
    for entity_id in [
        "snowball",
        "egg",
        "ender_pearl",
        "eye_of_ender",
        "experience_bottle",
        "splash_potion",
        "lingering_potion",
        "fireball",
        "small_fireball",
        "firework_rocket",
    ] {
        let material = set.resolve(
            &entity(&format!("minecraft:{entity_id}"), NbtCompound::default()),
            4903,
        );
        assert!(
            material.textures.is_empty(),
            "{entity_id} renders an item stack, not an entity texture"
        );
    }
}
