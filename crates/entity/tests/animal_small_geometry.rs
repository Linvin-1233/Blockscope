use blockscope_entity::{
    EntityCatalog, EntityType, EntityVariant, ModelFamily, ModelPart, PartsVariant, ResolvedEntity,
    ResolvedModel, VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::collections::BTreeSet;

fn catalog() -> EntityCatalog {
    EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[include_str!("../data/entities/animal_small.json")],
        &[
            include_str!("../data/models/animal/small_bat.json"),
            include_str!("../data/models/animal/small_bee.json"),
            include_str!("../data/models/animal/small_frog.json"),
            include_str!("../data/models/animal/small_parrot.json"),
        ],
    )
    .unwrap()
}

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn resolve(catalog: &EntityCatalog, id: &str, data: NbtCompound) -> ResolvedEntity {
    catalog.resolve(&entity(id, data), 4903)
}

fn modern_types(catalog: &EntityCatalog) -> impl Iterator<Item = &EntityType> {
    catalog
        .entity_types()
        .filter(|entry| entry.versions.contains(4903))
}

fn parts(resolved: &ResolvedEntity) -> &PartsVariant {
    match &resolved.variant.model {
        VariantModel::Parts(parts) => parts,
        _ => panic!("parts model required"),
    }
}

fn family(resolved: &ResolvedEntity) -> &ModelFamily {
    match &resolved.model {
        ResolvedModel::Parts { family } => family,
        _ => panic!("parts family required"),
    }
}

fn part<'a>(parts: &'a [ModelPart], name: &str) -> &'a ModelPart {
    fn find<'a>(parts: &'a [ModelPart], name: &str) -> Option<&'a ModelPart> {
        parts.iter().find_map(|part| {
            if part.name == name {
                Some(part)
            } else {
                find(&part.children, name)
            }
        })
    }
    find(parts, name).unwrap_or_else(|| panic!("missing part {name}"))
}

fn dimensions(part: &ModelPart, index: usize) -> [f32; 3] {
    let cube = &part.boxes[index];
    std::array::from_fn(|axis| cube.to[axis] - cube.from[axis])
}

fn close(actual: [f32; 3], expected: [f32; 3]) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 0.0002,
            "{actual:?} != {expected:?}"
        );
    }
}

fn variant_ids(entity_type: &blockscope_entity::EntityType) -> Vec<&str> {
    entity_type
        .variants
        .iter()
        .map(|variant: &std::sync::Arc<EntityVariant>| variant.id.as_str())
        .collect()
}

fn scalar_key(value: &NbtValue) -> Option<String> {
    match value {
        NbtValue::String(value) => Some(
            value
                .rsplit_once(':')
                .map_or(value.as_str(), |(_, value)| value)
                .to_string(),
        ),
        NbtValue::Byte(value) => Some(value.to_string()),
        NbtValue::Short(value) => Some(value.to_string()),
        NbtValue::Int(value) => Some(value.to_string()),
        NbtValue::Long(value) => Some(value.to_string()),
        _ => None,
    }
}

// Mirrors the material catalog selector semantics so tests exercise NBT paths.
fn selected_textures(parts: &PartsVariant, entity: &Entity) -> Vec<String> {
    let mut selected = parts.textures.clone();
    for selector in &parts.texture_selectors {
        let key = selector.source.get(&entity.data).and_then(scalar_key);
        if let Some(path) = key
            .and_then(|key| selector.cases.get(&key).cloned())
            .or_else(|| selector.default.clone())
        {
            selected[selector.slot] = path;
        }
    }
    selected
}

#[test]
fn small_animals_register_exact_ids_versions_dimensions_and_unreviewed_sources() {
    let catalog = catalog();
    let types: Vec<_> = modern_types(&catalog).collect();
    assert_eq!(
        types
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        [
            "minecraft:bat",
            "minecraft:bee",
            "minecraft:frog",
            "minecraft:parrot"
        ]
    );

    for (id, width, height) in [
        ("minecraft:bat", 0.5, 0.9),
        ("minecraft:bee", 0.55, 0.5),
        ("minecraft:frog", 0.5, 0.5),
        ("minecraft:parrot", 0.5, 0.9),
    ] {
        let entity_type = types.iter().find(|entry| entry.id == id).unwrap();
        assert_eq!(entity_type.versions.min, 4786);
        assert_eq!(entity_type.versions.max, Some(5023));
        assert_eq!(entity_type.dimensions.width, width, "{id}");
        assert_eq!(entity_type.dimensions.height, height, "{id}");
        assert_eq!(entity_type.category.as_str(), "animal", "{id}");
        for variant in &entity_type.variants {
            assert!(!variant.reviewed, "{id}:{} reviewed", variant.id);
            assert_eq!(variant.source_version, "26.2", "{id}:{}", variant.id);
        }
    }

    let modern_families: BTreeSet<_> = types
        .iter()
        .flat_map(|entry| entry.variants.iter())
        .filter_map(|variant| match &variant.model {
            VariantModel::Parts(parts) => Some(parts.family.as_str()),
            _ => None,
        })
        .collect();
    for family in catalog
        .families()
        .filter(|family| modern_families.contains(family.id.as_str()))
    {
        assert!(!family.reviewed, "{} reviewed", family.id);
        assert_eq!(family.source_version, "26.2", "{}", family.id);
    }
}

#[test]
fn bat_bat_flags_selects_hanging_pose_and_preserves_baked_ear_and_wing_planes() {
    let catalog = catalog();
    let type_entry = modern_types(&catalog)
        .find(|entry| entry.id == "minecraft:bat")
        .unwrap();
    assert_eq!(variant_ids(type_entry), ["resting", "default"]);

    for (flags, expected_family) in [(0, "bat_adult"), (1, "bat_resting")] {
        let mut data = NbtCompound::default();
        data.insert("BatFlags".to_string(), NbtValue::Byte(flags));
        let resolved = resolve(&catalog, "bat", data);
        assert_eq!(family(&resolved).id, expected_family);
        assert_eq!(parts(&resolved).textures, ["entity/bat/bat"]);
        assert_eq!(resolved.dimensions.width, 0.5);
        assert_eq!(resolved.dimensions.height, 0.9);
    }

    let resting = resolve(&catalog, "bat", {
        let mut data = NbtCompound::default();
        data.insert("BatFlags".to_string(), NbtValue::Byte(1));
        data
    });
    let resting_family = family(&resting);
    assert_eq!(resting_family.texture_size, [32, 32]);

    let head = part(&resting_family.parts, "head");
    close(head.pivot, [0.0, 7.5, 0.0]);
    close(head.rotation, [-180.0, 0.0, 0.0]);
    close(dimensions(head, 0), [4.0, 3.0, 2.0]);
    assert_eq!(head.boxes[0].uv, [0.0, 7.0]);
    let ear = part(&resting_family.parts, "right_ear");
    close(dimensions(ear, 0), [3.0, 5.0, 0.0]);
    assert_eq!(ear.boxes[0].uv, [1.0, 15.0]);

    let body = part(&resting_family.parts, "body");
    close(body.pivot, [0.0, 7.5, 0.0]);
    close(body.rotation, [-180.0, 0.0, 0.0]);
    let wing = part(&resting_family.parts, "right_wing");
    close(wing.pivot, [-1.5, 7.5, 1.0]);
    close(wing.rotation, [0.0, -9.9981, 0.0]);
    close(dimensions(wing, 0), [2.0, 7.0, 0.0]);
    assert_eq!(wing.boxes[0].uv, [12.0, 0.0]);
    let tip = part(&resting_family.parts, "right_wing_tip");
    close(tip.rotation, [0.0, -120.0003, 0.0]);
    close(dimensions(tip, 0), [6.0, 8.0, 0.0]);

    let flying = resolve(&catalog, "bat", NbtCompound::default());
    let flying = family(&flying);
    let head = part(&flying.parts, "head");
    close(head.pivot, [0.0, 7.0, 0.0]);
    close(head.rotation, [0.0, 0.0, 0.0]);
    let wing = part(&flying.parts, "right_wing");
    close(wing.pivot, [-1.5, 7.0, 0.0]);
    close(wing.rotation, [0.0, 0.0, 0.0]);
}

#[test]
fn bee_saved_age_nectar_and_anger_select_eight_textures_including_baby() {
    let catalog = catalog();
    let type_entry = modern_types(&catalog)
        .find(|entry| entry.id == "minecraft:bee")
        .unwrap();
    assert_eq!(
        variant_ids(type_entry),
        [
            "angry_nectar_baby",
            "angry_baby",
            "nectar_baby",
            "baby",
            "angry_nectar",
            "angry",
            "nectar",
            "default"
        ]
    );

    let cases = [
        (
            -1,
            true,
            true,
            "angry_nectar_baby",
            "bee_baby",
            "entity/bee/bee_angry_nectar_baby",
        ),
        (
            -1,
            true,
            false,
            "angry_baby",
            "bee_baby",
            "entity/bee/bee_angry_baby",
        ),
        (
            -1,
            false,
            true,
            "nectar_baby",
            "bee_baby",
            "entity/bee/bee_nectar_baby",
        ),
        (-1, false, false, "baby", "bee_baby", "entity/bee/bee_baby"),
        (
            0,
            true,
            true,
            "angry_nectar",
            "bee_adult",
            "entity/bee/bee_angry_nectar",
        ),
        (0, true, false, "angry", "bee_adult", "entity/bee/bee_angry"),
        (
            0,
            false,
            true,
            "nectar",
            "bee_adult",
            "entity/bee/bee_nectar",
        ),
        (0, false, false, "default", "bee_adult", "entity/bee/bee"),
    ];
    for (age, angry, nectar, variant, expected_family, texture) in cases {
        let mut data = NbtCompound::default();
        data.insert("Age".to_string(), NbtValue::Int(age));
        data.insert("HasNectar".to_string(), NbtValue::Byte(nectar as i8));
        data.insert(
            "anger_end_time".to_string(),
            NbtValue::Long(if angry { 10_000 } else { -1 }),
        );
        let resolved = resolve(&catalog, "bee", data);
        assert_eq!(
            resolved.variant.id, variant,
            "age={age} angry={angry} nectar={nectar}"
        );
        assert_eq!(family(&resolved).id, expected_family);
        assert_eq!(parts(&resolved).textures, [texture]);
        assert_eq!(resolved.dimensions.width, 0.55);
        assert_eq!(resolved.dimensions.height, 0.5);
    }

    let mut legacy_baby = NbtCompound::default();
    legacy_baby.insert("Age".to_string(), NbtValue::Int(100));
    legacy_baby.insert("IsBaby".to_string(), NbtValue::Byte(1));
    legacy_baby.insert("HasNectar".to_string(), NbtValue::Byte(0));
    legacy_baby.insert("anger_end_time".to_string(), NbtValue::Long(-1));
    let legacy = resolve(&catalog, "bee", legacy_baby);
    assert_eq!(legacy.variant.id, "baby");

    let mut legacy_anger = NbtCompound::default();
    legacy_anger.insert("Age".to_string(), NbtValue::Int(0));
    legacy_anger.insert("HasNectar".to_string(), NbtValue::Byte(0));
    legacy_anger.insert("AngerTime".to_string(), NbtValue::Int(200));
    let legacy = resolve(&catalog, "bee", legacy_anger);
    assert_eq!(legacy.variant.id, "angry");
    assert_eq!(parts(&legacy).textures, ["entity/bee/bee_angry"]);

    let adult = resolve(&catalog, "bee", {
        let mut data = NbtCompound::default();
        data.insert("Age".to_string(), NbtValue::Int(0));
        data.insert("HasNectar".to_string(), NbtValue::Byte(0));
        data.insert("anger_end_time".to_string(), NbtValue::Long(-1));
        data
    });
    let adult_family = family(&adult);
    assert_eq!(adult_family.texture_size, [64, 64]);
    let body = part(&adult_family.parts, "body");
    close(dimensions(body, 0), [7.0, 7.0, 10.0]);
    assert_eq!(body.boxes[0].uv, [0.0, 0.0]);
    let wing = part(&adult_family.parts, "right_wing");
    close(dimensions(wing, 0), [9.0, 0.0, 6.0]);
    assert_eq!(wing.boxes[0].uv, [0.0, 18.0]);
    assert_eq!(wing.boxes[0].inflate, 0.001);
    assert!(!wing.boxes[0].mirror);
    assert!(part(&adult_family.parts, "left_wing").boxes[0].mirror);

    let stinger = part(&adult_family.parts, "stinger");
    let visible = stinger.visible_when.as_ref().unwrap();
    let mut stung = NbtCompound::default();
    stung.insert("HasStung".to_string(), NbtValue::Byte(1));
    let stung = entity("bee", stung);
    assert!(!visible.evaluate(&stung));
    let unarmed = entity("bee", NbtCompound::default());
    assert!(visible.evaluate(&unarmed));

    let baby = resolve(&catalog, "bee", {
        let mut data = NbtCompound::default();
        data.insert("Age".to_string(), NbtValue::Int(-1));
        data.insert("HasNectar".to_string(), NbtValue::Byte(0));
        data.insert("anger_end_time".to_string(), NbtValue::Long(-1));
        data
    });
    let baby_family = family(&baby);
    assert_eq!(baby_family.texture_size, [32, 32]);
    let bone = part(&baby_family.parts, "bone");
    close(dimensions(bone, 0), [1.0, 2.0, 2.0]);
    assert_eq!(bone.boxes[0].uv, [6.0, 12.0]);
    close(dimensions(bone, 1), [1.0, 2.0, 2.0]);
    assert_eq!(bone.boxes[1].uv, [0.0, 12.0]);
    let body = part(&baby_family.parts, "body");
    close(dimensions(body, 0), [4.0, 4.0, 5.0]);
    assert_eq!(body.boxes[0].uv, [0.0, 0.0]);
    let wing = part(&baby_family.parts, "right_wing");
    close(wing.rotation, [-12.5019, 20.002, 0.0]);
    assert_eq!(wing.boxes[0].uv, [3.0, 9.0]);
}

#[test]
fn frog_variant_selects_three_textures_and_26_2_has_no_baby_model() {
    let catalog = catalog();
    let type_entry = modern_types(&catalog)
        .find(|entry| entry.id == "minecraft:frog")
        .unwrap();
    assert_eq!(variant_ids(type_entry), ["cold", "warm", "default"]);

    let cases = [
        (None, "default", "entity/frog/frog_temperate"),
        (
            Some("minecraft:temperate"),
            "default",
            "entity/frog/frog_temperate",
        ),
        (Some("minecraft:warm"), "warm", "entity/frog/frog_warm"),
        (Some("minecraft:cold"), "cold", "entity/frog/frog_cold"),
    ];
    for (variant, expected_variant, texture) in cases {
        let mut data = NbtCompound::default();
        if let Some(variant) = variant {
            data.insert("variant".to_string(), NbtValue::String(variant.to_string()));
        }
        let resolved = resolve(&catalog, "frog", data);
        assert_eq!(resolved.variant.id, expected_variant);
        assert_eq!(family(&resolved).id, "frog_adult");
        assert_eq!(parts(&resolved).textures, [texture]);
        assert_eq!(resolved.dimensions.width, 0.5);
        assert_eq!(resolved.dimensions.height, 0.5);
    }

    let mut baby_age = NbtCompound::default();
    baby_age.insert("Age".to_string(), NbtValue::Int(-24000));
    baby_age.insert(
        "variant".to_string(),
        NbtValue::String("minecraft:cold".to_string()),
    );
    let adult_for_age = resolve(&catalog, "frog", baby_age);
    assert_eq!(adult_for_age.variant.id, "cold");
    assert_eq!(family(&adult_for_age).id, "frog_adult");

    let frog_family = family(&adult_for_age);
    assert_eq!(frog_family.texture_size, [48, 48]);
    assert!(!frog_family.all_part_names().contains(&"root"));

    let body = part(&frog_family.parts, "body");
    close(body.pivot, [0.0, 2.0, 4.0]);
    close(dimensions(body, 0), [7.0, 3.0, 9.0]);
    assert_eq!(body.boxes[0].uv, [3.0, 1.0]);
    close(dimensions(body, 1), [7.0, 0.0, 9.0]);
    assert_eq!(body.boxes[1].uv, [23.0, 22.0]);

    let head = part(&frog_family.parts, "head");
    close(head.pivot, [0.0, 4.0, 3.0]);
    close(dimensions(head, 0), [7.0, 0.0, 9.0]);
    assert_eq!(head.boxes[0].uv, [23.0, 13.0]);
    close(dimensions(head, 1), [7.0, 3.0, 9.0]);
    assert_eq!(head.boxes[1].uv, [0.0, 13.0]);

    let croaking = part(&frog_family.parts, "croaking_body");
    close(dimensions(croaking, 0), [7.0, 2.0, 3.0]);
    assert_eq!(croaking.boxes[0].uv, [26.0, 5.0]);
    assert_eq!(croaking.boxes[0].inflate, -0.1);

    let right_hand = part(&frog_family.parts, "right_hand");
    close(dimensions(right_hand, 0), [8.0, 0.0, 8.0]);
    assert_eq!(right_hand.boxes[0].uv, [2.0, 40.0]);
    let left_hand = part(&frog_family.parts, "left_hand");
    close(dimensions(left_hand, 0), [8.0, 0.0, 8.0]);
    assert_eq!(left_hand.boxes[0].uv, [18.0, 40.0]);
}

#[test]
fn parrot_variant_and_sitting_select_five_textures_and_static_rest_pose() {
    let catalog = catalog();
    let type_entry = modern_types(&catalog)
        .find(|entry| entry.id == "minecraft:parrot")
        .unwrap();
    assert_eq!(variant_ids(type_entry), ["sitting", "default"]);

    let colors = [
        (0, "entity/parrot/parrot_red_blue"),
        (1, "entity/parrot/parrot_blue"),
        (2, "entity/parrot/parrot_green"),
        (3, "entity/parrot/parrot_yellow_blue"),
        (4, "entity/parrot/parrot_grey"),
    ];
    for (variant, texture) in colors {
        for sitting in [false, true] {
            let mut data = NbtCompound::default();
            data.insert("Variant".to_string(), NbtValue::Int(variant));
            data.insert("Sitting".to_string(), NbtValue::Byte(sitting as i8));
            let entity = entity("parrot", data);
            let resolved = catalog.resolve(&entity, 4903);
            assert_eq!(
                resolved.variant.id,
                if sitting { "sitting" } else { "default" }
            );
            assert_eq!(
                family(&resolved).id,
                if sitting {
                    "parrot_sitting"
                } else {
                    "parrot_adult"
                }
            );
            let selected = selected_textures(parts(&resolved), &entity);
            assert_eq!(selected, [texture], "variant={variant} sitting={sitting}");
            assert_eq!(resolved.dimensions.width, 0.5);
            assert_eq!(resolved.dimensions.height, 0.9);
        }
    }

    let mut missing = NbtCompound::default();
    missing.insert("Sitting".to_string(), NbtValue::Byte(0));
    let missing_entity = entity("parrot", missing);
    let default = catalog.resolve(&missing_entity, 4903);
    assert_eq!(default.variant.id, "default");
    assert_eq!(
        selected_textures(parts(&default), &missing_entity),
        ["entity/parrot/parrot_red_blue"]
    );

    let mut baby = NbtCompound::default();
    baby.insert("Age".to_string(), NbtValue::Int(-24000));
    baby.insert("Sitting".to_string(), NbtValue::Byte(0));
    let baby = resolve(&catalog, "parrot", baby);
    assert_eq!(baby.variant.id, "default");
    assert_eq!(family(&baby).id, "parrot_adult");

    let standing = family(&default);
    assert_eq!(standing.texture_size, [32, 32]);
    assert_eq!(standing.pose.head_part.as_deref(), Some("head"));
    let head = part(&standing.parts, "head");
    close(head.pivot, [0.0, 8.31, -2.76]);
    close(dimensions(head, 0), [2.0, 3.0, 2.0]);
    assert_eq!(head.boxes[0].uv, [2.0, 2.0]);
    let body = part(&standing.parts, "body");
    close(body.pivot, [0.0, 7.5, -3.0]);
    close(body.rotation, [-28.2869, 0.0, 0.0]);
    close(dimensions(body, 0), [3.0, 6.0, 3.0]);
    assert_eq!(body.boxes[0].uv, [2.0, 8.0]);
    let wing = part(&standing.parts, "right_wing");
    close(wing.rotation, [39.9982, -180.0, 0.0]);
    close(dimensions(wing, 0), [1.0, 5.0, 3.0]);
    assert_eq!(wing.boxes[0].uv, [19.0, 8.0]);

    let sitting = resolve(&catalog, "parrot", {
        let mut data = NbtCompound::default();
        data.insert("Variant".to_string(), NbtValue::Int(2));
        data.insert("Sitting".to_string(), NbtValue::Byte(1));
        data
    });
    let sitting = family(&sitting);
    assert_eq!(sitting.pose.head_part.as_deref(), Some("head"));
    close(part(&sitting.parts, "head").pivot, [0.0, 6.41, -2.76]);
    close(part(&sitting.parts, "body").pivot, [0.0, 5.6, -3.0]);
    close(
        part(&sitting.parts, "left_leg").rotation,
        [-88.2869, 0.0, 0.0],
    );
    close(part(&sitting.parts, "tail").rotation, [-88.1552, 0.0, 0.0]);
    close(
        part(&sitting.parts, "right_wing").rotation,
        [39.9982, -180.0, -5.0019],
    );
    close(
        part(&sitting.parts, "left_wing").rotation,
        [39.9982, -180.0, 5.0019],
    );
}

#[test]
fn small_animal_texture_set_is_exactly_the_26_2_jar_entity_textures() {
    let catalog = catalog();
    let mut actual = BTreeSet::new();
    for entity_type in modern_types(&catalog) {
        for variant in &entity_type.variants {
            let VariantModel::Parts(parts) = &variant.model else {
                panic!("parts model required");
            };
            for texture in &parts.textures {
                actual.insert(texture.clone());
            }
            for selector in &parts.texture_selectors {
                actual.extend(selector.cases.values().cloned());
                if let Some(default) = &selector.default {
                    actual.insert(default.clone());
                }
            }
        }
    }

    let expected = BTreeSet::from([
        "entity/bat/bat".to_string(),
        "entity/bee/bee".to_string(),
        "entity/bee/bee_angry".to_string(),
        "entity/bee/bee_angry_nectar".to_string(),
        "entity/bee/bee_nectar".to_string(),
        "entity/bee/bee_baby".to_string(),
        "entity/bee/bee_angry_baby".to_string(),
        "entity/bee/bee_angry_nectar_baby".to_string(),
        "entity/bee/bee_nectar_baby".to_string(),
        "entity/frog/frog_temperate".to_string(),
        "entity/frog/frog_warm".to_string(),
        "entity/frog/frog_cold".to_string(),
        "entity/parrot/parrot_red_blue".to_string(),
        "entity/parrot/parrot_blue".to_string(),
        "entity/parrot/parrot_green".to_string(),
        "entity/parrot/parrot_yellow_blue".to_string(),
        "entity/parrot/parrot_grey".to_string(),
    ]);
    assert_eq!(
        actual, expected,
        "unexpected or missing 26.2 texture paths; verify every path exists in the jar"
    );
}

#[test]
fn small_animals_have_a_versioned_renderer_in_every_intermediate_release() {
    let catalog = EntityCatalog::builtin().unwrap();
    let releases = [
        3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554,
        4556,
    ];
    let mut missing = Vec::new();
    for data_version in releases {
        for id in ["bat", "bee", "parrot"] {
            let resolved = catalog.resolve(&entity(id, NbtCompound::default()), data_version);
            if !resolved.known || resolved.version_fallback || resolved.variant_fallback {
                missing.push((id, data_version));
            }
        }
    }
    assert!(missing.is_empty(), "fallback renderers: {missing:?}");
}

#[test]
fn intermediate_bats_follow_the_retexture_scale_change_and_saved_resting_bit() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, size, scale) in [(3578, [64, 64], 0.35), (3698, [32, 32], 1.0)] {
        for (flags, variant) in [(2, "default"), (3, "resting")] {
            let mut data = NbtCompound::default();
            data.insert("BatFlags".into(), NbtValue::Byte(flags));
            let bat = catalog.resolve(&entity("bat", data), version);
            assert_eq!(
                bat.variant.id, variant,
                "DataVersion {version} flags={flags}"
            );
            assert_eq!(bat.pose.scale, scale);
            assert_eq!(parts(&bat).textures, ["entity/bat"]);
            assert_eq!(family(&bat).texture_size, size);
            let body = part(&family(&bat).parts, "body");
            if flags & 1 != 0 {
                close(body.rotation, [-180.0, 0.0, 0.0]);
            } else if version == 3578 {
                close(body.rotation, [-53.5944, 0.0, 0.0]);
            } else {
                close(bat.pose.part_rotations["body"], [-40.0, 0.0, 0.0]);
                close(bat.pose.part_rotations["right_wing"], [0.0, 85.0, 0.0]);
            }
        }
    }
}

#[test]
fn pre_26_baby_bee_keeps_adult_uvs_and_all_four_materials() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3463, 3465, 3578, 3955, 4080, 4556] {
        for (anger, nectar, texture) in [
            (0, 0, "entity/bee/bee"),
            (0, 1, "entity/bee/bee_nectar"),
            (20, 0, "entity/bee/bee_angry"),
            (20, 1, "entity/bee/bee_angry_nectar"),
        ] {
            let mut data = NbtCompound::default();
            data.insert("AngerTime".into(), NbtValue::Int(anger));
            data.insert("HasNectar".into(), NbtValue::Byte(nectar));
            data.insert("HasStung".into(), NbtValue::Byte(1));
            let adult = catalog.resolve(&entity("bee", data.clone()), version);
            data.insert("Age".into(), NbtValue::Int(-24_000));
            let entity = entity("bee", data);
            let baby = catalog.resolve(&entity, version);
            assert_eq!(parts(&baby).textures, [texture], "DataVersion {version}");
            assert_eq!(parts(&adult).textures, [texture]);
            assert_eq!(baby.pose.scale, 0.5, "DataVersion {version}");
            assert_eq!(family(&baby), family(&adult));
            assert_eq!(adult.dimensions.width, 0.7);
            assert_eq!(adult.dimensions.height, 0.6);
            assert_eq!(adult.pose.scale, 1.0);
            let baby_family = family(&baby);
            assert_eq!(baby_family.texture_size, [64, 64]);
            let stinger = part(&baby_family.parts, "stinger");
            assert!(!stinger.visible_when.as_ref().unwrap().evaluate(&entity));
        }
    }
}

#[test]
fn spring_bee_uses_the_anger_deadline_for_both_atlas_sizes() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [4786, 4788, 4790, 4903, 5023] {
        let mut data = NbtCompound::default();
        data.insert("anger_end_time".into(), NbtValue::Long(-1));
        data.insert("AngerTime".into(), NbtValue::Int(200));
        data.insert("HasNectar".into(), NbtValue::Byte(1));
        let adult = catalog.resolve(&entity("bee", data.clone()), version);
        assert_eq!(parts(&adult).textures, ["entity/bee/bee_nectar"]);
        assert_eq!(family(&adult).texture_size, [64, 64]);
        data.insert("Age".into(), NbtValue::Int(-24_000));
        let baby = catalog.resolve(&entity("bee", data), version);
        assert_eq!(parts(&baby).textures, ["entity/bee/bee_nectar_baby"]);
        assert_eq!(family(&baby).texture_size, [32, 32]);
        assert_eq!(baby.pose.scale, 1.0);
    }
}

#[test]
fn intermediate_parrot_uses_saved_pose_and_clamps_its_color_without_a_baby_model() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3578, 3955, 4080, 4556] {
        for (sitting, grounded, expected_pivot, leg_pitch) in [
            (0, 1, [0.0, 8.31, -2.76], 1.7131),
            (0, 0, [0.0, 8.31, -2.76], -38.2869),
            (1, 0, [0.0, 6.41, -2.76], -88.2869),
        ] {
            for (variant, texture) in [
                (-1, "entity/parrot/parrot_red_blue"),
                (3, "entity/parrot/parrot_yellow_blue"),
                (i32::MAX, "entity/parrot/parrot_grey"),
            ] {
                let mut data = NbtCompound::default();
                data.insert("Variant".into(), NbtValue::Int(variant));
                data.insert("Sitting".into(), NbtValue::Byte(sitting));
                data.insert("OnGround".into(), NbtValue::Byte(grounded));
                data.insert("Age".into(), NbtValue::Int(-24_000));
                let entity = entity("parrot", data);
                let parrot = catalog.resolve(&entity, version);
                assert_eq!(parrot.pose.scale, 1.0);
                assert_eq!(selected_textures(parts(&parrot), &entity), [texture]);
                let family = family(&parrot);
                close(part(&family.parts, "head").pivot, expected_pivot);
                close(part(&family.parts, "body").rotation, [-28.2869, 0.0, 0.0]);
                for (name, expected_rotation) in [
                    ("right_wing", [39.9982, -180.0, -5.0019]),
                    ("left_leg", [leg_pitch, 0.0, 0.0]),
                ] {
                    let base = part(&family.parts, name).rotation;
                    let rotation = parrot.pose.part_rotations.get(name).unwrap_or(&base);
                    close(*rotation, expected_rotation);
                }
            }
        }
    }
}

#[test]
fn bee_1_21_11_uses_adult_uvs_and_prefers_the_saved_anger_deadline() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (deadline, legacy_anger, nectar, texture) in [
        (Some(-1), 200, 0, "entity/bee/bee"),
        (Some(-1), 200, 1, "entity/bee/bee_nectar"),
        (Some(400), 0, 0, "entity/bee/bee_angry"),
        (None, 200, 1, "entity/bee/bee_angry_nectar"),
    ] {
        let mut data = NbtCompound::default();
        if let Some(deadline) = deadline {
            data.insert("anger_end_time".into(), NbtValue::Long(deadline));
        }
        data.insert("AngerTime".into(), NbtValue::Int(legacy_anger));
        data.insert("HasNectar".into(), NbtValue::Byte(nectar));

        let adult = catalog.resolve(&entity("bee", data.clone()), 4671);
        assert_eq!(parts(&adult).textures, [texture]);
        assert_eq!(adult.dimensions.width, 0.7);
        assert_eq!(adult.dimensions.height, 0.6);
        assert_eq!(adult.pose.scale, 1.0);

        data.insert("Age".into(), NbtValue::Int(-24_000));
        let baby = catalog.resolve(&entity("bee", data), 4671);
        assert!(!baby.version_fallback && !baby.variant_fallback);
        assert_eq!(parts(&baby).textures, [texture]);
        assert_eq!(baby.pose.scale, 0.5);
        assert_eq!(family(&baby), family(&adult));
        assert_eq!(family(&baby).texture_size, [64, 64]);
    }
}

#[test]
fn bat_1_21_11_uses_unscaled_flying_and_hanging_geometry_with_the_legacy_texture() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (flags, expected_variant, expected_family) in
        [(0, "default", "bat_adult"), (3, "resting", "bat_resting")]
    {
        let mut data = NbtCompound::default();
        data.insert("BatFlags".into(), NbtValue::Byte(flags));
        let bat = catalog.resolve(&entity("bat", data), 4671);
        assert!(!bat.version_fallback && !bat.variant_fallback);
        assert_eq!(bat.pose.scale, 1.0);
        assert_eq!(bat.variant.id, expected_variant);
        assert_eq!(family(&bat).id, expected_family);
        assert_eq!(family(&bat).texture_size, [32, 32]);
        assert_eq!(
            catalog.texture_path(&parts(&bat).textures[0], 4671),
            "entity/bat"
        );
    }
}
