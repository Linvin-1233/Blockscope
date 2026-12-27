use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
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
    // Stand head rotation is fully saved in Pose.Head, not camera head pitch.
    assert_eq!(resolved.pose.head_part.as_deref(), None);
    assert_eq!(
        resolved.pose.part_rotations.get("head"),
        Some(&[-10.0, 20.0, -30.0])
    );
    assert!(!resolved.pose.hidden_parts.contains("right_arm"));
    assert!(resolved.pose.hidden_parts.contains("base"));
    assert_eq!(resolved.pose.scale, 1.0);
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
    assert_eq!(resolved.variant.id, "default");
    assert!(!resolved.variant_fallback);
    match &resolved.variant.model {
        VariantModel::Parts(parts) => {
            assert_eq!(
                parts.texture_selectors[0]
                    .cases
                    .get("0")
                    .map(String::as_str),
                Some("entity/horse/horse_white")
            );
        }
        _ => panic!("expected parts model"),
    }

    let mut black = NbtCompound::default();
    int(&mut black, "Variant", 4);
    let resolved = catalog.resolve(&entity("minecraft:horse", black, [0.0, 0.0]), 3700);
    assert_eq!(resolved.variant.id, "default");
    assert!(!resolved.variant_fallback);
    match &resolved.variant.model {
        VariantModel::Parts(parts) => {
            assert_eq!(
                parts.texture_selectors[0]
                    .cases
                    .get("4")
                    .map(String::as_str),
                Some("entity/horse/horse_black")
            );
        }
        _ => panic!("expected parts model"),
    }
}

#[test]
fn version_selection_reports_fallback() {
    let catalog = EntityCatalog::builtin().unwrap();

    let old = catalog.resolve(&entity("minecraft:item_display", empty(), [0.0, 0.0]), 3000);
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
        ("minecraft:leash_knot", 4903, "parts"),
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

#[test]
fn zombie_families_apply_fixed_arm_rotations() {
    let catalog = EntityCatalog::builtin().unwrap();
    let resolved = catalog.resolve(&entity("minecraft:zombie", empty(), [0.0, 0.0]), 4903);
    assert_eq!(
        resolved.pose.part_rotations.get("right_arm"),
        Some(&[80.0, -5.7296, -5.7296])
    );
    assert_eq!(
        resolved.pose.part_rotations.get("left_arm"),
        Some(&[80.0, 5.7296, 5.7296])
    );
}

fn family(
    resolved: &blockscope_entity::ResolvedEntity,
) -> std::sync::Arc<blockscope_entity::ModelFamily> {
    match &resolved.model {
        ResolvedModel::Parts { family } => family.clone(),
        _ => panic!("expected parts model"),
    }
}

fn part<'a>(
    family: &'a blockscope_entity::ModelFamily,
    name: &str,
) -> &'a blockscope_entity::ModelPart {
    fn walk<'a>(
        parts: &'a [blockscope_entity::ModelPart],
        name: &str,
    ) -> Option<&'a blockscope_entity::ModelPart> {
        for part in parts {
            if part.name == name {
                return Some(part);
            }
            if let Some(found) = walk(&part.children, name) {
                return Some(found);
            }
        }
        None
    }
    walk(&family.parts, name).unwrap_or_else(|| panic!("part {name} not found"))
}

#[test]
fn villager_variants_select_adult_and_baby_families() {
    let catalog = EntityCatalog::builtin().unwrap();

    let adult = catalog.resolve(&entity("minecraft:villager", empty(), [0.0, 0.0]), 4903);
    assert_eq!(family(&adult).id, "villager_adult");
    assert_eq!(adult.variant.id, "default");

    let mut baby = NbtCompound::default();
    byte(&mut baby, "IsBaby", 1);
    let baby = catalog.resolve(&entity("minecraft:villager", baby, [0.0, 0.0]), 4903);
    assert_eq!(family(&baby).id, "villager_baby");
    assert_eq!(baby.variant.id, "baby");
}

#[test]
fn converted_rotations_use_y_up_conventions() {
    let catalog = EntityCatalog::builtin().unwrap();

    let villager = catalog.resolve(&entity("minecraft:villager", empty(), [0.0, 0.0]), 4903);
    let villager = family(&villager);
    assert!((part(&villager, "arms").rotation[0] - 42.971_836).abs() < 1e-4);
    assert!((part(&villager, "hat_rim").rotation[0] - 90.0).abs() < 1e-4);

    let piglin = catalog.resolve(&entity("minecraft:piglin", empty(), [0.0, 0.0]), 4903);
    let piglin = family(&piglin);
    assert!((part(&piglin, "right_ear").rotation[2] + 30.0).abs() < 1e-4);
    assert!((part(&piglin, "left_ear").rotation[2] - 30.0).abs() < 1e-4);
}

#[test]
fn baked_root_scales_and_offsets_are_applied() {
    let catalog = EntityCatalog::builtin().unwrap();
    let cases = [
        ("minecraft:villager", "villager_adult", 22.5, 31.875),
        ("minecraft:witch", "witch_adult", 22.5, 31.875),
        ("minecraft:husk", "husk_adult", 25.5, 34.0),
        (
            "minecraft:wither_skeleton",
            "wither_skeleton_adult",
            28.8,
            38.4,
        ),
    ];

    for (id, expected_family, pivot_y, top_y) in cases {
        let resolved = catalog.resolve(&entity(id, empty(), [0.0, 0.0]), 4903);
        let family = family(&resolved);
        assert_eq!(family.id, expected_family, "{id}");
        let head = part(&family, "head");
        assert_eq!(head.pivot[1], pivot_y, "{id}");
        assert_eq!(head.boxes[0].to[1], top_y, "{id}");
    }
}

#[test]
fn animal_and_monster_variants_resolve_exact_families() {
    let catalog = EntityCatalog::builtin().unwrap();

    let mut cow = NbtCompound::default();
    cow.insert(
        "variant".to_string(),
        NbtValue::String("minecraft:cold".to_string()),
    );
    let cow = catalog.resolve(&entity("minecraft:cow", cow, [0.0, 0.0]), 4903);
    assert_eq!(family(&cow).id, "cold_cow_adult");

    let mut warm_baby_cow = NbtCompound::default();
    byte(&mut warm_baby_cow, "IsBaby", 1);
    warm_baby_cow.insert(
        "variant".to_string(),
        NbtValue::String("minecraft:warm".to_string()),
    );
    let warm_baby_cow = catalog.resolve(&entity("minecraft:cow", warm_baby_cow, [0.0, 0.0]), 4903);
    assert_eq!(family(&warm_baby_cow).id, "warm_cow_baby");

    let mut sheared = NbtCompound::default();
    byte(&mut sheared, "Sheared", 1);
    let sheared = catalog.resolve(&entity("minecraft:sheep", sheared, [0.0, 0.0]), 4903);
    assert_eq!(family(&sheared).id, "sheep_adult_sheared");

    let mut horse = NbtCompound::default();
    int(&mut horse, "Variant", 2);
    let horse = catalog.resolve(&entity("minecraft:horse", horse, [0.0, 0.0]), 4903);
    assert_eq!(family(&horse).id, "horse_adult");
    match &horse.variant.model {
        VariantModel::Parts(parts) => {
            assert_eq!(parts.texture_selectors.len(), 2);
            assert_eq!(
                parts.texture_selectors[0]
                    .cases
                    .get("2")
                    .map(String::as_str),
                Some("entity/horse/horse_chestnut")
            );
            assert_eq!(
                parts.texture_selectors[1]
                    .cases
                    .get("1")
                    .map(String::as_str),
                Some("entity/horse/horse_markings_white")
            );
        }
        _ => panic!("expected parts model"),
    }

    let mut charged = NbtCompound::default();
    byte(&mut charged, "powered", 1);
    let charged = catalog.resolve(&entity("minecraft:creeper", charged, [0.0, 0.0]), 4903);
    assert_eq!(family(&charged).id, "creeper_charged");
}

#[test]
fn remaining_humanoids_resolve_exact_families() {
    let catalog = EntityCatalog::builtin().unwrap();
    let cases = [
        ("minecraft:wandering_trader", "wandering_trader_adult"),
        ("minecraft:pillager", "illager_adult"),
        ("minecraft:vindicator", "illager_adult"),
        ("minecraft:evoker", "illager_adult"),
        ("minecraft:illusioner", "illager_adult"),
        ("minecraft:witch", "witch_adult"),
        ("minecraft:piglin", "piglin_adult"),
        ("minecraft:piglin_brute", "piglin_brute_adult"),
        ("minecraft:zombified_piglin", "zombified_piglin_adult"),
        ("minecraft:zombie_villager", "zombie_villager_adult"),
        ("minecraft:giant", "zombie_adult"),
    ];

    for (id, expected) in cases {
        let resolved = catalog.resolve(&entity(id, empty(), [0.0, 0.0]), 4903);
        assert!(resolved.known, "{id}");
        assert_eq!(family(&resolved).id, expected, "{id}");
    }

    for model in ["slim", "wide"] {
        let mut profile = empty();
        profile.insert("id".into(), NbtValue::IntArray(vec![0, 0, 0, 15]));
        profile.insert("model".into(), NbtValue::String(model.into()));
        profile.insert(
            "texture".into(),
            NbtValue::String("example:entity/local_skin".into()),
        );
        let mut data = empty();
        data.insert("profile".into(), NbtValue::Compound(profile));
        let resolved = catalog.resolve(&entity("minecraft:mannequin", data, [0.0, 0.0]), 4903);
        assert!(resolved.known);
        assert_eq!(family(&resolved).id, format!("mannequin_{model}"));
    }
}

#[test]
fn giant_keeps_an_explicit_renderer_scale() {
    let catalog = EntityCatalog::builtin().unwrap();
    let resolved = catalog.resolve(&entity("minecraft:giant", empty(), [0.0, 0.0]), 4903);
    match &resolved.variant.model {
        VariantModel::Parts(parts) => assert_eq!(parts.scale, 6.0),
        _ => panic!("expected parts model"),
    }
    assert_eq!(resolved.dimensions.width, 3.6);
    assert_eq!(resolved.dimensions.height, 12.0);
}
