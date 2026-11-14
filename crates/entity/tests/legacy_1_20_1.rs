use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

const FIXTURE_IDS: &[&str] = &[
    "minecraft:allay",
    "minecraft:area_effect_cloud",
    "minecraft:armor_stand",
    "minecraft:arrow",
    "minecraft:axolotl",
    "minecraft:bat",
    "minecraft:bee",
    "minecraft:blaze",
    "minecraft:block_display",
    "minecraft:boat",
    "minecraft:camel",
    "minecraft:cat",
    "minecraft:cave_spider",
    "minecraft:chest_boat",
    "minecraft:chest_minecart",
    "minecraft:chicken",
    "minecraft:cod",
    "minecraft:command_block_minecart",
    "minecraft:cow",
    "minecraft:creeper",
    "minecraft:dolphin",
    "minecraft:donkey",
    "minecraft:dragon_fireball",
    "minecraft:drowned",
    "minecraft:egg",
    "minecraft:elder_guardian",
    "minecraft:end_crystal",
    "minecraft:ender_dragon",
    "minecraft:ender_pearl",
    "minecraft:enderman",
    "minecraft:endermite",
    "minecraft:evoker",
    "minecraft:evoker_fangs",
    "minecraft:experience_bottle",
    "minecraft:experience_orb",
    "minecraft:eye_of_ender",
    "minecraft:falling_block",
    "minecraft:fireball",
    "minecraft:firework_rocket",
    "minecraft:fishing_bobber",
    "minecraft:fox",
    "minecraft:frog",
    "minecraft:furnace_minecart",
    "minecraft:ghast",
    "minecraft:giant",
    "minecraft:glow_item_frame",
    "minecraft:glow_squid",
    "minecraft:goat",
    "minecraft:guardian",
    "minecraft:hoglin",
    "minecraft:hopper_minecart",
    "minecraft:horse",
    "minecraft:husk",
    "minecraft:illusioner",
    "minecraft:interaction",
    "minecraft:iron_golem",
    "minecraft:item",
    "minecraft:item_display",
    "minecraft:item_frame",
    "minecraft:leash_knot",
    "minecraft:lightning_bolt",
    "minecraft:llama",
    "minecraft:llama_spit",
    "minecraft:magma_cube",
    "minecraft:marker",
    "minecraft:minecart",
    "minecraft:mooshroom",
    "minecraft:mule",
    "minecraft:ocelot",
    "minecraft:painting",
    "minecraft:panda",
    "minecraft:parrot",
    "minecraft:phantom",
    "minecraft:pig",
    "minecraft:piglin",
    "minecraft:piglin_brute",
    "minecraft:pillager",
    "minecraft:player",
    "minecraft:polar_bear",
    "minecraft:potion",
    "minecraft:pufferfish",
    "minecraft:rabbit",
    "minecraft:ravager",
    "minecraft:salmon",
    "minecraft:sheep",
    "minecraft:shulker",
    "minecraft:shulker_bullet",
    "minecraft:silverfish",
    "minecraft:skeleton",
    "minecraft:skeleton_horse",
    "minecraft:slime",
    "minecraft:small_fireball",
    "minecraft:sniffer",
    "minecraft:snow_golem",
    "minecraft:snowball",
    "minecraft:spawner_minecart",
    "minecraft:spectral_arrow",
    "minecraft:spider",
    "minecraft:squid",
    "minecraft:stray",
    "minecraft:strider",
    "minecraft:tadpole",
    "minecraft:text_display",
    "minecraft:tnt",
    "minecraft:tnt_minecart",
    "minecraft:trader_llama",
    "minecraft:trident",
    "minecraft:tropical_fish",
    "minecraft:turtle",
    "minecraft:vex",
    "minecraft:villager",
    "minecraft:vindicator",
    "minecraft:wandering_trader",
    "minecraft:warden",
    "minecraft:witch",
    "minecraft:wither",
    "minecraft:wither_skeleton",
    "minecraft:wither_skull",
    "minecraft:wolf",
    "minecraft:zoglin",
    "minecraft:zombie",
    "minecraft:zombie_horse",
    "minecraft:zombie_villager",
    "minecraft:zombified_piglin",
];

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0],
        motion: None,
        data,
    }
}

fn parts(resolved: &blockscope_entity::ResolvedEntity) -> &blockscope_entity::PartsVariant {
    match &resolved.variant.model {
        VariantModel::Parts(parts) => parts,
        _ => panic!("expected parts model for {}", resolved.entity_type.id),
    }
}

#[test]
fn all_fixture_ids_except_player_are_known_at_1_20_1() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in FIXTURE_IDS {
        let resolved = catalog.resolve(&entity(id, NbtCompound::default()), 3465);
        if *id == "minecraft:player" {
            assert!(
                !resolved.known,
                "player is intentionally outside the registry"
            );
        } else {
            assert!(resolved.known, "{id} must resolve at data version 3465");
        }
    }
}

#[test]
fn legacy_boat_ids_select_wood_textures() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (id, wood, family, sprite, variant) in [
        (
            "minecraft:boat",
            "spruce",
            "boat",
            "entity/boat/spruce",
            "default",
        ),
        (
            "minecraft:chest_boat",
            "cherry",
            "chest_boat",
            "entity/chest_boat/cherry",
            "default",
        ),
        (
            "minecraft:boat",
            "bamboo",
            "raft",
            "entity/boat/bamboo",
            "bamboo",
        ),
        (
            "minecraft:chest_boat",
            "bamboo",
            "chest_raft",
            "entity/chest_boat/bamboo",
            "bamboo",
        ),
    ] {
        let mut data = NbtCompound::default();
        data.insert("Type".to_string(), NbtValue::String(wood.to_string()));
        let resolved = catalog.resolve(&entity(id, data), 3465);
        assert!(resolved.known, "{id}");
        assert!(!resolved.version_fallback, "{id}");
        assert_eq!(resolved.variant.id, variant, "{id}:{wood}");
        let ResolvedModel::Parts { family: actual } = &resolved.model else {
            panic!("{id} must resolve to a parts family");
        };
        assert_eq!(actual.id, family, "{id}:{wood}");
        let parts = parts(&resolved);
        if variant == "bamboo" {
            assert_eq!(parts.textures, [sprite], "{id}:{wood}");
        } else {
            let selector = parts.texture_selectors.first().expect("wood selector");
            assert_eq!(
                selector.cases.get(wood).map(String::as_str),
                Some(sprite),
                "{id}"
            );
        }
    }
}

#[test]
fn legacy_potion_and_display_entities_resolve_without_fallback() {
    let catalog = EntityCatalog::builtin().unwrap();

    let mut stack = NbtCompound::default();
    stack.insert(
        "id".to_string(),
        NbtValue::String("minecraft:splash_potion".to_string()),
    );
    stack.insert("Count".to_string(), NbtValue::Byte(1));
    let mut data = NbtCompound::default();
    data.insert("Item".to_string(), NbtValue::Compound(stack));
    let potion = catalog.resolve(&entity("minecraft:potion", data.clone()), 3465);
    assert!(potion.known);
    assert!(!potion.version_fallback);
    let VariantModel::Item(item) = &potion.variant.model else {
        panic!("potion must use the item descriptor");
    };
    assert!(item.stack.get(&data).is_some());

    for id in [
        "minecraft:item_display",
        "minecraft:block_display",
        "minecraft:text_display",
    ] {
        let resolved = catalog.resolve(&entity(id, NbtCompound::default()), 3465);
        assert!(resolved.known, "{id}");
        assert!(!resolved.version_fallback, "{id}");
        assert_eq!(resolved.variant.model_kind(), "display", "{id}");
    }
}

#[test]
fn painting_supports_variant_and_legacy_motive_fields() {
    let catalog = EntityCatalog::builtin().unwrap();

    let mut data = NbtCompound::default();
    data.insert(
        "variant".to_string(),
        NbtValue::String("minecraft:wanderer".to_string()),
    );
    let variant = catalog.resolve(&entity("minecraft:painting", data), 3465);
    assert_eq!(variant.variant.id, "default");
    let VariantModel::Painting(painting) = &variant.variant.model else {
        panic!("painting model");
    };
    assert_eq!(
        painting.motive,
        blockscope_entity::NbtPath::parse("variant").unwrap()
    );

    let mut data = NbtCompound::default();
    data.insert(
        "Motive".to_string(),
        NbtValue::String("minecraft:wanderer".to_string()),
    );
    let legacy = catalog.resolve(&entity("minecraft:painting", data), 3465);
    assert_eq!(legacy.variant.id, "legacy_motive");
    let VariantModel::Painting(painting) = &legacy.variant.model else {
        panic!("painting model");
    };
    assert_eq!(
        painting.motive,
        blockscope_entity::NbtPath::parse("Motive").unwrap()
    );
}
