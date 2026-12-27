use blockscope_entity::{EntityCatalog, ResolvedEntity, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

const RELEASES: [i32; 16] = [
    3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554, 4556,
];

fn resolve(
    catalog: &EntityCatalog,
    species: &str,
    version: i32,
    age: i32,
    fields: &[(&str, NbtValue)],
) -> ResolvedEntity {
    let mut data = NbtCompound::default();
    for (name, value) in fields {
        data.insert((*name).into(), value.clone());
    }
    data.insert("Age".into(), NbtValue::Int(age));
    catalog.resolve(
        &Entity {
            id: format!("minecraft:{species}"),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data,
        },
        version,
    )
}

#[test]
fn historical_land_animals_resolve_native_atlases_for_both_ages() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in RELEASES {
        for (species, first, atlas, texture) in [
            ("armadillo", 3837, [64, 64], "entity/armadillo"),
            ("fox", 3578, [48, 32], "entity/fox/fox"),
            ("goat", 3578, [64, 64], "entity/goat/goat"),
            ("ocelot", 3578, [64, 32], "entity/cat/ocelot"),
            ("panda", 3578, [64, 64], "entity/panda/panda"),
        ] {
            if version < first {
                continue;
            }
            for age in [0, -24000] {
                let result = resolve(&catalog, species, version, age, &[]);
                let case = format!("{species}/{version}/{age}");
                assert!(!result.version_fallback, "{case}");
                assert!(!result.variant_fallback, "{case}");
                let ResolvedModel::Parts { family } = &result.model else {
                    panic!("{case}: missing model parts");
                };
                assert_eq!(family.texture_size, atlas, "{case}");
                let VariantModel::Parts(parts) = &result.variant.model else {
                    panic!("{case}: missing texture slots");
                };
                assert_eq!(
                    catalog.texture_path(&parts.textures[0], version),
                    texture,
                    "{case}"
                );
            }
        }
    }
}

#[test]
fn historical_fox_sleep_and_sitting_use_age_specific_offsets() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, sleeping_head, sitting_head, sleeping_body_z) in [
        (3955, [1.5, -2.2425, 0.0], [0.0, 2.625, -0.5625], 2.0),
        (4080, [1.0, -1.495, 0.0], [0.0, 1.75, -0.375], 2.0),
        (4556, [1.0, -1.495, 0.0], [0.0, 1.75, -0.375], 2.0),
    ] {
        let sleeping = resolve(
            &catalog,
            "fox",
            version,
            -24000,
            &[
                ("Sleeping", NbtValue::Byte(1)),
                ("Sitting", NbtValue::Byte(1)),
                ("Type", NbtValue::String("snow".into())),
            ],
        );
        assert_eq!(sleeping.pose.part_translations["head"], sleeping_head);
        assert_eq!(sleeping.pose.part_translations["body"][2], sleeping_body_z);
        assert_eq!(sleeping.pose.part_rotations["tail"][0], 125.0);
        assert!(sleeping.pose.hidden_parts.contains("left_front_leg"));
        let VariantModel::Parts(parts) = &sleeping.variant.model else {
            panic!("expected historical fox parts")
        };
        assert_eq!(
            parts.texture_selectors[0].cases["snow"],
            "entity/fox/snow_fox_sleep"
        );

        let sitting = resolve(
            &catalog,
            "fox",
            version,
            -24000,
            &[("Sitting", NbtValue::Byte(1))],
        );
        assert_eq!(sitting.pose.part_translations["head"], sitting_head);
        assert_eq!(sitting.pose.part_rotations["right_hind_leg"][0], 75.0);
        assert!(!sitting.pose.hidden_parts.contains("left_front_leg"));
    }
}

#[test]
fn historical_goat_missing_horns_follow_the_save_format_defaults() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, left_hidden) in [(4189, true), (4325, false)] {
        let result = resolve(
            &catalog,
            "goat",
            version,
            -24000,
            &[("HasRightHorn", NbtValue::Byte(0))],
        );
        assert_eq!(result.pose.hidden_parts.contains("left_horn"), left_hidden);
        assert!(result.pose.hidden_parts.contains("right_horn"));
    }
}

#[test]
fn historical_panda_cubs_keep_the_adult_gene_atlas_and_original_uv_footprint() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3578, 4080, 4556] {
        for (hidden, coat) in [("brown", "brown_panda"), ("weak", "panda")] {
            let cub = resolve(
                &catalog,
                "panda",
                version,
                -24000,
                &[
                    ("MainGene", NbtValue::String("brown".into())),
                    ("HiddenGene", NbtValue::String(hidden.into())),
                ],
            );
            let ResolvedModel::Parts { family } = &cub.model else {
                panic!("expected historical panda cub parts");
            };
            let body = family
                .parts
                .iter()
                .find(|part| part.name == "body")
                .unwrap();
            assert_eq!(body.scale, [1.0 / 3.0; 3]);
            assert_eq!(body.boxes[0].uv, [0.0, 25.0]);
            assert_eq!(body.boxes[0].to[0] - body.boxes[0].from[0], 19.0);
            let VariantModel::Parts(parts) = &cub.variant.model else {
                panic!("expected historical panda texture slot");
            };
            assert_eq!(parts.textures[0], format!("entity/panda/{coat}"));
        }
    }
}

#[test]
fn unreleased_late_land_data_versions_still_report_fallback() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (snapshot, previous_release) in [(4081, 4080), (4555, 4554)] {
        for species in ["armadillo", "fox", "goat", "ocelot", "panda"] {
            let result = resolve(&catalog, species, snapshot, -24000, &[]);
            assert!(result.version_fallback, "{species}/{snapshot}");
            let released = resolve(&catalog, species, previous_release, -24000, &[]);
            assert!(!released.version_fallback, "{species}/{previous_release}");
            assert_eq!(result.variant, released.variant, "{species}/{snapshot}");
            assert_eq!(result.model, released.model, "{species}/{snapshot}");
            assert_eq!(result.pose, released.pose, "{species}/{snapshot}");
        }
    }
}

#[test]
fn vanilla_fox_release_does_not_fill_a_custom_catalog_gap() {
    let catalog = EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[r#"{
            "schemaVersion": 1,
            "entities": [{
                "id": "minecraft:fox",
                "versions": {"min": 4080, "max": 4080},
                "category": "animal",
                "dimensions": {"width": 0.6, "height": 0.7},
                "defaultVariant": "default",
                "variants": [{
                    "id": "default",
                    "model": {"kind": "billboard", "texture": "example:fox"},
                    "reviewed": false,
                    "sourceVersion": "1.21.2"
                }]
            }]
        }"#],
        &[],
    )
    .unwrap();

    assert!(!resolve(&catalog, "fox", 4080, 0, &[]).version_fallback);
    let missing = resolve(&catalog, "fox", 4082, 0, &[]);
    assert!(missing.version_fallback);
    assert_eq!(missing.model, ResolvedModel::Billboard);
}
