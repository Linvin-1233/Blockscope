use blockscope_entity::{EntityCatalog, ResolvedModel};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

fn entity(id: &str, data: NbtCompound, rotation: [f32; 2]) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [0.0, 0.0, 0.0],
        rotation,
        motion: None,
        data,
    }
}

fn empty() -> NbtCompound {
    NbtCompound::default()
}

fn byte(data: &mut NbtCompound, key: &str, value: i8) {
    data.insert(key.to_string(), NbtValue::Byte(value));
}

fn int(data: &mut NbtCompound, key: &str, value: i32) {
    data.insert(key.to_string(), NbtValue::Int(value));
}

#[test]
fn resolves_parts_and_static_pose() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut data = NbtCompound::default();
    byte(&mut data, "ShowArms", 1);
    byte(&mut data, "NoBasePlate", 1);
    byte(&mut data, "Small", 1);

    let mut pose = NbtCompound::default();
    pose.insert(
        "Head".to_string(),
        NbtValue::List(NbtList::new(
            NbtTagType::Float,
            vec![
                NbtValue::Float(10.0),
                NbtValue::Float(20.0),
                NbtValue::Float(30.0),
            ],
        )),
    );
    data.insert("Pose".to_string(), NbtValue::Compound(pose));

    let resolved = catalog.resolve(&entity("minecraft:armor_stand", data, [90.0, 15.0]), 3700);

    assert!(resolved.known);
    assert_eq!(resolved.variant.id, "small");
    assert_eq!(
        resolved.model,
        ResolvedModel::Parts {
            family: match &resolved.model {
                ResolvedModel::Parts { family } => family.clone(),
                _ => panic!("expected parts"),
            },
        }
    );
    assert_eq!(resolved.pose.yaw, 90.0);
    assert_eq!(resolved.pose.pitch, 15.0);
    assert_eq!(resolved.pose.head_part.as_deref(), Some("head"));
    assert_eq!(
        resolved.pose.part_rotations.get("head"),
        Some(&[10.0, 20.0, 30.0])
    );
    assert!(!resolved.pose.hidden_parts.contains("right_arm"));
    assert!(resolved.pose.hidden_parts.contains("base"));
    assert_eq!(resolved.pose.scale, 0.5);
}

#[test]
fn default_armor_stand_hides_arms_and_shows_base() {
    let catalog = EntityCatalog::builtin().unwrap();
    let resolved = catalog.resolve(&entity("minecraft:armor_stand", empty(), [0.0, 0.0]), 3700);

    assert!(resolved.pose.hidden_parts.contains("right_arm"));
    assert!(resolved.pose.hidden_parts.contains("left_arm"));
    assert!(!resolved.pose.hidden_parts.contains("base"));
}

#[test]
fn variant_predicates_select_horse_textures() {
    let catalog = EntityCatalog::builtin().unwrap();

    let mut white = NbtCompound::default();
    int(&mut white, "Variant", 0);
    let resolved = catalog.resolve(&entity("minecraft:horse", white, [0.0, 0.0]), 3700);
    assert_eq!(resolved.variant.id, "white");
    assert!(!resolved.variant_fallback);

    let mut black = NbtCompound::default();
    int(&mut black, "Variant", 1);
    let resolved = catalog.resolve(&entity("minecraft:horse", black, [0.0, 0.0]), 3700);
    assert_eq!(resolved.variant.id, "default");
    assert!(!resolved.variant_fallback);
}

#[test]
fn version_selection_reports_fallback() {
    let catalog = EntityCatalog::builtin().unwrap();

    let old = catalog.resolve(&entity("minecraft:item_display", empty(), [0.0, 0.0]), 3700);
    assert!(old.version_fallback);
    assert_eq!(old.variant.model_kind(), "display");

    let new = catalog.resolve(&entity("minecraft:item_display", empty(), [0.0, 0.0]), 3953);
    assert!(!new.version_fallback);
}

#[test]
fn unknown_entity_uses_generic_fallback() {
    let catalog = EntityCatalog::builtin().unwrap();
    let resolved = catalog.resolve(&entity("example:unknown", empty(), [0.0, 0.0]), 3700);

    assert!(!resolved.known);
    assert_eq!(resolved.dimensions.width, 0.6);
    assert_eq!(resolved.dimensions.height, 1.8);
    match resolved.model {
        ResolvedModel::Parts { family } => assert_eq!(family.id, "fallback"),
        _ => panic!("expected fallback parts"),
    }
}

#[test]
fn resolves_every_seed_model_kind() {
    let catalog = EntityCatalog::builtin().unwrap();

    let cases = [
        ("minecraft:item_frame", 3700, "item"),
        ("minecraft:falling_block", 3700, "block"),
        ("minecraft:experience_orb", 3700, "billboard"),
        ("minecraft:painting", 3700, "painting"),
        ("minecraft:item_display", 3953, "display"),
        ("minecraft:leash_knot", 3700, "special"),
        ("minecraft:armor_stand", 3700, "parts"),
    ];

    for (id, data_version, expected) in cases {
        let resolved = catalog.resolve(&entity(id, empty(), [0.0, 0.0]), data_version);
        assert_eq!(
            resolved.variant.model_kind(),
            expected,
            "unexpected kind for {id}"
        );
    }
}
