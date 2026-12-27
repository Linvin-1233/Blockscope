use blockscope_entity::{EntityCatalog, ResolvedModel, Tint, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

fn companion(id: &str, age: i32, tamed: bool) -> Entity {
    let mut data = NbtCompound::default();
    data.insert("Age".into(), NbtValue::Int(age));
    data.insert("Sitting".into(), NbtValue::Byte(1));
    if tamed {
        data.insert("Owner".into(), NbtValue::IntArray(vec![1, 2, 3, 4]));
        data.insert("CollarColor".into(), NbtValue::Byte(11));
    }
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

#[test]
fn released_companions_resolve_without_version_fallback() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (_, version) in catalog.versions() {
        for species in ["cat", "wolf"] {
            for age in [-24000, 0] {
                let result = catalog.resolve(&companion(species, age, true), *version);
                assert!(!result.version_fallback, "{species}/{age}/{version}");
                assert!(!result.variant_fallback, "{species}/{age}/{version}");
                assert!(
                    result.entity_type.versions.contains(*version),
                    "{species}/{age}/{version}: {:?}",
                    result.entity_type.versions,
                );
            }
        }
    }
}

#[test]
fn unverified_snapshots_retain_the_previous_companion_fallback_entry() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, previous) in [
        (3577, 3463),
        (4188, 3463),
        (4190, 3463),
        (4555, 3463),
        (4557, 4556),
        (4672, 4671),
    ] {
        for species in ["cat", "wolf"] {
            let result = catalog.resolve(&companion(species, -24000, true), version);
            let previous = catalog
                .entity_types()
                .find(|entry| entry.id == result.entity_type.id && entry.versions.min == previous)
                .unwrap();
            let template = previous
                .variants
                .iter()
                .find(|variant| variant.id == result.variant.id)
                .unwrap();
            assert!(result.version_fallback, "{species}/{version}");
            assert_eq!(&result.variant, template, "{species}/{version}");
            assert!(
                !result.code_paths.contains("Sitting"),
                "{species}/{version}"
            );
        }
    }
}

#[test]
fn custom_companion_families_keep_their_own_parts_and_textures() {
    let catalog = EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[r#"{"schemaVersion":1,"entities":[{
            "id":"minecraft:cat","versions":{"min":4554,"max":4554},"category":"animal",
            "dimensions":{"width":0.6,"height":0.7},"defaultVariant":"default",
            "variants":[{"id":"default","model":{"kind":"parts","family":"cat_baby",
            "textures":["entity/cat/blue"]},"reviewed":false,"sourceVersion":"1.21.9"}]
        }]}"#],
        &[r#"{"schemaVersion":1,"families":[{
            "id":"cat_baby","textureSize":[16,16],"parts":[{"name":"custom_head",
            "boxes":[{"from":[0,0,0],"to":[1,1,1],"uv":[0,0]}]}],
            "reviewed":false,"sourceVersion":"1.21.9"
        }]}"#],
    )
    .unwrap();
    let result = catalog.resolve(&companion("cat", -24000, true), 4554);
    let ResolvedModel::Parts { family } = &result.model else {
        panic!("expected custom cat parts");
    };
    let VariantModel::Parts(parts) = &result.variant.model else {
        panic!("expected custom cat texture");
    };
    assert_eq!(family.all_part_names(), ["custom_head"]);
    assert_eq!(parts.textures, ["entity/cat/blue"]);
    assert!(!result.version_fallback);
}

#[test]
fn kitten_without_a_saved_variant_uses_the_default_black_coat() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3463, 4080, 4556, 4671] {
        let result = catalog.resolve(&companion("cat", -24000, false), version);
        let VariantModel::Parts(parts) = &result.variant.model else {
            panic!("expected cat parts");
        };
        assert_eq!(parts.textures, ["entity/cat/black"], "{version}");
    }
}

#[test]
fn adult_wolf_armor_uses_the_equipped_era_texture_and_sitting_pose() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, armor_key, expected, overlay, mirrored) in [
        (
            3837,
            "body_armor_item",
            "entity/wolf/wolf_armor",
            "entity/wolf/wolf_armor_overlay",
            false,
        ),
        (
            4080,
            "body_armor_item",
            "entity/equipment/wolf_body/armadillo_scute",
            "entity/equipment/wolf_body/armadillo_scute_overlay",
            false,
        ),
        (
            4435,
            "equipment",
            "entity/equipment/wolf_body/armadillo_scute",
            "entity/equipment/wolf_body/armadillo_scute_overlay",
            true,
        ),
        (
            4786,
            "equipment",
            "entity/equipment/wolf_body/armadillo_scute",
            "entity/equipment/wolf_body/armadillo_scute_overlay",
            true,
        ),
    ] {
        let mut wolf = companion("wolf", 0, true);
        wolf.data
            .insert("variant".into(), NbtValue::String("minecraft:ashen".into()));
        let mut components = NbtCompound::default();
        components.insert("minecraft:dyed_color".into(), NbtValue::Int(0x35aa68));
        components.insert("minecraft:damage".into(), NbtValue::Int(32));
        let mut armor = NbtCompound::default();
        armor.insert("id".into(), NbtValue::String("minecraft:wolf_armor".into()));
        armor.insert("count".into(), NbtValue::Int(1));
        armor.insert("components".into(), NbtValue::Compound(components));
        let armor = if armor_key == "equipment" {
            let mut equipment = NbtCompound::default();
            equipment.insert("body".into(), NbtValue::Compound(armor));
            equipment
        } else {
            armor
        };
        wolf.data
            .insert(armor_key.into(), NbtValue::Compound(armor));
        let result = catalog.resolve(&wolf, version);
        let VariantModel::Parts(parts) = &result.variant.model else {
            panic!("expected wolf parts");
        };
        assert_eq!(
            parts.textures,
            [
                "entity/wolf/wolf_ashen_tame",
                "entity/wolf/wolf_collar",
                expected,
                overlay,
                "entity/wolf/wolf_armor_crackiness_medium",
            ],
            "{version}",
        );
        assert_eq!(
            parts.texture_tints[1],
            Some(Tint::Fixed {
                color: "3c44aa".into()
            }),
        );
        assert!(result.code_paths.contains(armor_key));
        assert_eq!(
            result.pose.part_rotations["body"],
            result.pose.part_rotations["animal_armor_body"]
        );
        let ResolvedModel::Parts { family } = &result.model else {
            panic!("expected wolf family");
        };
        let right_leg = family
            .parts
            .iter()
            .find(|part| part.name == "animal_armor_right_front_leg")
            .unwrap();
        assert_eq!(right_leg.boxes[0].mirror, mirrored, "{version}");
        let body = family
            .parts
            .iter()
            .find(|part| part.name == "animal_armor_body")
            .unwrap();
        let dye = family
            .parts
            .iter()
            .find(|part| part.name == "animal_armor_overlay_body")
            .unwrap_or(body)
            .boxes
            .iter()
            .find(|cube| cube.texture == 3)
            .unwrap();
        assert!(dye.inflate > body.boxes[0].inflate, "{version}");
    }
}

#[test]
fn angry_wolves_use_the_saved_variant_only_after_the_registry_was_added() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, anger_key, expected) in [
        (3700, "AngerTime", "entity/wolf/wolf_angry"),
        (3837, "AngerTime", "entity/wolf/wolf_rusty_angry"),
        (4554, "AngerTime", "entity/wolf/wolf_rusty_angry"),
        (4671, "anger_end_time", "entity/wolf/wolf_rusty_angry"),
    ] {
        let mut wolf = companion("wolf", -24000, false);
        wolf.data
            .insert("variant".into(), NbtValue::String("minecraft:rusty".into()));
        wolf.data.insert(anger_key.into(), NbtValue::Long(100));
        let result = catalog.resolve(&wolf, version);
        let VariantModel::Parts(parts) = &result.variant.model else {
            panic!("expected wolf parts");
        };
        assert_eq!(parts.textures, [expected], "{version}");
        assert!(result.code_paths.contains(anger_key), "{version}");
        assert_eq!(result.pose.part_rotations["tail"], [-88.2, 0.0, 0.0]);
    }
}

#[test]
fn modern_wolf_tail_uses_saved_health_when_tame() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut wolf = companion("wolf", 0, true);
    wolf.data.insert("Health".into(), NbtValue::Float(20.0));
    let result = catalog.resolve(&wolf, 4786);
    assert_eq!(result.pose.part_rotations["tail"], [-63.0, 0.0, 0.0]);
    assert!(result.code_paths.contains("Health"));
}
