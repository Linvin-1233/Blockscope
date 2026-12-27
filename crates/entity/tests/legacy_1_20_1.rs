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
            "raft_legacy",
            "entity/boat/bamboo",
            "bamboo",
        ),
        (
            "minecraft:chest_boat",
            "bamboo",
            "chest_raft_legacy",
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

const LEGACY_IDS: &[&str] = &[
    "minecraft:arrow",
    "minecraft:axolotl",
    "minecraft:bat",
    "minecraft:bee",
    "minecraft:camel",
    "minecraft:cat",
    "minecraft:chicken",
    "minecraft:cod",
    "minecraft:cow",
    "minecraft:dolphin",
    "minecraft:donkey",
    "minecraft:dragon_fireball",
    "minecraft:egg",
    "minecraft:end_crystal",
    "minecraft:ender_pearl",
    "minecraft:evoker_fangs",
    "minecraft:experience_bottle",
    "minecraft:eye_of_ender",
    "minecraft:fireball",
    "minecraft:firework_rocket",
    "minecraft:fox",
    "minecraft:frog",
    "minecraft:glow_squid",
    "minecraft:goat",
    "minecraft:hoglin",
    "minecraft:leash_knot",
    "minecraft:llama",
    "minecraft:llama_spit",
    "minecraft:mooshroom",
    "minecraft:mule",
    "minecraft:ocelot",
    "minecraft:panda",
    "minecraft:parrot",
    "minecraft:pig",
    "minecraft:polar_bear",
    "minecraft:pufferfish",
    "minecraft:rabbit",
    "minecraft:salmon",
    "minecraft:shulker_bullet",
    "minecraft:skeleton_horse",
    "minecraft:small_fireball",
    "minecraft:sniffer",
    "minecraft:snowball",
    "minecraft:spectral_arrow",
    "minecraft:squid",
    "minecraft:strider",
    "minecraft:tadpole",
    "minecraft:trader_llama",
    "minecraft:trident",
    "minecraft:tropical_fish",
    "minecraft:turtle",
    "minecraft:wither_skull",
    "minecraft:wolf",
    "minecraft:zoglin",
    "minecraft:zombie_horse",
];

fn parts_family(resolved: &blockscope_entity::ResolvedEntity) -> &blockscope_entity::ModelFamily {
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("expected parts model for {}", resolved.entity_type.id);
    };
    family.as_ref()
}

#[test]
fn every_1_20_1_fixture_id_resolves_without_version_or_variant_fallback() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in LEGACY_IDS {
        let resolved = catalog.resolve(&entity(id, NbtCompound::default()), 3465);
        assert!(resolved.known, "{id}");
        assert!(!resolved.version_fallback, "{id} version fallback");
        assert!(!resolved.variant_fallback, "{id} variant fallback");
    }

    let mut puffed = NbtCompound::default();
    puffed.insert("PuffState".to_string(), NbtValue::Int(1));
    let pufferfish = catalog.resolve(&entity("minecraft:pufferfish", puffed), 3465);
    assert_eq!(pufferfish.variant.id, "medium");
    assert!(!pufferfish.variant_fallback);
}

#[test]
fn versioned_families_switch_at_the_verified_release_boundaries() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (id, legacy, current) in [
        ("minecraft:cow", "cow_legacy", "cow_adult"),
        ("minecraft:mooshroom", "cow_legacy", "mooshroom_adult"),
        ("minecraft:pig", "pig_legacy", "pig_adult"),
        ("minecraft:chicken", "chicken_legacy", "chicken_adult"),
        ("minecraft:hoglin", "hoglin_legacy", "hoglin"),
        ("minecraft:zoglin", "hoglin_legacy", "zoglin"),
        ("minecraft:axolotl", "axolotl_legacy", "axolotl_adult"),
        ("minecraft:camel", "camel_legacy", "camel_adult"),
        ("minecraft:parrot", "parrot_legacy", "parrot_adult"),
        ("minecraft:bat", "bat_legacy", "bat_adult"),
        ("minecraft:rabbit", "rabbit_legacy", "rabbit_adult"),
        ("minecraft:salmon", "salmon_legacy", "salmon"),
        ("minecraft:wolf", "wolf_legacy", "wolf_adult"),
    ] {
        let at_1_20_1 = catalog.resolve(&entity(id, NbtCompound::default()), 3465);
        assert_eq!(parts_family(&at_1_20_1).id, legacy, "{id} at 1.20.1");
        let at_26_2 = catalog.resolve(&entity(id, NbtCompound::default()), 4903);
        assert_eq!(parts_family(&at_26_2).id, current, "{id} at 26.2");
        assert!(!at_1_20_1.version_fallback, "{id}");
        assert!(!at_26_2.version_fallback, "{id}");
    }

    let mut puffed = NbtCompound::default();
    puffed.insert("PuffState".to_string(), NbtValue::Int(1));
    let medium = catalog.resolve(&entity("minecraft:pufferfish", puffed), 3465);
    assert_eq!(parts_family(&medium).id, "pufferfish_medium_legacy");

    for (id, family) in [
        ("minecraft:camel", "camel_adult"),
        ("minecraft:chicken", "chicken_adult"),
        ("minecraft:cow", "cow_adult"),
        ("minecraft:hoglin", "hoglin"),
        ("minecraft:mooshroom", "mooshroom_adult"),
        ("minecraft:parrot", "parrot_adult"),
        ("minecraft:pig", "pig_adult"),
        ("minecraft:zoglin", "zoglin"),
    ] {
        let resolved = catalog.resolve(&entity(id, NbtCompound::default()), 4671);
        assert_eq!(parts_family(&resolved).id, family, "{id} at 1.21.11");
        assert!(!resolved.version_fallback, "{id} at 1.21.11");
    }
    let mut puffed = NbtCompound::default();
    puffed.insert("PuffState".to_string(), NbtValue::Int(1));
    let medium = catalog.resolve(&entity("minecraft:pufferfish", puffed), 4671);
    assert_eq!(parts_family(&medium).id, "pufferfish_medium");
}

#[test]
fn late_1_21_11_records_restore_the_current_geometry() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (id, family) in [
        ("minecraft:arrow", "arrow"),
        ("minecraft:axolotl", "axolotl_legacy"),
        ("minecraft:bat", "bat_adult"),
        ("minecraft:camel", "camel_adult"),
        ("minecraft:cat", "cat_adult"),
        ("minecraft:chicken", "chicken_adult"),
        ("minecraft:cow", "cow_adult"),
        ("minecraft:fox", "fox_adult"),
        ("minecraft:goat", "goat_adult"),
        ("minecraft:hoglin", "hoglin"),
        ("minecraft:mooshroom", "mooshroom_adult"),
        ("minecraft:ocelot", "ocelot_adult"),
        ("minecraft:panda", "panda_adult"),
        ("minecraft:parrot", "parrot_adult"),
        ("minecraft:pig", "pig_adult"),
        ("minecraft:polar_bear", "polar_bear_adult"),
        ("minecraft:rabbit", "rabbit_1_21_11"),
        ("minecraft:salmon", "salmon"),
        ("minecraft:sniffer", "sniffer_adult"),
        ("minecraft:spectral_arrow", "arrow"),
        ("minecraft:turtle", "turtle_adult"),
        ("minecraft:wolf", "wolf_adult"),
        ("minecraft:zoglin", "zoglin"),
    ] {
        let resolved = catalog.resolve(&entity(id, NbtCompound::default()), 4671);
        assert!(!resolved.version_fallback, "{id}");
        assert_eq!(parts_family(&resolved).id, family, "{id}");
    }
    let mut puffed = NbtCompound::default();
    puffed.insert("PuffState".to_string(), NbtValue::Int(1));
    let pufferfish = catalog.resolve(&entity("minecraft:pufferfish", puffed), 4671);
    assert_eq!(parts_family(&pufferfish).id, "pufferfish_medium");
    for (version, scale, texture_size) in [(3465, 0.35, [64, 64]), (4671, 1.0, [32, 32])] {
        let bat = catalog.resolve(&entity("minecraft:bat", NbtCompound::default()), version);
        let model = parts(&bat);
        assert!(!bat.version_fallback);
        assert_eq!(model.scale, scale, "bat scale at DataVersion {version}");
        assert_eq!(parts_family(&bat).texture_size, texture_size);
        assert_eq!(
            catalog.texture_path(&model.textures[0], version),
            "entity/bat"
        );
    }
    let arrow = catalog.resolve(&entity("minecraft:arrow", NbtCompound::default()), 3465);
    assert_eq!(arrow.variant.model_kind(), "billboard");
}

#[test]
fn legacy_baby_transforms_switch_at_the_verified_boundary() {
    let catalog = EntityCatalog::builtin().unwrap();
    let baby = |id: &str, version| {
        let mut data = NbtCompound::default();
        data.insert("Age".to_string(), NbtValue::Int(-1));
        data.insert("IsBaby".to_string(), NbtValue::Byte(1));
        catalog.resolve(&entity(id, data), version)
    };

    for (id, legacy, current) in [
        ("minecraft:cow", "cow_baby_legacy", "cow_baby"),
        ("minecraft:mooshroom", "cow_baby_legacy", "mooshroom_baby"),
        ("minecraft:pig", "pig_baby_legacy", "pig_baby"),
        ("minecraft:chicken", "chicken_baby_legacy", "chicken_baby"),
        ("minecraft:hoglin", "hoglin_baby_legacy", "hoglin_baby"),
        ("minecraft:zoglin", "hoglin_baby_legacy", "zoglin_baby"),
        ("minecraft:cat", "cat_baby_legacy", "cat_baby"),
        ("minecraft:ocelot", "ocelot_baby_legacy", "ocelot_baby"),
        ("minecraft:fox", "fox_baby_legacy", "fox_baby"),
        ("minecraft:goat", "goat_baby_legacy", "goat_baby"),
        ("minecraft:panda", "panda_baby_legacy", "panda_baby"),
        (
            "minecraft:polar_bear",
            "polar_bear_baby_legacy",
            "polar_bear_baby",
        ),
        ("minecraft:turtle", "turtle_baby_legacy", "turtle_baby_1_21"),
        ("minecraft:axolotl", "axolotl_legacy", "axolotl_baby_1_21"),
        ("minecraft:wolf", "wolf_baby_legacy", "wolf_baby"),
        ("minecraft:sniffer", "sniffer_baby_legacy", "sniffer_baby"),
    ] {
        let at_1_20_1 = baby(id, 3465);
        assert_eq!(parts_family(&at_1_20_1).id, legacy, "{id} at 1.20.1");
        assert!(!at_1_20_1.variant_fallback, "{id}");
        let at_1_21_11 = baby(id, 4671);
        assert_eq!(parts_family(&at_1_21_11).id, current, "{id} at 1.21.11");
    }

    let cow = catalog
        .families()
        .find(|family| family.id == "cow_baby_legacy")
        .unwrap();
    assert_eq!(cow.texture_size, [64, 32]);
    let head = cow.parts.iter().find(|part| part.name == "head").unwrap();
    assert_eq!(head.pivot, [0.0, 10.0, -4.0]);
    let body = cow.parts.iter().find(|part| part.name == "body").unwrap();
    assert_eq!(body.boxes[0].from[1], 5.5);
    assert_eq!(body.boxes[0].to[1], 14.5);
}

#[test]
fn legacy_geometry_keeps_the_release_specific_boxes() {
    let catalog = EntityCatalog::builtin().unwrap();
    let family = |id: &str| {
        catalog
            .families()
            .find(|family| family.id == id)
            .unwrap_or_else(|| panic!("missing family {id}"))
    };

    let cow = family("cow_legacy");
    assert_eq!(cow.texture_size, [64, 32]);
    let head = cow.parts.iter().find(|part| part.name == "head").unwrap();
    assert_eq!(head.boxes.len(), 3, "1.20.1 cows have no horn boxes");

    let bat = family("bat_legacy");
    assert_eq!(bat.texture_size, [64, 64]);

    let body_back = family("salmon_legacy")
        .parts
        .iter()
        .find(|part| part.name == "body_back")
        .unwrap();
    // The old renderer's local Z offset shifts the raw pivot from 8 by −6.4 px.
    assert_eq!(body_back.pivot[2], 1.6);

    let wolf = family("wolf_legacy");
    let leg = wolf
        .parts
        .iter()
        .find(|part| part.name == "right_front_leg")
        .unwrap();
    assert_eq!(leg.boxes.len(), 2);
    assert_eq!(leg.boxes[0].texture, 0);
    assert_eq!(leg.boxes[1].texture, 1);
    assert_eq!(leg.boxes[0].from, leg.boxes[1].from);
    assert_eq!(leg.boxes[0].to, leg.boxes[1].to);
    assert!(leg.boxes[1].visible_when.is_some());

    let camel = family("camel_legacy");
    let bridle = camel
        .parts
        .iter()
        .flat_map(|part| part.children.iter())
        .flat_map(|part| part.children.iter())
        .find(|part| part.name == "bridle")
        .expect("camel bridle");
    assert!(bridle.visible_when.is_some());
}
