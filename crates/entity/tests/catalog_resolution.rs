use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use serde_json::json;

fn entity(species: &str) -> Entity {
    Entity {
        id: format!("minecraft:{species}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: NbtCompound::default(),
    }
}

fn custom_catalog(species: &str, family: &str) -> EntityCatalog {
    custom_catalog_with_part(species, family, "body")
}

fn custom_catalog_with_part(species: &str, family: &str, part: &str) -> EntityCatalog {
    custom_catalog_with_entry(species, family, part, |_| {})
}

fn custom_catalog_with_entry(
    species: &str,
    family: &str,
    part: &str,
    configure: impl FnOnce(&mut serde_json::Value),
) -> EntityCatalog {
    let mut entities = json!({
        "schemaVersion": 1,
        "entities": [{
            "id": format!("minecraft:{species}"),
            "versions": {"min": 4189, "max": 4556},
            "category": "animal",
            "dimensions": {"width": 0.8, "height": 1.0},
            "defaultVariant": "default",
            "variants": [{
                "id": "default",
                "model": {
                    "kind": "parts",
                    "family": family,
                    "textures": ["example:entity/cartoon"],
                    "scale": 2.0
                },
                "reviewed": false,
                "sourceVersion": "custom"
            }]
        }]
    });
    configure(&mut entities["entities"][0]);
    let models = json!({
        "schemaVersion": 1,
        "families": [{
            "id": family,
            "textureSize": [16, 16],
            "reviewed": false,
            "sourceVersion": "custom",
            "parts": [{
                "name": part,
                "boxes": [{"from": [1, 2, 3], "to": [4, 5, 6], "uv": [0, 0], "mirror": true}]
            }]
        }]
    });
    EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[&entities.to_string()],
        &[&models.to_string()],
    )
    .unwrap()
}

#[test]
fn outside_release_range_uses_boundary_textures() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, expected) in [(2578, "entity/bat"), (6000, "entity/bat/bat")] {
        let resolved = catalog.resolve(&entity("bat"), version);
        assert!(resolved.version_fallback);
        assert_eq!(catalog.texture_path("entity/bat/bat", version), expected);
    }
}

#[test]
fn builtin_ranges_only_verify_released_data_versions() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut verified_unknown_versions = Vec::new();
    for (species, unknown, released) in [
        ("fox", 4555, 4554),
        ("horse", 4555, 4554),
        ("bogged", 3838, 3837),
        ("pale_oak_boat", 4081, 4080),
        ("nautilus", 4672, 4671),
    ] {
        let entity = entity(species);
        let official = catalog.resolve(&entity, released);
        assert!(official.known && !official.version_fallback, "{species}");
        let unlisted = catalog.resolve(&entity, unknown);
        assert_eq!(unlisted.entity_type.id, entity.id);
        assert!(unlisted.known && !unlisted.variant_fallback, "{species}");
        if !unlisted.version_fallback {
            verified_unknown_versions.push((species, unknown));
        }
    }
    assert_eq!(verified_unknown_versions, []);
}

#[test]
fn custom_ranges_accept_unlisted_versions_between_their_bounds() {
    let catalog = custom_catalog("donkey", "my_cartoon");
    let donkey = entity("donkey");
    assert!(!catalog.resolve(&donkey, 4555).version_fallback);
    assert!(catalog.resolve(&donkey, 4557).version_fallback);
}

#[test]
fn custom_arrow_ranges_accept_unlisted_versions_without_claiming_shake_support() {
    let mut fallback = Vec::new();
    for species in ["arrow", "spectral_arrow"] {
        let catalog = custom_catalog(species, "my_arrow");
        let mut arrow = entity(species);
        arrow.rotation = [42.0, 12.0];
        arrow.data.insert("shake".into(), NbtValue::Byte(7));
        let resolved = catalog.resolve(&arrow, 4555);
        assert!(resolved.known && !resolved.variant_fallback, "{species}");
        assert_eq!(resolved.pose.pitch, 12.0, "{species}");
        assert!(!resolved.code_paths.contains("shake"), "{species}");
        if resolved.version_fallback {
            fallback.push(species);
        }
        assert!(catalog.resolve(&arrow, 4557).version_fallback, "{species}");
    }
    assert!(
        fallback.is_empty(),
        "unexpected version fallback: {fallback:?}"
    );
}

fn assert_custom_model(catalog: &EntityCatalog, entity: &Entity, version: i32, family_id: &str) {
    let resolved = catalog.resolve(entity, version);
    assert!(resolved.known && !resolved.version_fallback && !resolved.variant_fallback);
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("expected parts model");
    };
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("expected parts variant");
    };
    assert_eq!(parts.textures, ["example:entity/cartoon"]);
    assert_eq!(family.id, family_id);
    assert_eq!(family.texture_size, [16, 16]);
    assert_eq!(family.parts.len(), 1);
    assert_eq!(family.parts[0].name, "body");
    assert_eq!(family.parts[0].boxes[0].from, [1.0, 2.0, 3.0]);
    assert_eq!(resolved.pose.scale, 2.0);
    assert_eq!(parts.scale, 2.0);
}

#[test]
fn custom_donkey_retains_its_own_atlas_and_geometry() {
    let catalog = custom_catalog("donkey", "my_cartoon");
    assert_custom_model(&catalog, &entity("donkey"), 4435, "my_cartoon");
}

#[test]
fn custom_cat_retains_its_own_coat_and_saved_sitting_pose() {
    let catalog = custom_catalog("cat", "cat_adult");
    let mut cat = entity("cat");
    cat.data.insert("Sitting".into(), NbtValue::Byte(1));
    cat.data
        .insert("variant".into(), NbtValue::String("minecraft:black".into()));
    assert_custom_model(&catalog, &cat, 4435, "cat_adult");
    let resolved = catalog.resolve(&cat, 4435);
    assert_eq!(resolved.pose.part_rotations["body"], [-45.0, 0.0, 0.0]);
}

#[test]
fn custom_pig_keeps_its_geometry_atlas_and_scales() {
    let catalog = custom_catalog("pig", "my_pig");
    let pig = entity("pig");
    let resolved = catalog.resolve(&pig, 4435);
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("expected parts model");
    };
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("expected parts variant");
    };
    let declared = catalog
        .families()
        .find(|family| family.id == "my_pig")
        .unwrap();
    assert_eq!(
        (
            family.parts == declared.parts,
            family.texture_size,
            resolved.pose.scale,
            parts.scale
        ),
        (true, [16, 16], 2.0, 2.0),
    );
    assert_custom_model(&catalog, &pig, 4435, "my_pig");
}

#[test]
fn custom_armadillo_keeps_its_body_in_the_saved_shell_state() {
    let catalog = custom_catalog("armadillo", "my_armadillo");
    let mut armadillo = entity("armadillo");
    armadillo
        .data
        .insert("state".into(), NbtValue::String("scared".into()));
    assert_custom_model(&catalog, &armadillo, 4435, "my_armadillo");
}

#[test]
fn custom_modern_armadillo_keeps_geometry_and_pose_in_saved_shell_states() {
    let catalog = EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[r#"{"schemaVersion":1,"entities":[{
            "id":"minecraft:armadillo","versions":{"min":4786,"max":4903},
            "category":"animal","dimensions":{"width":1,"height":1},"defaultVariant":"adult",
            "variants":[{"id":"adult","model":{
                "kind":"parts","family":"armadillo_adult","textures":["example:entity/cartoon"],
                "pose":{
                    "headPart":"head",
                    "fixedRotations":{"body":[0,30,0],"head":[0,0,60]}
                }
            },"reviewed":false,"sourceVersion":"custom"}]
        }]}"#],
        &[r#"{"schemaVersion":1,"families":[{
            "id":"armadillo_adult","textureSize":[16,16],"reviewed":false,"sourceVersion":"custom",
            "parts":[
                {"name":"body","boxes":[{"from":[-2,0,-2],"to":[2,4,2],"uv":[0,0]}]},
                {"name":"head","boxes":[{"from":[-1,1,-3],"to":[1,3,-2],"uv":[0,0]}]}
            ]
        }]}"#],
    )
    .unwrap();
    let mut armadillo = entity("armadillo");
    let baseline = catalog.resolve(&armadillo, 4786);
    let ResolvedModel::Parts { family: declared } = &baseline.model else {
        panic!("expected parts model");
    };
    let actual = [(4786, "scared"), (4903, "unrolling")].map(|(version, state)| {
        armadillo
            .data
            .insert("state".into(), NbtValue::String(state.into()));
        let resolved = catalog.resolve(&armadillo, version);
        assert!(resolved.known && !resolved.version_fallback && !resolved.variant_fallback);
        let ResolvedModel::Parts { family } = &resolved.model else {
            panic!("expected parts model");
        };
        (
            family.parts == declared.parts,
            resolved.pose == baseline.pose,
            resolved.pose.part_rotations["body"],
            resolved.pose.part_rotations["head"],
            resolved.pose.head_part.as_deref() == Some("head"),
            resolved.code_paths.contains("state"),
        )
    });
    assert_eq!(
        actual,
        [(true, true, [0.0, 30.0, 0.0], [0.0, 0.0, 60.0], true, false); 2]
    );
}

#[test]
fn custom_llamas_keep_their_geometry_and_declared_texture_slots() {
    let legacy_carpet = NbtValue::Compound(NbtCompound {
        entries: [
            (
                "id".into(),
                NbtValue::String("minecraft:blue_carpet".into()),
            ),
            ("Count".into(), NbtValue::Byte(1)),
        ]
        .into(),
    });
    let equipment = NbtValue::Compound(NbtCompound {
        entries: [("body".into(), legacy_carpet.clone())].into(),
    });
    let mut actual = Vec::new();
    for (species, model, part, version, saved) in [
        ("trader_llama", "trader_llama_adult", "body", 4435, None),
        (
            "llama",
            "llama_adult",
            "body",
            4435,
            Some(("equipment", equipment)),
        ),
        (
            "llama",
            "llama_baby_legacy",
            "head",
            3465,
            Some(("DecorItem", legacy_carpet)),
        ),
    ] {
        let catalog = custom_catalog_with_entry(species, model, part, |entry| {
            entry["versions"]["min"] = json!(3465);
        });
        let mut llama = entity(species);
        if let Some((key, value)) = saved {
            llama.data.insert(key.into(), value);
        }
        let resolved = catalog.resolve(&llama, version);
        let ResolvedModel::Parts { family } = &resolved.model else {
            panic!("expected parts model");
        };
        let VariantModel::Parts(parts) = &resolved.variant.model else {
            panic!("expected parts variant");
        };
        let declared = catalog
            .families()
            .find(|family| family.id == model)
            .unwrap();
        actual.push((
            species,
            version,
            family.parts == declared.parts,
            parts.textures.clone(),
            resolved
                .code_paths
                .intersection(&["DecorItem", "body_armor_item", "equipment"].into())
                .copied()
                .collect::<Vec<_>>(),
        ));
    }
    assert_eq!(
        actual,
        [
            (
                "trader_llama",
                4435,
                true,
                vec!["example:entity/cartoon".to_owned()],
                vec![]
            ),
            (
                "llama",
                4435,
                true,
                vec!["example:entity/cartoon".to_owned()],
                vec![]
            ),
            (
                "llama",
                3465,
                true,
                vec!["example:entity/cartoon".to_owned()],
                vec![]
            ),
        ]
    );
}

#[test]
fn custom_armadillo_and_bee_keep_declared_poses_and_do_not_claim_builtin_state() {
    let mut actual = Vec::new();
    for (species, family, part, version, saved) in [
        ("armadillo", "armadillo_adult", "head", 4435, None),
        (
            "armadillo",
            "armadillo_baby",
            "head",
            3953,
            Some(("state", NbtValue::String("scared".into()))),
        ),
        ("bee", "bee_adult", "right_wing", 4435, None),
        (
            "bee",
            "bee_baby",
            "right_wing",
            4435,
            Some(("OnGround", NbtValue::Byte(1))),
        ),
    ] {
        let catalog = custom_catalog_with_entry(species, family, part, |entry| {
            entry["versions"]["min"] = json!(3953);
            entry["variants"][0]["model"]["pose"] = json!({
                "fixedRotations": {part: [0.0, 0.0, 60.0]},
                "headPart": part,
            });
        });
        let mut mob = entity(species);
        if let Some((key, value)) = saved {
            mob.data.insert(key.into(), value);
        }
        let resolved = catalog.resolve(&mob, version);
        actual.push((
            family,
            resolved.pose.part_rotations[part],
            resolved.pose.head_part.as_deref() == Some(part),
            resolved.pose.part_translations.is_empty(),
            resolved.code_paths.contains("OnGround") || resolved.code_paths.contains("state"),
        ));
    }
    assert_eq!(
        actual,
        [
            ("armadillo_adult", [0.0, 0.0, 60.0], true, true, false),
            ("armadillo_baby", [0.0, 0.0, 60.0], true, true, false),
            ("bee_adult", [0.0, 0.0, 60.0], true, true, false),
            ("bee_baby", [0.0, 0.0, 60.0], true, true, false),
        ]
    );
}

#[test]
fn custom_historical_fox_uses_the_shared_saved_sitting_and_sleeping_poses() {
    let catalog = custom_catalog_with_entry("fox", "fox_baby", "body", |entry| {
        entry["versions"]["max"] = json!(4903);
        entry["variants"][0]["model"]["pose"] = json!({
            "fixedRotations": {"body": [0.0, 0.0, 60.0]},
        });
    });
    let mut fox = entity("fox");
    fox.data.insert("Crouching".into(), NbtValue::Byte(1));
    let historical = catalog.resolve(&fox, 4435);
    let modern = catalog.resolve(&fox, 4903);
    fox.data.insert("Sitting".into(), NbtValue::Byte(1));
    let sitting = catalog.resolve(&fox, 4435);
    fox.data.insert("Sleeping".into(), NbtValue::Byte(1));
    let sleeping = catalog.resolve(&fox, 4435);
    assert_eq!(
        [
            sitting.pose.part_translations["body"],
            sleeping.pose.part_translations["body"],
        ],
        [[0.0, -3.0, -4.5], [-1.5, -1.5, -1.5]]
    );
    assert!(sitting.code_paths.contains("Sitting"));
    assert!(sleeping.code_paths.contains("Sleeping"));
    assert!(sleeping.pose.hidden_parts.contains("right_front_leg"));
    assert_eq!(historical.pose.part_rotations["body"], [0.0, 0.0, 60.0]);
    assert_eq!(modern.pose.part_rotations["body"][0], -6.0);
    assert_eq!(
        [historical, sitting, sleeping, modern].map(|fox| fox.code_paths.contains("Crouching")),
        [false, false, false, true],
    );
}

#[test]
fn custom_pig_does_not_gain_a_builtin_saddle_layer() {
    let catalog = custom_catalog("pig", "my_pig");
    let mut pig = entity("pig");
    pig.data.insert("Saddle".into(), NbtValue::Byte(1));
    let textures = [4189, 4435].map(|version| {
        let resolved = catalog.resolve(&pig, version);
        let VariantModel::Parts(parts) = &resolved.variant.model else {
            panic!("expected parts variant");
        };
        parts.textures.clone()
    });
    assert_eq!(
        textures,
        [["example:entity/cartoon"], ["example:entity/cartoon"]]
    );
}

#[test]
fn custom_sheep_does_not_gain_a_historical_undercoat() {
    let catalog = custom_catalog("sheep", "sheep_adult_wool");
    let mut sheep = entity("sheep");
    sheep.data.insert("Color".into(), NbtValue::Byte(14));
    assert_custom_model(&catalog, &sheep, 4435, "sheep_adult_wool");
}

#[test]
fn custom_sheep_retains_its_mirrored_leg_uvs() {
    let catalog = custom_catalog_with_part("sheep", "my_sheep", "right_front_leg");
    let resolved = catalog.resolve(&entity("sheep"), 4325);
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("expected parts model");
    };
    assert!(family.parts[0].boxes[0].mirror);
}

#[test]
fn custom_dragon_keeps_its_own_root_transform() {
    let catalog = custom_catalog("ender_dragon", "my_dragon");
    let resolved = catalog.resolve(&entity("ender_dragon"), 4435);
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("expected parts model");
    };
    assert_eq!(
        (
            &*family.parts[0].name,
            family.parts[0].scale,
            resolved
                .pose
                .part_translations
                .get("dragon_renderer_origin")
        ),
        ("body", [1.0; 3], None),
    );
}

#[test]
fn custom_magma_cube_keeps_its_declared_scale_at_max_saved_size() {
    let catalog = custom_catalog("magma_cube", "my_cube");
    let mut cube = entity("magma_cube");
    cube.data.insert("Size".into(), NbtValue::Int(i32::MAX));
    assert_eq!(catalog.resolve(&cube, 4435).pose.scale, 2.0);
}

#[test]
fn custom_camel_has_no_historical_pitch_limit() {
    let catalog = custom_catalog("camel", "my_camel");
    let mut camel = entity("camel");
    camel.rotation[1] = 70.0;
    assert_eq!(catalog.resolve(&camel, 4435).pose.pitch, 70.0);
}

#[test]
fn custom_goat_horns_are_visible_without_saved_flags() {
    let catalog = custom_catalog_with_part("goat", "goat_adult", "left_horn");
    let mut goat = entity("goat");
    let missing = catalog.resolve(&goat, 4189);
    goat.data.insert("HasLeftHorn".into(), NbtValue::Byte(0));
    let explicit = catalog.resolve(&goat, 4189);
    assert!(explicit.pose.hidden_parts.contains("left_horn"));
    assert!(
        missing.pose.hidden_parts.is_empty(),
        "{:?}",
        missing.pose.hidden_parts
    );
}

#[test]
fn custom_rabbit_named_toast_keeps_its_texture_and_selector() {
    let catalog = custom_catalog_with_entry(
        "rabbit",
        "rabbit_historical_nested_adult",
        "body",
        |entry| {
            entry["variants"][0]["model"]["textureSelectors"] = json!([{
                "slot": 0,
                "source": "RabbitType",
                "cases": {"1": "example:entity/spotted"}
            }]);
        },
    );
    let mut rabbit = entity("rabbit");
    rabbit.data.insert("RabbitType".into(), NbtValue::Int(1));
    rabbit
        .data
        .insert("CustomName".into(), NbtValue::String("Toast".into()));
    let resolved = catalog.resolve(&rabbit, 4435);
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("expected parts variant");
    };
    assert_eq!(
        (
            parts.textures[0].as_str(),
            parts
                .texture_selectors
                .first()
                .and_then(|selector| selector.cases.get("1"))
                .map(String::as_str),
            resolved.code_paths.contains("CustomName")
        ),
        (
            "example:entity/cartoon",
            Some("example:entity/spotted"),
            false
        ),
    );
}

#[test]
fn custom_cat_does_not_claim_the_historical_coat_tag() {
    let catalog = custom_catalog("cat", "cat_adult");
    let mut cat = entity("cat");
    cat.data
        .insert("variant".into(), NbtValue::String("minecraft:black".into()));
    let resolved = catalog.resolve(&cat, 4435);
    assert!(
        !resolved.code_paths.contains("variant"),
        "{:?}",
        resolved.code_paths
    );
}

#[test]
fn custom_sheep_at_4671_keeps_shared_adult_dye_layers() {
    let catalog = custom_catalog_with_entry("sheep", "my_sheep", "body", |entry| {
        entry["versions"]["max"] = json!(4671);
    });
    let mut sheep = entity("sheep");
    sheep.data.insert("Color".into(), NbtValue::Byte(14));
    let resolved = catalog.resolve(&sheep, 4671);
    assert!(!resolved.version_fallback);
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("expected parts variant");
    };
    assert_eq!(
        parts.textures,
        [
            "example:entity/cartoon",
            "entity/sheep/sheep_wool_undercoat"
        ]
    );
}
