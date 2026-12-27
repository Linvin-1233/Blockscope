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
    for version in [3578, 4080, 4556] {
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
