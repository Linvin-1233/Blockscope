use blockscope_entity::{
    EntityCatalog, ModelFamily, ModelPart, ResolvedEntity, ResolvedModel, VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

const EARLY: [i32; 7] = [3578, 3698, 3700, 3837, 3839, 3953, 3955];
const LATE: [i32; 9] = [4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554, 4556];

fn resolve(species: &str, version: i32, fields: &[(&str, NbtValue)]) -> ResolvedEntity {
    let mut data = NbtCompound::default();
    for (key, value) in fields {
        data.insert((*key).into(), value.clone());
    }
    EntityCatalog::builtin().unwrap().resolve(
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

fn family(resolved: &ResolvedEntity) -> &ModelFamily {
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("expected baked aquatic model");
    };
    family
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

fn texture(resolved: &ResolvedEntity, version: i32) -> &str {
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("expected aquatic texture");
    };
    EntityCatalog::builtin()
        .unwrap()
        .texture_path(&parts.textures[0], version)
}

#[test]
fn historical_aquatic_releases_have_native_catalog_entries() {
    for version in EARLY.into_iter().chain(LATE) {
        for species in [
            "axolotl",
            "dolphin",
            "glow_squid",
            "pufferfish",
            "salmon",
            "squid",
            "turtle",
        ] {
            let resolved = resolve(species, version, &[]);
            assert!(
                resolved.known && !resolved.version_fallback && !resolved.variant_fallback,
                "{species} at {version} fell back"
            );
        }
    }
}

#[test]
fn baby_layers_reuse_adult_atlases_at_the_1_21_2_boundary() {
    let age = [("Age", NbtValue::Int(-1))];
    for (species, atlas, path, body_uv) in [
        ("dolphin", [64, 64], "entity/dolphin", [22.0, 0.0]),
        ("squid", [64, 32], "entity/squid/squid", [0.0, 0.0]),
        (
            "glow_squid",
            [64, 32],
            "entity/squid/glow_squid",
            [0.0, 0.0],
        ),
    ] {
        let early = resolve(species, 3955, &age);
        assert_eq!(early.variant.id, "default", "{species} at 1.21.1");
        for version in LATE {
            let baby = resolve(species, version, &age);
            assert_eq!(baby.variant.id, "baby", "{species} at {version}");
            assert_eq!(texture(&baby, version), path);
            let model = family(&baby);
            assert_eq!(model.texture_size, atlas);
            assert_eq!(model.parts[0].scale, [0.5; 3]);
            assert_eq!(part(&model.parts, "body").boxes[0].uv, body_uv);
            if species.contains("squid") {
                assert_eq!(family(&early).translation, [0.0, -0.7, 0.0]);
                assert_eq!(model.translation, [0.0, -0.35, 0.0]);
            }
        }
    }
}

#[test]
fn historical_axolotl_baby_scales_vertices_without_shrinking_the_uv_footprint() {
    let age = [("Age", NbtValue::Int(-1))];
    for version in [3463, 3465, 3578, 4080, 4556, 4671] {
        let baby = resolve("axolotl", version, &age);
        let model = family(&baby);
        assert_eq!(model.texture_size, [64, 64]);
        assert_eq!(texture(&baby, version), "entity/axolotl/axolotl_lucy");
        assert_eq!(
            model.parts[0].scale.map(|scale| scale * baby.pose.scale),
            [0.5; 3],
            "axolotl at {version}"
        );
        let body = &part(&model.parts, "body").boxes[0];
        assert_eq!(
            body.to[0] - body.from[0],
            8.0,
            "box width must preserve UV span"
        );
    }
}

#[test]
fn squid_rest_height_and_baby_atlas_match_their_renderers() {
    for species in ["squid", "glow_squid"] {
        for version in [3463, 3465, 3578, 3955, 4080, 4556, 4671, 4786, 4903, 5023] {
            let adult = resolve(species, version, &[]);
            assert_eq!(
                family(&adult).translation,
                [0.0, -0.7, 0.0],
                "{species}/{version}"
            );

            let baby = resolve(species, version, &[("Age", NbtValue::Int(-1))]);
            let model = family(&baby);
            if version < 4080 {
                assert_eq!(baby.variant.id, "default");
            } else {
                assert_eq!(baby.variant.id, "baby");
                assert_eq!(model.translation, [0.0, -0.35, 0.0], "{species}/{version}");
                if version < 4786 {
                    assert_eq!(model.texture_size, [64, 32]);
                    assert_eq!(model.parts[0].scale, [0.5; 3]);
                    assert_eq!(texture(&baby, version), format!("entity/squid/{species}"));
                } else {
                    assert_eq!(model.texture_size, [32, 32]);
                    assert_eq!(
                        texture(&baby, version),
                        format!("entity/squid/{species}_baby")
                    );
                }
            }
        }
    }
}

#[test]
fn turtle_egg_belly_uses_the_release_saved_key_and_hides_on_babies() {
    for (version, key, wrong_key, lift) in [
        (3578, "HasEgg", "has_egg", 0.08),
        (4189, "HasEgg", "has_egg", 0.0625),
        (4325, "has_egg", "HasEgg", 0.0625),
        (4556, "has_egg", "HasEgg", 0.0625),
    ] {
        let turtle = resolve("turtle", version, &[(key, NbtValue::Byte(1))]);
        assert_eq!(turtle.variant.id, "egg", "turtle at {version}");
        assert_eq!(texture(&turtle, version), "entity/turtle/big_sea_turtle");
        assert_eq!(family(&turtle).translation, [0.0, lift, 0.0]);
        let wrong = resolve("turtle", version, &[(wrong_key, NbtValue::Byte(1))]);
        assert_eq!(wrong.variant.id, "default");
        let baby = resolve(
            "turtle",
            version,
            &[(key, NbtValue::Byte(1)), ("Age", NbtValue::Int(-1))],
        );
        let model = family(&baby);
        assert_eq!(texture(&baby, version), "entity/turtle/big_sea_turtle");
        assert_eq!(model.texture_size, [128, 64]);
        assert!(!model.all_part_names().contains(&"egg_belly"));
        assert_eq!(part(&model.parts, "head").scale, [1.0 / 6.0; 3]);
    }
}

#[test]
fn turtle_legacy_babies_keep_adult_uvs_without_the_egg_belly() {
    for version in [3463, 3465] {
        let baby = resolve(
            "turtle",
            version,
            &[("Age", NbtValue::Int(-1)), ("HasEgg", NbtValue::Byte(1))],
        );
        assert_eq!(baby.variant.id, "baby");
        assert_eq!(texture(&baby, version), "entity/turtle/big_sea_turtle");
        let model = family(&baby);
        assert_eq!(model.texture_size, [128, 64]);
        let head = part(&model.parts, "head");
        let head_box = &head.boxes[0];
        assert_eq!(head_box.uv, [3.0, 0.0]);
        assert_eq!(
            head_box.to[0] - head_box.from[0],
            6.0,
            "UV width at {version}"
        );
        assert_eq!(head.scale, [1.0 / 6.0; 3]);
        assert!(!model.all_part_names().contains(&"egg_belly"));
        assert_eq!(model.translation, [0.0; 3]);
    }
}

#[test]
fn turtle_baby_atlas_changes_after_1_21_11() {
    let saved_baby = [("Age", NbtValue::Int(-1)), ("has_egg", NbtValue::Byte(1))];
    let before = resolve("turtle", 4556, &saved_baby);
    let last_old = resolve("turtle", 4671, &saved_baby);
    assert_eq!(last_old.variant.id, "baby");
    assert_eq!(family(&last_old).texture_size, [128, 64]);
    assert_eq!(family(&last_old).parts, family(&before).parts);
    assert_eq!(texture(&last_old, 4671), "entity/turtle/big_sea_turtle");

    let modern = resolve("turtle", 4786, &saved_baby);
    assert_eq!(modern.variant.id, "baby");
    assert_eq!(family(&modern).texture_size, [16, 16]);
    assert_eq!(texture(&modern, 4786), "entity/turtle/turtle_baby");
    assert!(!family(&modern).all_part_names().contains(&"egg_belly"));
    assert_eq!(family(&modern).translation, [0.0; 3]);
}

fn assert_adult_egg_state(versions: &[i32], key: &str, wrong_key: &str, lift: f32) {
    for &version in versions {
        let egg = resolve("turtle", version, &[(key, NbtValue::Byte(1))]);
        assert_eq!(
            family(&egg).translation,
            [0.0, lift, 0.0],
            "adult with {key} at {version}"
        );
        assert_eq!(egg.variant.id, "egg");
        assert!(family(&egg).all_part_names().contains(&"egg_belly"));
        assert!(!egg.pose.hidden_parts.contains("egg_belly"));

        for fields in [
            &[][..],
            &[(key, NbtValue::Byte(0))],
            &[(wrong_key, NbtValue::Byte(1))],
        ] {
            let adult = resolve("turtle", version, fields);
            assert_eq!(adult.variant.id, "default");
            assert_eq!(family(&adult).translation, [0.0; 3]);
            assert!(adult.pose.hidden_parts.contains("egg_belly"));
        }
    }
}

#[test]
fn turtle_legacy_adults_lift_when_has_egg_is_saved() {
    assert_adult_egg_state(&[3463, 3465], "HasEgg", "has_egg", 0.08);
}

#[test]
fn turtle_adults_lift_one_pixel_when_has_egg_is_saved() {
    assert_adult_egg_state(&[4671, 4786, 5023], "has_egg", "HasEgg", 0.0625);
}

#[test]
fn pufferfish_puff_state_uses_the_release_fin_uv_and_nonzero_nonmedium_is_big() {
    for (version, uv, span) in [(3955, [8.0, 22.0], 1.0), (4080, [18.0, 20.0], 5.0)] {
        let medium = resolve("pufferfish", version, &[("PuffState", NbtValue::Int(1))]);
        let fin = &part(&family(&medium).parts, "bottom_back_fin").boxes[0];
        assert_eq!(fin.uv, uv, "pufferfish at {version}");
        assert_eq!(fin.to[0] - fin.from[0], span);
        for state in [-1, 2, 9] {
            let big = resolve(
                "pufferfish",
                version,
                &[("PuffState", NbtValue::Int(state))],
            );
            assert_eq!(big.variant.id, "big", "PuffState={state}");
        }
    }
}

#[test]
fn negative_puff_state_uses_the_big_model_at_the_legacy_and_current_endpoints() {
    for version in [3463, 3465, 4786, 4788, 4790, 4903, 5023] {
        let fish = resolve("pufferfish", version, &[("PuffState", NbtValue::Int(-1))]);
        assert_eq!(fish.variant.id, "big", "pufferfish at {version}");
    }
}

#[test]
fn salmon_legacy_renderer_pose_offsets_the_original_baked_layer() {
    for (version, head_z, rear_z, pose_z) in [
        (3463, 0.0, 8.0, Some(-6.4)),
        (3465, 0.0, 8.0, Some(-6.4)),
        (3578, 0.0, 8.0, Some(-6.4)),
        (3955, 0.0, 8.0, Some(-6.4)),
        (4080, -7.2, 0.8, None),
        (4556, -7.2, 0.8, None),
    ] {
        let salmon = resolve("salmon", version, &[]);
        let model = family(&salmon);
        assert_eq!(
            model.translation, [0.0; 3],
            "offset must turn with saved yaw"
        );
        let head = part(&model.parts, "head");
        let rear = part(&model.parts, "body_back");
        assert!(
            (head.pivot[2] - head_z).abs() < 0.0001,
            "salmon head at {version}"
        );
        assert!(
            (rear.pivot[2] - rear_z).abs() < 0.0001,
            "salmon rear at {version}"
        );
        let offsets = &salmon.pose.part_translations;
        if let Some(z) = pose_z {
            assert_eq!(offsets.len(), model.parts.len(), "roots only at {version}");
            for root in &model.parts {
                assert_eq!(
                    offsets[&root.name],
                    [0.0, 0.0, z],
                    "{} at {version}",
                    root.name
                );
            }
        } else {
            assert!(offsets.is_empty(), "no renderer translation at {version}");
        }
    }
}

#[test]
fn salmon_size_uses_baked_models_only_since_1_21_2() {
    for (kind, scale, root_y) in [("small", 0.5, 11.992), ("large", 1.5, 36.008)] {
        let data = [("type", NbtValue::String(kind.into()))];
        let early = resolve("salmon", 3955, &data);
        assert_eq!(early.variant.id, "medium");
        assert_eq!(early.pose.scale, 1.0);
        for version in LATE {
            let sized = resolve("salmon", version, &data);
            let model = family(&sized);
            assert_eq!(sized.variant.id, kind, "salmon at {version}");
            assert_eq!(sized.pose.scale, 1.0, "scale must not be applied twice");
            assert_eq!(model.texture_size, [32, 32]);
            assert_eq!(model.parts[0].scale, [scale; 3]);
            assert!((model.parts[0].pivot[1] - root_y).abs() < 0.001);
            assert_eq!(part(&model.parts, "right_fin").boxes[0].uv, [-4.0, 0.0]);
        }
    }
}
