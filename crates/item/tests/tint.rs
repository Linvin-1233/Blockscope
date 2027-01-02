use blockscope_item::{ItemStack, TintSource, firework_color, legacy_tint, potion_color};
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use serde_json::json;

fn compound(entries: &[(&str, NbtValue)]) -> NbtCompound {
    let mut compound = NbtCompound::default();
    for (key, value) in entries {
        compound.insert((*key).to_string(), value.clone());
    }
    compound
}

fn stack(id: &str, components: NbtCompound) -> ItemStack {
    ItemStack::from_compound(&compound(&[
        ("id", NbtValue::String(id.to_string())),
        ("count", NbtValue::Int(1)),
        ("components", NbtValue::Compound(components)),
    ]))
    .unwrap()
}

fn int_list(values: Vec<i32>) -> NbtValue {
    NbtValue::List(NbtList::new(
        NbtTagType::Int,
        values.into_iter().map(NbtValue::Int).collect(),
    ))
}

#[test]
fn legacy_leather_uses_dyed_color_and_default() {
    let dyed = stack(
        "minecraft:leather_helmet",
        compound(&[("minecraft:dyed_color", NbtValue::Int(0x11_22_33))]),
    );
    assert_eq!(legacy_tint(&dyed, Some(0)), Rgba::rgb(0x11, 0x22, 0x33));
    assert_eq!(legacy_tint(&dyed, Some(1)), Rgba::WHITE);

    let plain = stack("minecraft:leather_helmet", NbtCompound::default());
    assert_eq!(legacy_tint(&plain, Some(0)), Rgba::rgb(0xA0, 0x65, 0x40));
}

#[test]
fn potion_custom_color_wins_over_id_table() {
    let contents = compound(&[
        ("potion", NbtValue::String("minecraft:healing".to_string())),
        ("custom_color", NbtValue::Int(0x12_34_56)),
    ]);
    let potion = stack(
        "minecraft:potion",
        compound(&[("minecraft:potion_contents", NbtValue::Compound(contents))]),
    );
    assert_eq!(potion_color(&potion), Some(Rgba::rgb(0x12, 0x34, 0x56)));

    let contents = compound(&[("potion", NbtValue::String("minecraft:healing".to_string()))]);
    let potion = stack(
        "minecraft:potion",
        compound(&[("minecraft:potion_contents", NbtValue::Compound(contents))]),
    );
    assert_eq!(potion_color(&potion), Some(Rgba::rgb(0xF8, 0x24, 0x23)));
}

#[test]
fn firework_single_and_average_colors() {
    let single = stack(
        "minecraft:firework_star",
        compound(&[(
            "minecraft:firework_explosion",
            NbtValue::Compound(compound(&[("colors", int_list(vec![0x11_22_33]))])),
        )]),
    );
    assert_eq!(firework_color(&single), Some(Rgba::rgb(0x11, 0x22, 0x33)));

    let average = stack(
        "minecraft:firework_star",
        compound(&[(
            "minecraft:firework_explosion",
            NbtValue::Compound(compound(&[("colors", int_list(vec![0x000000, 0x646464]))])),
        )]),
    );
    assert_eq!(firework_color(&average), Some(Rgba::rgb(0x32, 0x32, 0x32)));
}

#[test]
fn legacy_firework_star_tints_layer_one_only() {
    let stack = stack(
        "minecraft:firework_star",
        compound(&[(
            "minecraft:firework_explosion",
            NbtValue::Compound(compound(&[("colors", int_list(vec![0x11_22_33]))])),
        )]),
    );
    assert_eq!(legacy_tint(&stack, Some(1)), Rgba::rgb(0x11, 0x22, 0x33));
    assert_eq!(legacy_tint(&stack, Some(0)), Rgba::WHITE);
}

#[test]
fn legacy_leaf_items_follow_block_colors() {
    let cherry = stack("minecraft:cherry_leaves", NbtCompound::default());
    let birch = stack("minecraft:birch_leaves", NbtCompound::default());
    assert_eq!(legacy_tint(&cherry, Some(0)), Rgba::WHITE);
    assert_eq!(legacy_tint(&birch, Some(0)), Rgba::rgb(0x80, 0xA7, 0x55));
}

#[test]
fn grass_and_map_rules_are_stable() {
    let grass = stack("minecraft:grass_block", NbtCompound::default());
    assert_eq!(legacy_tint(&grass, Some(0)), Rgba::rgb(0x91, 0xBD, 0x59));
    assert_eq!(legacy_tint(&grass, None), Rgba::WHITE);

    let map = stack("minecraft:filled_map", NbtCompound::default());
    assert_eq!(legacy_tint(&map, Some(0)), Rgba::rgb(0x46, 0x3F, 0x2E));
}

#[test]
fn parses_and_resolves_modern_tint_sources() {
    let constant = TintSource::parse(&json!({
        "type": "minecraft:constant",
        "value": -1
    }))
    .unwrap();
    assert_eq!(
        constant.resolve(&stack("minecraft:paper", NbtCompound::default())),
        Rgba::WHITE
    );

    let custom = TintSource::parse(&json!({
        "type": "minecraft:custom_model_data",
        "index": 0,
        "default": -1
    }))
    .unwrap();
    let data = compound(&[(
        "minecraft:custom_model_data",
        NbtValue::Compound(compound(&[("colors", int_list(vec![0x44_55_66]))])),
    )]);
    assert_eq!(
        custom.resolve(&stack("minecraft:paper", data)),
        Rgba::rgb(0x44, 0x55, 0x66)
    );
}
