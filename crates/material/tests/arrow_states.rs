use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

const ROOT_COLOR_VERSIONS: [i32; 5] = [3463, 3465, 3578, 3698, 3700];
const PICKUP_VERSIONS: [i32; 19] = [
    3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554, 4556, 4671, 4786, 4788,
    4790, 4903, 5023,
];

fn compound(entries: &[(&str, NbtValue)]) -> NbtCompound {
    let mut compound = NbtCompound::default();
    for (key, value) in entries {
        compound.insert((*key).into(), value.clone());
    }
    compound
}

fn arrow(data: NbtCompound) -> Entity {
    Entity {
        id: "minecraft:arrow".into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn pickup(contents: NbtCompound, count: i32) -> NbtValue {
    NbtValue::Compound(compound(&[
        ("id", NbtValue::String("minecraft:tipped_arrow".into())),
        ("count", NbtValue::Int(count)),
        (
            "components",
            NbtValue::Compound(compound(&[(
                "minecraft:potion_contents",
                NbtValue::Compound(contents),
            )])),
        ),
    ]))
}

#[test]
fn signed_saved_color_selects_an_atlas_without_repainting_the_projectile() {
    let set = EntityMaterialSet::open(AssetSource::new()).unwrap();
    for version in ROOT_COLOR_VERSIONS.into_iter().chain(PICKUP_VERSIONS) {
        for (color, tipped) in [
            (0, false),
            (-1, false),
            (i32::MIN, false),
            (-16711936, false),
            (1, true),
            (16711680, true),
            (i32::MAX, true),
        ] {
            let data = if ROOT_COLOR_VERSIONS.contains(&version) {
                compound(&[
                    ("Color", NbtValue::Int(color)),
                    ("Potion", NbtValue::String("minecraft:strength".into())),
                ])
            } else {
                compound(&[
                    (
                        "item",
                        pickup(compound(&[("custom_color", NbtValue::Int(color))]), 1),
                    ),
                    ("Color", NbtValue::Int(123)),
                ])
            };
            let resolved = set.resolve(&arrow(data), version);
            let path = if !tipped {
                "entity/projectiles/arrow"
            } else if version >= 4786 {
                "entity/projectiles/arrow_tipped"
            } else {
                "entity/projectiles/tipped_arrow"
            };
            assert_eq!(resolved.textures[0].path, path, "{version}/{color}");
            assert_eq!(
                resolved.textures[0].tint,
                Rgba::WHITE,
                "native arrows swap textures instead of tinting"
            );
        }
    }
}

#[test]
fn modern_arrows_read_pickup_components_not_obsolete_root_fields_or_item_names() {
    let set = EntityMaterialSet::open(AssetSource::new()).unwrap();
    for version in PICKUP_VERSIONS {
        for data in [
            compound(&[
                ("Color", NbtValue::Int(123)),
                ("Potion", NbtValue::String("minecraft:strength".into())),
            ]),
            compound(&[("item", pickup(NbtCompound::default(), 1))]),
            compound(&[(
                "item",
                pickup(
                    compound(&[("potion", NbtValue::String("minecraft:strength".into()))]),
                    1,
                ),
            )]),
            compound(&[(
                "item",
                pickup(compound(&[("custom_color", NbtValue::Int(123))]), 0),
            )]),
            compound(&[(
                "item",
                pickup(compound(&[("custom_color", NbtValue::Int(123))]), -1),
            )]),
            compound(&[(
                "item",
                pickup(
                    compound(&[("custom_color", NbtValue::String("123".into()))]),
                    1,
                ),
            )]),
        ] {
            assert_eq!(
                set.resolve(&arrow(data), version).textures[0].path,
                "entity/projectiles/arrow"
            );
        }
    }
}

fn effects(id: i32, visible: bool) -> NbtValue {
    NbtValue::List(NbtList::new(
        NbtTagType::Compound,
        vec![NbtValue::Compound(compound(&[
            ("Id", NbtValue::Int(id)),
            ("ShowParticles", NbtValue::Byte(i8::from(visible))),
        ]))],
    ))
}

#[test]
fn legacy_derived_color_distinguishes_empty_water_and_hidden_effects() {
    let set = EntityMaterialSet::open(AssetSource::new()).unwrap();
    for (potion, effect, tipped) in [
        ("empty", None, false),
        ("not_registered", None, false),
        ("water", None, true),
        ("awkward", None, true),
        ("strength", None, true),
        ("strong_slowness", None, true),
        ("empty", Some((1, true)), true),
        ("empty", Some((33, true)), true),
        ("empty", Some((0, true)), false),
        ("empty", Some((34, true)), false),
        ("empty", Some((1, false)), false),
        ("water", Some((1, false)), false),
        ("strength", Some((1, false)), true),
    ] {
        let mut data = compound(&[("Potion", NbtValue::String(format!("minecraft:{potion}")))]);
        if let Some((id, visible)) = effect {
            data.insert("CustomPotionEffects".into(), effects(id, visible));
        }
        assert_eq!(
            set.resolve(&arrow(data), 3465).textures[0]
                .path
                .ends_with("/tipped_arrow"),
            tipped,
            "{potion}/{effect:?}"
        );
    }
}

#[test]
fn named_legacy_effects_replace_the_numeric_effect_list_before_pickup_components() {
    let set = EntityMaterialSet::open(AssetSource::new()).unwrap();
    for version in [3463, 3465, 3578, 3698, 3700, 3837] {
        for (id, visible, valid) in [
            ("minecraft:speed", true, true),
            ("strength", true, true),
            ("minecraft:bogus", true, false),
            ("other:speed", true, false),
            ("minecraft:speed", false, false),
        ] {
            let data = compound(&[(
                "custom_potion_effects",
                NbtValue::List(NbtList::new(
                    NbtTagType::Compound,
                    vec![NbtValue::Compound(compound(&[
                        ("id", NbtValue::String(id.into())),
                        ("show_particles", NbtValue::Byte(i8::from(visible))),
                    ]))],
                )),
            )]);
            let tipped = matches!(version, 3578 | 3698 | 3700) && valid;
            assert_eq!(
                set.resolve(&arrow(data), version).textures[0].path,
                if tipped {
                    "entity/projectiles/tipped_arrow"
                } else {
                    "entity/projectiles/arrow"
                },
                "{version}/{id}/{visible}"
            );
        }
    }
}

#[test]
fn legacy_arrows_hide_effect_particles_only_for_byte_zero() {
    let set = EntityMaterialSet::open(AssetSource::new()).unwrap();
    for version in ROOT_COLOR_VERSIONS {
        let (effects_key, id_key, id, particles_key) = match version {
            3463 | 3465 => (
                "CustomPotionEffects",
                "Id",
                NbtValue::Int(1),
                "ShowParticles",
            ),
            _ => (
                "custom_potion_effects",
                "id",
                NbtValue::String("minecraft:speed".into()),
                "show_particles",
            ),
        };
        for (visibility, texture) in [
            (NbtValue::Byte(0), "entity/projectiles/arrow"),
            (NbtValue::Int(0), "entity/projectiles/tipped_arrow"),
        ] {
            let effect = compound(&[(id_key, id.clone()), (particles_key, visibility.clone())]);
            let effects = NbtValue::List(NbtList::new(
                NbtTagType::Compound,
                vec![NbtValue::Compound(effect)],
            ));
            let saved = arrow(compound(&[(effects_key, effects)]));
            assert_eq!(
                set.resolve(&saved, version).textures[0].path,
                texture,
                "{version}/{particles_key}/{visibility:?}"
            );
        }
    }
}
