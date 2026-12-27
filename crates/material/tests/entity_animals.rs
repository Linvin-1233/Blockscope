use blockscope_entity::EntityCatalog;
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_mesh::Rgba;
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

fn variant(value: &str) -> NbtCompound {
    let mut data = NbtCompound::default();
    data.insert(
        "variant".to_string(),
        NbtValue::String(format!("minecraft:{value}")),
    );
    data
}

#[test]
fn cow_and_chicken_variants_select_versioned_textures() {
    let set = set();
    let cold_cow = set.resolve(&entity("minecraft:cow", variant("cold")), 4903);
    assert_eq!(cold_cow.textures[0].path, "entity/cow/cow_cold");

    let warm_chicken = set.resolve(&entity("minecraft:chicken", variant("warm")), 4903);
    assert_eq!(warm_chicken.textures[0].path, "entity/chicken/chicken_warm");
}

#[test]
fn historical_wolf_coats_reach_material_resolution_for_both_ages() {
    let set = set();
    let catalog = EntityCatalog::builtin().unwrap();
    for &(_, version) in catalog.versions() {
        if !(3837..=4671).contains(&version) {
            continue;
        }
        for coat in [
            "ashen", "black", "chestnut", "rusty", "snowy", "spotted", "striped", "woods",
        ] {
            for age in [0, -24000] {
                for tame in [false, true] {
                    let mut data = variant(coat);
                    data.insert("Age".into(), NbtValue::Int(age));
                    if tame {
                        data.insert("Owner".into(), NbtValue::IntArray(vec![1, 2, 3, 4]));
                    }
                    let wolf = set.resolve(&entity("minecraft:wolf", data), version);
                    let suffix = if tame { "_tame" } else { "" };
                    assert_eq!(
                        wolf.textures[0].path,
                        format!("entity/wolf/wolf_{coat}{suffix}"),
                        "{version}/{coat}/{age}/{tame}",
                    );
                }
            }
        }
    }
}

#[test]
fn unregistered_wolf_coats_keep_the_legacy_material_fallback() {
    let set = set();
    let wolf = entity("minecraft:wolf", variant("ashen"));
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3700, 3838, 4555] {
        assert_eq!(
            set.resolve(&wolf, version).textures[0].path,
            "entity/wolf/wolf",
            "{version}",
        );
        assert_eq!(
            catalog.resolve(&wolf, version).version_fallback,
            version != 3700
        );
    }

    let custom = EntityCatalog::from_json(
        r#"{"schemaVersion":1,"versions":[{"label":"1.20.5","dataVersion":3837}]}"#,
        &[],
        &[],
    )
    .unwrap();
    assert_eq!(
        custom.texture_path("entity/wolf/wolf_ashen", 3837),
        "entity/wolf/wolf",
    );
}

#[test]
fn horse_variant_selects_the_coat_texture() {
    let set = set();
    let mut data = NbtCompound::default();
    data.insert("Variant".to_string(), NbtValue::Int(4));
    let horse = set.resolve(&entity("minecraft:horse", data), 4903);
    assert_eq!(horse.textures[0].path, "entity/horse/horse_black");

    // 1.20.1 packs the base color in the low byte and markings above it.
    let mut marked = NbtCompound::default();
    marked.insert("Variant".to_string(), NbtValue::Int(260));
    let horse = set.resolve(&entity("minecraft:horse", marked), 3465);
    assert_eq!(horse.textures[0].path, "entity/horse/horse_black");
}

#[test]
fn sheep_wool_uses_the_dye_color_and_sheared_skips_it() {
    let set = set();
    let mut wool = NbtCompound::default();
    wool.insert("Color".to_string(), NbtValue::Byte(14));
    let wool = set.resolve(&entity("minecraft:sheep", wool), 4903);
    // 26.2 adds the wool undercoat layer for adult non-white wool.
    assert_eq!(wool.textures.len(), 3);
    assert_eq!(wool.textures[0].path, "entity/sheep/sheep");
    assert_eq!(wool.textures[1].path, "entity/sheep/sheep_wool");
    assert_eq!(wool.textures[2].path, "entity/sheep/sheep_wool_undercoat");
    assert_eq!(wool.textures[0].tint, Rgba::WHITE);
    // ColorLerper.Type.SHEEP: the red texture diffuse colour scaled by 0.75.
    assert_eq!(wool.textures[1].tint, Rgba::rgb(0x84, 0x22, 0x1C));

    let mut sheared = NbtCompound::default();
    sheared.insert("Sheared".to_string(), NbtValue::Byte(1));
    let sheared = set.resolve(&entity("minecraft:sheep", sheared), 4903);
    assert_eq!(sheared.textures.len(), 1);
    assert_eq!(sheared.textures[0].path, "entity/sheep/sheep");
}

#[test]
fn horse_markings_select_their_own_texture_slot() {
    let set = set();

    let mut marked = NbtCompound::default();
    marked.insert("Variant".to_string(), NbtValue::Int(260));
    let horse = set.resolve(&entity("minecraft:horse", marked), 4903);
    assert_eq!(horse.textures[0].path, "entity/horse/horse_black");
    assert_eq!(horse.textures[1].path, "entity/horse/horse_markings_white");

    let mut plain = NbtCompound::default();
    plain.insert("Variant".to_string(), NbtValue::Int(4));
    let horse = set.resolve(&entity("minecraft:horse", plain), 4903);
    assert_eq!(horse.textures[0].path, "entity/horse/horse_black");
    assert!(horse.textures[1].optional);
    assert_eq!(horse.textures[1].texture, None);
}

#[test]
fn baby_horse_markings_use_the_baby_texture() {
    let set = set();
    let mut data = NbtCompound::default();
    data.insert("Variant".to_string(), NbtValue::Int(260));
    data.insert("IsBaby".to_string(), NbtValue::Byte(1));
    let horse = set.resolve(&entity("minecraft:horse", data), 4903);
    assert_eq!(
        horse.textures[1].path,
        "entity/horse/horse_markings_white_baby"
    );
}

#[test]
fn namespaced_variant_cases_match_stripped_and_bare_selectors() {
    let set = set();

    let cat = set.resolve(&entity("minecraft:cat", variant("tabby")), 4903);
    assert_eq!(cat.textures[0].path, "entity/cat/cat_tabby");

    let wolf = set.resolve(&entity("minecraft:wolf", variant("spotted")), 4903);
    assert_eq!(wolf.textures[0].path, "entity/wolf/wolf_spotted");

    let mut body = NbtCompound::default();
    body.insert(
        "id".to_string(),
        NbtValue::String("minecraft:red_carpet".to_string()),
    );
    let mut equipment = NbtCompound::default();
    equipment.insert("body".to_string(), NbtValue::Compound(body));
    let mut data = NbtCompound::default();
    data.insert("equipment".to_string(), NbtValue::Compound(equipment));
    let llama = set.resolve(&entity("minecraft:llama", data), 4903);
    assert_eq!(llama.textures[1].path, "entity/equipment/llama_body/red");
}

#[test]
fn spider_eyes_are_a_second_texture_slot() {
    let set = set();
    let spider = set.resolve(&entity("minecraft:spider", NbtCompound::default()), 4903);
    assert_eq!(spider.textures.len(), 2);
    assert_eq!(spider.textures[0].path, "entity/spider/spider");
    assert_eq!(spider.textures[1].path, "entity/spider/spider_eyes");
}
