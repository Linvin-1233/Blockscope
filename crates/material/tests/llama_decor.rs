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

fn equip(entity: &mut Entity, version: i32, id: &str, count: i8) {
    let mut stack = NbtCompound::default();
    stack.insert("id".into(), NbtValue::String(id.into()));
    stack.insert(
        if version < 3837 { "Count" } else { "count" }.into(),
        NbtValue::Byte(count),
    );
    let stack = NbtValue::Compound(stack);
    let (key, value) = match version {
        ..4080 => ("DecorItem", stack),
        ..4325 => ("body_armor_item", stack),
        _ => {
            let mut equipment = NbtCompound::default();
            equipment.insert("body".into(), stack);
            ("equipment", NbtValue::Compound(equipment))
        }
    };
    entity.data.insert(key.into(), value);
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
    for (version, prefix) in [
        (3465, "entity/llama/decor"),
        (4189, "entity/equipment/llama_body"),
        (4325, "entity/equipment/llama_body"),
        (4671, "entity/equipment/llama_body"),
        (4786, "entity/equipment/llama_body"),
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
                    equip(&mut sample, version, id, count);
                    check(&set, &sample, version, coat, default.as_deref());
                }
                let wrong_version = if version >= 4325 { 4189 } else { 4325 };
                equip(&mut sample, wrong_version, "minecraft:white_carpet", 1);
                check(&set, &sample, version, coat, default.as_deref());
                equip(&mut sample, version, "red_carpet", 1);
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
