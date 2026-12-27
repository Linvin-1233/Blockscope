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
            }
        }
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
