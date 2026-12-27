use blockscope_entity::{EntityCatalog, ModelFamily, ResolvedModel, Tint, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

const VERSIONS: [i32; 6] = [4325, 4435, 4438, 4440, 4554, 4556];

fn entity(species: &str, fields: &[(&str, NbtValue)]) -> Entity {
    let mut data = NbtCompound::default();
    for (name, value) in fields {
        data.insert((*name).into(), value.clone());
    }
    Entity {
        id: format!("minecraft:{species}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn family(model: &ResolvedModel) -> &ModelFamily {
    let ResolvedModel::Parts { family } = model else {
        panic!("expected farm animal geometry");
    };
    family
}

#[test]
fn spring_farm_coats_use_native_adult_and_baby_atlases() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in VERSIONS {
        for (species, atlas, baby_scale, boxes) in [
            ("chicken", [64, 32], 0.5025126, [1, 1, 2]),
            ("cow", [64, 64], 0.5, [2, 2, 3]),
            ("pig", [64, 64], 0.5, [1, 1, 2]),
        ] {
            for age in [0, -1] {
                for (index, coat) in ["temperate", "warm", "cold"].into_iter().enumerate() {
                    let mut animal = entity(species, &[("Age", NbtValue::Int(age))]);
                    // The default layer also handles animals saved without a variant.
                    if index != 0 {
                        animal.data.insert(
                            "variant".into(),
                            NbtValue::String(format!("minecraft:{coat}")),
                        );
                    }
                    let resolved = catalog.resolve(&animal, version);
                    let VariantModel::Parts(parts) = &resolved.variant.model else {
                        panic!("expected coat material");
                    };
                    assert_eq!(
                        catalog.texture_path(&parts.textures[0], version),
                        format!("entity/{species}/{coat}_{species}"),
                        "{species}/{age}/{coat}/{version}"
                    );
                    assert!(!resolved.version_fallback, "{species}/{version}");
                    let model = family(&resolved.model);
                    assert_eq!(model.texture_size, atlas);
                    let body = model.parts.iter().find(|part| part.name == "body").unwrap();
                    assert_eq!(body.scale, [if age < 0 { baby_scale } else { 1.0 }; 3]);
                    assert_eq!(body.boxes.len(), boxes[index]);
                    let coat_uv = match (species, coat) {
                        ("chicken", _) => [0.0, 9.0],
                        ("cow", "cold") => [20.0, 32.0],
                        ("cow", _) => [18.0, 4.0],
                        _ => [28.0, 8.0],
                    };
                    assert_eq!(body.boxes[0].uv, coat_uv, "{species}/{coat}/{version}");
                    if species == "cow" {
                        let head = model.parts.iter().find(|part| part.name == "head").unwrap();
                        assert_eq!(head.boxes.len(), [4, 6, 2][index]);
                    }
                }
            }
        }
    }
}

#[test]
fn spring_sheep_use_separate_wool_and_undercoat_for_both_ages() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, ages) in VERSIONS
        .into_iter()
        .map(|version| (version, [0, -1].as_slice()))
        .chain([(4671, [0, -1].as_slice())])
    {
        for &age in ages {
            for (sheared, dye) in [(false, 0), (false, 14), (true, 14)] {
                let animal = entity(
                    "sheep",
                    &[
                        ("Age", NbtValue::Int(age)),
                        ("Color", NbtValue::Byte(dye)),
                        ("Sheared", NbtValue::Byte(i8::from(sheared))),
                    ],
                );
                let resolved = catalog.resolve(&animal, version);
                let VariantModel::Parts(parts) = &resolved.variant.model else {
                    panic!("expected sheep materials");
                };
                let mut textures = vec!["entity/sheep/sheep"];
                if !sheared {
                    textures.push("entity/sheep/sheep_wool");
                }
                if dye != 0 {
                    textures.push("entity/sheep/sheep_wool_undercoat");
                }
                assert_eq!(parts.textures, textures, "{age}/{sheared}/{dye}/{version}");
                assert!(!resolved.version_fallback, "{version}");
                let model = family(&resolved.model);
                assert_eq!(model.texture_size, [64, 32]);
                let leg = model
                    .parts
                    .iter()
                    .find(|part| part.name == "right_front_leg")
                    .unwrap();
                assert_eq!(leg.scale, [if age < 0 { 0.5 } else { 1.0 }; 3]);
                assert_eq!(leg.boxes[0].mirror, version != 4325);
                if !sheared {
                    assert_eq!(leg.boxes[1].inflate, 0.5);
                    assert!(!leg.boxes[1].mirror);
                }
                if dye != 0 {
                    let undercoat = leg.boxes.last().unwrap();
                    assert_eq!(undercoat.texture, textures.len() - 1);
                    assert!(
                        undercoat.inflate > leg.boxes[0].inflate,
                        "undercoat must clear the skin surface at {age}/{version}"
                    );
                }
                if textures.len() > 1 {
                    let color = if dye == 0 { "e6e6e6" } else { "84221c" };
                    assert_eq!(
                        parts.texture_tints.last(),
                        Some(&Some(Tint::Fixed {
                            color: color.into()
                        }))
                    );
                }
            }
        }
    }
}

#[test]
fn historical_mooshrooms_use_the_cow_atlas_of_their_release_and_keep_adult_mushrooms() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in VERSIONS.into_iter().chain([4671]) {
        for (age, kind) in [(0, "red"), (0, "brown"), (-24000, "brown")] {
            let animal = entity(
                "mooshroom",
                &[
                    ("Age", NbtValue::Int(age)),
                    ("Type", NbtValue::String(kind.into())),
                ],
            );
            let resolved = catalog.resolve(&animal, version);
            let model = family(&resolved.model);
            let VariantModel::Parts(parts) = &resolved.variant.model else {
                panic!("expected mooshroom coat");
            };
            assert_eq!(model.texture_size, [64, 64], "{age}/{kind}/{version}");
            assert!(!resolved.version_fallback, "{age}/{kind}/{version}");
            let path = parts.texture_selectors[0].cases.get(kind).unwrap();
            assert_eq!(
                catalog.texture_path(path, version),
                format!("entity/cow/{kind}_mooshroom")
            );
            let head = model.parts.iter().find(|part| part.name == "head").unwrap();
            assert_eq!(
                head.pivot,
                if age < 0 {
                    [0.0, 12.0, -2.0]
                } else {
                    [0.0, 20.0, -8.0]
                }
            );
            if age < 0 {
                assert!(parts.attachments.is_empty());
            } else {
                let mushroom = format!("minecraft:{kind}_mushroom");
                assert_eq!(parts.attachments.len(), 3);
                assert_eq!(parts.attachments[2].part.as_deref(), Some("head"));
                for attachment in &parts.attachments {
                    assert_eq!(attachment.fixed_state.as_deref(), Some(mushroom.as_str()));
                }
            }
        }
    }
}

#[test]
fn legacy_chicken_beak_and_wattle_follow_saved_head_pitch() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3465, 4082, 4189] {
        for age in [0, -24000] {
            let mut chicken = entity("chicken", &[("Age", NbtValue::Int(age))]);
            chicken.rotation[1] = 38.0;
            let resolved = catalog.resolve(&chicken, version);
            assert_eq!(resolved.pose.head_part.as_deref(), Some("head"));
            let model = family(&resolved.model);
            let head = model.parts.iter().find(|part| part.name == "head").unwrap();
            for name in ["beak", "red_thing"] {
                if version == 4189 {
                    assert!(head.children.iter().any(|part| part.name == name));
                } else {
                    assert_eq!(resolved.pose.part_rotations[name], [-38.0, 0.0, 0.0]);
                }
            }
        }
    }
}

#[test]
fn custom_legacy_chicken_without_a_head_keeps_its_geometry() {
    let catalog = EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[r#"{
            "schemaVersion": 1,
            "entities": [{
                "id": "minecraft:chicken",
                "versions": {"min": 4189, "max": 4189},
                "category": "animal",
                "dimensions": {"width": 0.4, "height": 0.7},
                "defaultVariant": "default",
                "variants": [{
                    "id": "default",
                    "model": {"kind": "parts", "family": "chicken_legacy", "textures": ["entity/chicken"]},
                    "reviewed": false,
                    "sourceVersion": "1.21.4"
                }]
            }]
        }"#],
        &[r#"{
            "schemaVersion": 1,
            "families": [{
                "id": "chicken_legacy",
                "textureSize": [64, 32],
                "parts": [{
                    "name": "beak",
                    "pivot": [0, 9, -4],
                    "boxes": [{"from": [-2, 9, -6], "to": [2, 15, -3], "uv": [0, 0]}]
                }],
                "reviewed": false,
                "sourceVersion": "1.21.4"
            }]
        }"#],
    )
    .unwrap();
    let resolved = catalog.resolve(&entity("chicken", &[]), 4189);
    assert!(!resolved.version_fallback);
    let model = family(&resolved.model);
    assert_eq!(model.parts.len(), 1);
    assert_eq!(model.parts[0].name, "beak");
    assert_eq!(resolved.pose.head_part, None);
}

#[test]
fn one_twenty_one_four_pigs_select_the_legacy_saddle_record() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (age, expected) in [(0, "pig_legacy"), (-24000, "pig_baby_legacy")] {
        let pig = entity(
            "pig",
            &[("Age", NbtValue::Int(age)), ("Saddle", NbtValue::Byte(1))],
        );
        let resolved = catalog.resolve(&pig, 4189);
        assert!(resolved.entity_type.versions.contains(4189));
        assert!(!resolved.version_fallback);
        assert_eq!(family(&resolved.model).id, expected);
        let VariantModel::Parts(parts) = &resolved.variant.model else {
            panic!("expected pig saddle model");
        };
        assert_eq!(parts.textures, ["entity/pig/pig", "entity/pig/pig_saddle"]);
        assert!(catalog.resolve(&pig, 4188).version_fallback);
        assert!(catalog.resolve(&pig, 4190).version_fallback);
    }
}

#[test]
fn farm_animals_select_explicit_records_for_each_registered_release() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (label, version) in catalog.versions() {
        for species in ["chicken", "cow", "mooshroom", "pig", "sheep"] {
            for age in [0, -24000] {
                let animal = entity(species, &[("Age", NbtValue::Int(age))]);
                let resolved = catalog.resolve(&animal, *version);
                let case = format!("{species}/{label}/{age}");
                assert!(resolved.entity_type.versions.contains(*version), "{case}");
                assert!(!resolved.version_fallback, "{case}");
                assert!(!resolved.variant_fallback, "{case}");
            }
        }
    }
}

#[test]
fn farm_animals_keep_fallback_between_registered_releases() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [4081, 4555, 4672, 4787] {
        for species in ["chicken", "cow", "mooshroom", "pig", "sheep"] {
            let animal = entity(species, &[("Age", NbtValue::Int(-24000))]);
            assert!(
                catalog.resolve(&animal, version).version_fallback,
                "{species}/{version}"
            );
        }
    }
}

#[test]
fn seasonal_chicks_pitch_the_historical_head_and_the_modern_body() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in VERSIONS.into_iter().chain([4671, 4786, 4903, 5023]) {
        for coat in ["temperate", "cold", "warm"] {
            let mut chick = entity(
                "chicken",
                &[
                    ("Age", NbtValue::Int(-24000)),
                    ("variant", NbtValue::String(format!("minecraft:{coat}"))),
                ],
            );
            chick.rotation[1] = 38.0;
            let resolved = catalog.resolve(&chick, version);
            let historical = version <= 4671;
            assert_eq!(
                resolved.pose.head_part.as_deref(),
                Some(if historical { "head" } else { "body" }),
                "{version}/{coat}"
            );
            assert_eq!(resolved.pose.pitch, 38.0);
            if historical {
                assert!(!resolved.pose.part_rotations.contains_key("body"));
                let body = family(&resolved.model)
                    .parts
                    .iter()
                    .find(|part| part.name == "body")
                    .unwrap();
                assert!((body.rotation[0] + 90.0).abs() < 0.001);
            }
        }
    }
}

#[test]
fn one_twenty_one_eleven_pufferfish_uses_the_renderer_default_for_negative_puff() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (puff, expected) in [
        (None, "small"),
        (Some(0), "small"),
        (Some(1), "medium"),
        (Some(2), "big"),
        (Some(3), "big"),
        (Some(-1), "big"),
    ] {
        let mut fish = entity("pufferfish", &[]);
        if let Some(puff) = puff {
            fish.data.insert("PuffState".into(), NbtValue::Int(puff));
        }
        let resolved = catalog.resolve(&fish, 4671);
        assert_eq!(resolved.variant.id, expected, "{puff:?}");
        assert_eq!(family(&resolved.model).id, format!("pufferfish_{expected}"));
    }
}

#[test]
fn legacy_sheep_wool_uses_the_native_palette_without_an_undercoat() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [
        3463, 3465, 3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189,
    ] {
        for age in [0, -1] {
            for (dye, color) in [(0, "e6e6e6"), (14, "84221c")] {
                let sheep = entity(
                    "sheep",
                    &[("Age", NbtValue::Int(age)), ("Color", NbtValue::Byte(dye))],
                );
                let resolved = catalog.resolve(&sheep, version);
                let VariantModel::Parts(parts) = &resolved.variant.model else {
                    panic!("expected sheep materials");
                };
                assert_eq!(
                    parts.textures,
                    ["entity/sheep/sheep", "entity/sheep/sheep_fur"]
                );
                assert_eq!(
                    parts.texture_tints[1],
                    Some(Tint::Fixed {
                        color: color.into()
                    }),
                    "{age}/{dye}/{version}"
                );
            }
        }
        let sheep = entity(
            "sheep",
            &[
                ("Sheared", NbtValue::Byte(1)),
                ("Color", NbtValue::Byte(14)),
            ],
        );
        let resolved = catalog.resolve(&sheep, version);
        let VariantModel::Parts(parts) = &resolved.variant.model else {
            panic!("expected sheared sheep materials");
        };
        assert_eq!(parts.textures, ["entity/sheep/sheep"]);
    }
}

#[test]
fn legacy_pig_saddle_is_only_consumed_for_verified_releases() {
    let catalog = EntityCatalog::builtin().unwrap();
    let pig = entity("pig", &[("Saddle", NbtValue::Byte(1))]);
    for version in [3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189] {
        let resolved = catalog.resolve(&pig, version);
        assert!(resolved.code_paths.contains("Saddle"), "{version}");
    }
    for version in [3466, 3577, 4188, 4190, 4324] {
        let resolved = catalog.resolve(&pig, version);
        assert!(!resolved.code_paths.contains("Saddle"), "{version}");
    }
}
