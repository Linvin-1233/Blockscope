use super::*;

// Official 1.21.9 release notes establish the registry introduction. Model
// geometry is independently sourced from supplied 1.21.10/11 and 26.2 jars.
#[test]
fn mannequin_introduction_boundary_is_java_1_21_9() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mannequin = entity("mannequin", NbtCompound::default());
    assert!(catalog.resolve(&mannequin, 4553).version_fallback);
    for version in [4554, 4556, 4671, 4786, MODERN] {
        let resolved = catalog.resolve(&mannequin, version);
        assert!(resolved.known);
        assert!(!resolved.version_fallback, "{version}");
        assert!(!resolved.variant_fallback, "{version}");
    }
}

#[test]
fn mannequin_profile_selects_offline_skin_geometry_and_avatar_scale() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [4554, 4556, 4671, 4786, MODERN] {
        for (profile, family_id, texture, fallback) in [
            (None, "mannequin_slim", "entity/player/slim/alex", false),
            (
                Some(compound([
                    ("id".into(), NbtValue::IntArray(vec![0, 0, 0, 15])),
                    ("model".into(), NbtValue::String("wide".into())),
                    (
                        "texture".into(),
                        NbtValue::String("example:entity/local_skin".into()),
                    ),
                ])),
                "mannequin_wide",
                "example:entity/local_skin",
                false,
            ),
            (
                Some(compound([(
                    "id".into(),
                    NbtValue::IntArray(vec![0, 0, 0, 15]),
                )])),
                "mannequin_wide",
                "entity/player/wide/steve",
                true,
            ),
        ] {
            let mut data = NbtCompound::default();
            if let Some(profile) = profile {
                data.insert("profile".into(), NbtValue::Compound(profile));
            }
            let resolved = catalog.resolve(&entity("mannequin", data), version);
            let ResolvedModel::Parts { family } = resolved.model else {
                panic!("parts")
            };
            let VariantModel::Parts(parts) = &resolved.variant.model else {
                panic!("parts")
            };
            assert_eq!(family.id, family_id);
            assert_eq!(parts.textures[0], texture);
            assert_eq!(resolved.pose.scale, 0.9375);
            assert_eq!(resolved.profile_fallback.is_some(), fallback);
        }
    }
}

#[test]
fn mannequin_unavailable_or_invalid_profiles_are_explicit_offline_fallbacks() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (profile, reason) in [
        (
            NbtValue::Compound(compound([(
                "texture".into(),
                NbtValue::String("https://example.invalid/skin.png".into()),
            )])),
            "invalid-profile-texture",
        ),
        (
            NbtValue::Compound(compound([(
                "texture".into(),
                NbtValue::String("example:../private".into()),
            )])),
            "invalid-profile-texture",
        ),
        (
            NbtValue::Compound(compound([("id".into(), NbtValue::IntArray(vec![1, 2, 3]))])),
            "invalid-profile-id",
        ),
    ] {
        let data = compound([("profile".into(), profile)]);
        let resolved = catalog.resolve(&entity("mannequin", data), MODERN);
        assert_eq!(resolved.profile_fallback, Some(reason));
        let VariantModel::Parts(parts) = &resolved.variant.model else {
            panic!("parts")
        };
        assert_eq!(parts.family, "mannequin_slim");
        assert_eq!(parts.textures[0], "entity/player/slim/alex");
    }
    // UUID.hashCode is signed; floorMod, not abs/remainder, chooses the slot.
    let data = compound([(
        "profile".into(),
        NbtValue::Compound(compound([(
            "id".into(),
            NbtValue::String("80000000-0000-0000-0000-000000000000".into()),
        )])),
    )]);
    let resolved = catalog.resolve(&entity("mannequin", data), MODERN);
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts")
    };
    assert_eq!(parts.family, "mannequin_wide");
    assert_eq!(parts.textures[0], "entity/player/wide/sunny");
}

#[test]
fn mannequin_name_only_profiles_use_exact_offline_identity_and_preserve_uuid_precedence() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [4554, 4556, 4671, 4786, MODERN] {
        for (name, model, texture) in [
            ("Steve", "mannequin_wide", "entity/player/wide/efe"),
            ("Alex", "mannequin_slim", "entity/player/slim/makena"),
            ("Notch", "mannequin_slim", "entity/player/slim/makena"),
            ("steve", "mannequin_slim", "entity/player/slim/makena"),
        ] {
            for profile in [
                NbtValue::String(name.into()),
                NbtValue::Compound(compound([("name".into(), NbtValue::String(name.into()))])),
            ] {
                let data = compound([("profile".into(), profile)]);
                let resolved = catalog.resolve(&entity("mannequin", data), version);
                let VariantModel::Parts(parts) = &resolved.variant.model else {
                    panic!("parts")
                };
                assert_eq!(parts.family, model, "{name} {version}");
                assert_eq!(parts.textures[0], texture, "{name} {version}");
                // Default skin selection is exact; the requested online skin
                // itself still cannot be claimed available offline.
                assert_eq!(
                    resolved.profile_fallback,
                    Some("profile-unavailable-offline")
                );
            }
        }
        let data = compound([(
            "profile".into(),
            NbtValue::Compound(compound([
                ("name".into(), NbtValue::String("Steve".into())),
                ("id".into(), NbtValue::IntArray(vec![0, 0, 0, 0])),
                (
                    "texture".into(),
                    NbtValue::String("example:entity/local_skin".into()),
                ),
            ])),
        )]);
        let resolved = catalog.resolve(&entity("mannequin", data), version);
        let VariantModel::Parts(parts) = &resolved.variant.model else {
            panic!("parts")
        };
        assert_eq!(parts.family, "mannequin_slim", "saved UUID wins over name");
        assert_eq!(parts.textures[0], "example:entity/local_skin");
        assert_eq!(resolved.profile_fallback, None);
    }
}
