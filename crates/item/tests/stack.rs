use blockscope_item::{ItemDiagnostics, ItemStack};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};

fn compound(entries: &[(&str, NbtValue)]) -> NbtCompound {
    let mut compound = NbtCompound::default();
    for (key, value) in entries {
        compound.insert((*key).to_string(), value.clone());
    }
    compound
}

fn string(value: &str) -> NbtValue {
    NbtValue::String(value.to_string())
}

fn list(values: Vec<NbtValue>) -> NbtValue {
    NbtValue::List(NbtList::new(NbtTagType::Int, values))
}

#[test]
fn parses_modern_components_and_count() {
    let custom_model_data = compound(&[
        ("floats", list(vec![NbtValue::Float(1.5)])),
        ("flags", list(vec![NbtValue::Byte(1)])),
        (
            "strings",
            NbtValue::List(NbtList::new(NbtTagType::String, vec![string("mode")])),
        ),
        ("colors", NbtValue::IntArray(vec![0x11_22_33])),
    ]);
    let components = compound(&[
        (
            "minecraft:custom_model_data",
            NbtValue::Compound(custom_model_data),
        ),
        ("minecraft:dyed_color", NbtValue::Int(0x44_55_66)),
        (
            "minecraft:trim",
            NbtValue::Compound(compound(&[("material", string("minecraft:gold"))])),
        ),
        (
            "minecraft:block_state",
            NbtValue::Compound(compound(&[("honey_level", string("5"))])),
        ),
        ("minecraft:item_model", string("custom:item")),
        ("minecraft:damage", NbtValue::Int(7)),
    ]);
    let stack = ItemStack::from_nbt(
        &NbtValue::Compound(compound(&[
            ("id", string("minecraft:stone")),
            ("count", NbtValue::Int(2)),
            ("components", NbtValue::Compound(components)),
        ])),
        4189,
    )
    .unwrap();

    assert_eq!(stack.id, "minecraft:stone");
    assert_eq!(stack.count, 2);
    assert_eq!(stack.item_model(), Some("custom:item"));
    assert_eq!(stack.damage(), 7);
    assert_eq!(stack.dyed_color(), Some(0x44_55_66));
    assert_eq!(stack.trim_material(), Some("minecraft:gold"));
    assert_eq!(
        stack.block_state_property("honey_level").as_deref(),
        Some("5")
    );
    assert_eq!(stack.custom_model_data().float(0), Some(1.5));
    assert!(stack.custom_model_data().flags[0]);
    assert_eq!(stack.custom_model_data().string(0), Some("mode"));
    assert_eq!(stack.custom_model_data().color(0), Some(0x11_22_33));
    assert!(stack.has_component("minecraft:damage"));
}

#[test]
fn normalizes_legacy_tag_components() {
    let display = compound(&[("color", NbtValue::Int(0xAA_BB_CC))]);
    let trim = compound(&[("material", string("minecraft:iron"))]);
    let block_state = compound(&[("level", string("3"))]);
    let profile = compound(&[("Name", string("Steve"))]);
    let tag = compound(&[
        ("Damage", NbtValue::Int(9)),
        ("CustomModelData", NbtValue::Int(4)),
        ("display", NbtValue::Compound(display)),
        ("Potion", string("minecraft:healing")),
        ("CustomPotionColor", NbtValue::Int(0x12_34_56)),
        (
            "Explosion",
            NbtValue::Compound(compound(&[(
                "Colors",
                NbtValue::IntArray(vec![0x11_22_33, 0x44_55_66]),
            )])),
        ),
        ("Trim", NbtValue::Compound(trim)),
        ("BlockStateTag", NbtValue::Compound(block_state)),
        ("Charged", NbtValue::Byte(1)),
        ("SkullOwner", NbtValue::Compound(profile)),
        ("Map", NbtValue::Int(12)),
    ]);
    let stack = ItemStack::from_nbt(
        &NbtValue::Compound(compound(&[
            ("id", string("leather_helmet")),
            ("Count", NbtValue::Byte(1)),
            ("tag", NbtValue::Compound(tag)),
        ])),
        3463,
    )
    .unwrap();

    assert_eq!(stack.id, "minecraft:leather_helmet");
    assert_eq!(stack.damage(), 9);
    assert_eq!(stack.dyed_color(), Some(0xAA_BB_CC));
    assert_eq!(stack.trim_material(), Some("minecraft:iron"));
    assert_eq!(stack.block_state_property("level").as_deref(), Some("3"));
    assert_eq!(stack.custom_model_data().float(0), Some(4.0));
    assert!(stack.has_component("minecraft:potion_contents"));
    assert!(stack.has_component("minecraft:firework_explosion"));
    assert!(stack.has_component("minecraft:charged_projectiles"));
    assert!(stack.has_component("minecraft:profile"));
    assert!(stack.has_component("minecraft:map_id"));
}

#[test]
fn invalid_or_missing_stacks_are_diagnosed() {
    let mut diagnostics = ItemDiagnostics::default();
    assert!(
        ItemStack::from_nbt_with_diagnostics(
            &NbtValue::Compound(compound(&[("Count", NbtValue::Int(1))])),
            3463,
            &mut diagnostics,
        )
        .is_none()
    );
    assert_eq!(diagnostics.invalid_stacks, 1);

    let mut diagnostics = ItemDiagnostics::default();
    let stack = ItemStack::from_nbt_with_diagnostics(
        &NbtValue::Compound(compound(&[
            ("id", string("stone")),
            ("Count", NbtValue::Int(0)),
        ])),
        3463,
        &mut diagnostics,
    )
    .unwrap();
    assert_eq!(stack.id, "minecraft:stone");
    assert_eq!(stack.count, 1);
    assert_eq!(diagnostics.invalid_stacks, 1);
}

#[test]
fn custom_model_data_accepts_legacy_integer_and_new_lists() {
    let legacy = ItemStack::from_nbt(
        &NbtValue::Compound(compound(&[
            ("id", string("paper")),
            (
                "tag",
                NbtValue::Compound(compound(&[("CustomModelData", NbtValue::Int(17))])),
            ),
        ])),
        3463,
    )
    .unwrap();
    assert_eq!(legacy.custom_model_data().float(0), Some(17.0));

    let modern = ItemStack::from_nbt(
        &NbtValue::Compound(compound(&[
            ("id", string("paper")),
            (
                "components",
                NbtValue::Compound(compound(&[(
                    "minecraft:custom_model_data",
                    NbtValue::Compound(compound(&[("floats", list(vec![NbtValue::Float(2.25)]))])),
                )])),
            ),
        ])),
        4189,
    )
    .unwrap();
    assert_eq!(modern.custom_model_data().float(0), Some(2.25));
}
