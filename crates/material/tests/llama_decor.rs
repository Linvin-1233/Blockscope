use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

const HISTORICAL: [i32; 10] = [4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554, 4556, 4671];
const MODERN: [i32; 5] = [4786, 4788, 4790, 4903, 5023];

fn entity(trader: bool, baby: bool) -> Entity {
    let mut data = NbtCompound::default();
    if baby {
        data.insert("Age".into(), NbtValue::Int(-1));
    }
    Entity {
        id: if trader {
            "minecraft:trader_llama"
        } else {
            "minecraft:llama"
        }
        .into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn item_stack(slot: &str, id: &str, count: i8) -> NbtCompound {
    let mut stack = NbtCompound::default();
    stack.insert("id".into(), NbtValue::String(id.into()));
    stack.insert(
        if slot == "DecorItem" {
            "Count"
        } else {
            "count"
        }
        .into(),
        NbtValue::Byte(count),
    );
    stack
}

fn equip(entity: &mut Entity, slot: &str, stack: NbtCompound) {
    let stack = NbtValue::Compound(stack);
    let value = if slot == "equipment" {
        let mut equipment = NbtCompound::default();
        equipment.insert("body".into(), stack);
        NbtValue::Compound(equipment)
    } else {
        stack
    };
    entity.data.insert(slot.into(), value);
}

fn check(set: &EntityMaterialSet, entity: &Entity, version: i32, coat: &str, decor: Option<&str>) {
    let material = set.resolve(entity, version);
    let actual: Vec<_> = material
        .textures
        .iter()
        .filter(|texture| !texture.optional)
        .map(|texture| texture.path.as_str())
        .collect();
    let expected: Vec<_> = std::iter::once(coat).chain(decor).collect();
    assert_eq!(
        actual, expected,
        "{} {version} {:?}",
        entity.id, entity.data
    );
}

#[test]
fn llama_without_carpet_only_draws_the_species_and_age_default() {
    let set = EntityMaterialSet::open(AssetSource::new()).unwrap();
    for (version, coat, trader_decor) in HISTORICAL
        .into_iter()
        .map(|version| {
            (
                version,
                "entity/llama/creamy",
                "entity/equipment/llama_body/trader_llama",
            )
        })
        .chain(MODERN.map(|version| {
            (
                version,
                "entity/llama/llama_creamy",
                "entity/equipment/llama_body/trader_llama",
            )
        }))
        .chain([(
            3465,
            "entity/llama/creamy",
            "entity/llama/decor/trader_llama",
        )])
    {
        check(&set, &entity(false, false), version, coat, None);
        check(
            &set,
            &entity(true, false),
            version,
            coat,
            Some(trader_decor),
        );
        let modern = version >= 4786;
        let baby_coat = if modern {
            "entity/llama/llama_creamy_baby"
        } else {
            coat
        };
        let trader_baby_decor = if modern {
            "entity/equipment/llama_body/trader_llama_baby"
        } else {
            trader_decor
        };
        check(&set, &entity(false, true), version, baby_coat, None);
        check(
            &set,
            &entity(true, true),
            version,
            baby_coat,
            Some(trader_baby_decor),
        );
    }
}

#[test]
fn llama_carpet_requires_a_real_stack_in_the_release_slot() {
    let set = EntityMaterialSet::open(AssetSource::new()).unwrap();
    for (version, slot, prefix) in [
        (3700, "DecorItem", "entity/llama/decor"),
        (3837, "body_armor_item", "entity/llama/decor"),
        (3839, "body_armor_item", "entity/llama/decor"),
        (3953, "body_armor_item", "entity/llama/decor"),
        (3955, "body_armor_item", "entity/llama/decor"),
        (4189, "body_armor_item", "entity/equipment/llama_body"),
        (4325, "equipment", "entity/equipment/llama_body"),
        (4671, "equipment", "entity/equipment/llama_body"),
        (4786, "equipment", "entity/equipment/llama_body"),
    ] {
        for trader in [false, true] {
            for baby in [false, true] {
                let coat = if version < 4786 {
                    "entity/llama/creamy"
                } else if baby {
                    "entity/llama/llama_creamy_baby"
                } else {
                    "entity/llama/llama_creamy"
                };
                let default = trader.then(|| {
                    format!(
                        "{prefix}/{}",
                        if version >= 4786 && baby {
                            "trader_llama_baby"
                        } else {
                            "trader_llama"
                        }
                    )
                });
                let mut sample = entity(trader, baby);
                for (id, count) in [("minecraft:white_carpet", 0), ("minecraft:stick", 1)] {
                    equip(&mut sample, slot, item_stack(slot, id, count));
                    check(&set, &sample, version, coat, default.as_deref());
                }
                let wrong_slot = match slot {
                    "DecorItem" => "body_armor_item",
                    "body_armor_item" => "DecorItem",
                    _ => "body_armor_item",
                };
                equip(
                    &mut sample,
                    wrong_slot,
                    item_stack(wrong_slot, "minecraft:white_carpet", 1),
                );
                check(&set, &sample, version, coat, default.as_deref());
                equip(&mut sample, slot, item_stack(slot, "red_carpet", 1));
                let red = format!("{prefix}/red");
                let expected = if version >= 4786 && baby {
                    default.as_deref()
                } else {
                    Some(red.as_str())
                };
                check(&set, &sample, version, coat, expected);
            }
        }
    }
}

fn equippable_stack(slot: &str, id: &str, asset: Option<(&str, &str)>) -> NbtCompound {
    let mut stack = item_stack(slot, id, 1);
    let mut equippable = NbtCompound::default();
    equippable.insert("slot".into(), NbtValue::String("body".into()));
    if let Some((key, asset)) = asset {
        equippable.insert(key.into(), NbtValue::String(asset.into()));
    }
    let mut components = NbtCompound::default();
    components.insert(
        "minecraft:equippable".into(),
        NbtValue::Compound(equippable),
    );
    stack.insert("components".into(), NbtValue::Compound(components));
    stack
}

#[test]
fn llama_equippable_uses_the_releases_asset_field_and_preserves_the_baby_rules() {
    let set = EntityMaterialSet::open(AssetSource::new()).unwrap();
    for (version, slot, asset_key) in [
        (4080, "body_armor_item", "model"),
        (4082, "body_armor_item", "model"),
        (4189, "body_armor_item", "asset_id"),
        (4325, "equipment", "asset_id"),
        (4671, "equipment", "asset_id"),
        (4786, "equipment", "asset_id"),
        (5023, "equipment", "asset_id"),
    ] {
        for trader in [false, true] {
            for baby in [false, true] {
                let mut sample = entity(trader, baby);
                let (coat, decor) = match (version >= 4786, baby, trader) {
                    (true, true, true) => (
                        "entity/llama/llama_creamy_baby",
                        Some("entity/equipment/llama_body/trader_llama_baby"),
                    ),
                    (true, true, false) => ("entity/llama/llama_creamy_baby", None),
                    (true, false, _) => (
                        "entity/llama/llama_creamy",
                        Some("entity/equipment/llama_body/blue"),
                    ),
                    (false, _, _) => (
                        "entity/llama/creamy",
                        Some("entity/equipment/llama_body/blue"),
                    ),
                };
                for id in ["minecraft:red_carpet", "minecraft:stick"] {
                    equip(
                        &mut sample,
                        slot,
                        equippable_stack(slot, id, Some((asset_key, "minecraft:blue_carpet"))),
                    );
                    check(&set, &sample, version, coat, decor);
                }
            }
        }
    }
}

#[test]
fn trader_llama_falls_back_only_when_there_is_no_equippable_asset() {
    let set = EntityMaterialSet::open(AssetSource::new()).unwrap();
    let mut sample = entity(true, false);
    let coat = "entity/llama/llama_creamy";
    let trader = Some("entity/equipment/llama_body/trader_llama");
    for (asset, expected) in [
        (None, trader),
        (Some(("model", "minecraft:blue_carpet")), trader),
        (Some(("asset_id", "minecraft:iron")), None),
        (Some(("asset_id", "example:blue_carpet")), None),
        (Some(("asset_id", "minecraft:trader_llama")), trader),
    ] {
        equip(
            &mut sample,
            "equipment",
            equippable_stack("equipment", "minecraft:red_carpet", asset),
        );
        check(&set, &sample, 5023, coat, expected);
    }
    equip(
        &mut sample,
        "equipment",
        item_stack("equipment", "minecraft:iron_horse_armor", 1),
    );
    check(&set, &sample, 5023, coat, None);

    let mut stack = item_stack("equipment", "minecraft:red_carpet", 1);
    let mut components = NbtCompound::default();
    components.insert(
        "!minecraft:equippable".into(),
        NbtValue::Compound(NbtCompound::default()),
    );
    stack.insert("components".into(), NbtValue::Compound(components));
    equip(&mut sample, "equipment", stack);
    check(&set, &sample, 5023, coat, trader);
}
