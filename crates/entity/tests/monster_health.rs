use blockscope_entity::{EntityCatalog, ResolvedEntity, VariantModel};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

fn compound(entries: &[(&str, NbtValue)]) -> NbtCompound {
    let mut compound = NbtCompound::default();
    for (key, value) in entries {
        compound.insert((*key).to_owned(), value.clone());
    }
    compound
}

fn list(entries: Vec<NbtCompound>) -> NbtValue {
    NbtValue::List(NbtList {
        element_type: NbtTagType::Compound,
        values: entries.into_iter().map(NbtValue::Compound).collect(),
    })
}

fn resolve(catalog: &EntityCatalog, id: &str, version: i32, data: NbtCompound) -> ResolvedEntity {
    catalog.resolve(
        &Entity {
            id: id.to_string(),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data,
        },
        version,
    )
}

#[test]
fn wither_uses_the_exact_inclusive_half_health_boundary() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (_, version) in catalog.versions() {
        for (health, expected) in [(150.0_f32, "powered"), (150.00005, "default")] {
            let saved = compound(&[("Health", NbtValue::Float(health))]);
            let resolved = resolve(&catalog, "minecraft:wither", *version, saved);
            assert_eq!(resolved.variant.id, expected, "{version}: Health {health}");
            assert!(!resolved.variant_fallback);
        }
    }
}

#[test]
fn saved_max_health_selects_existing_layers_across_the_attribute_formats() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, list_key, id_key, id, base_key) in [
        (
            3465,
            "Attributes",
            "Name",
            "minecraft:generic.max_health",
            "Base",
        ),
        (
            3839,
            "Attributes",
            "Name",
            "minecraft:generic.max_health",
            "Base",
        ),
        (
            3953,
            "attributes",
            "id",
            "minecraft:generic.max_health",
            "base",
        ),
        (
            3955,
            "attributes",
            "id",
            "minecraft:generic.max_health",
            "base",
        ),
        (4080, "attributes", "id", "minecraft:max_health", "base"),
        (4903, "attributes", "id", "minecraft:max_health", "base"),
    ] {
        let attribute = |base| {
            list(vec![compound(&[
                (id_key, NbtValue::String(id.into())),
                (base_key, NbtValue::Double(base)),
            ])])
        };
        let saved = compound(&[
            ("Health", NbtValue::Float(200.0)),
            (list_key, attribute(600.0)),
            ("Invul", NbtValue::Int(110)),
        ]);
        let wither = resolve(&catalog, "minecraft:wither", version, saved);
        assert_eq!(wither.variant.id, "powered", "DataVersion {version}");
        assert!(wither.code_paths.contains(list_key));
        assert!(!wither.variant_fallback);
        assert_eq!(wither.pose.scale, 1.75);
        let VariantModel::Parts(parts) = &wither.variant.model else {
            panic!("expected Wither parts");
        };
        assert_eq!(parts.family, "wither_armor");
        assert_eq!(
            parts.textures,
            [
                "entity/wither/wither_invulnerable",
                "entity/wither/wither_armor"
            ]
        );

        let saved = compound(&[
            ("Health", NbtValue::Float(80.0)),
            (list_key, attribute(200.0)),
        ]);
        let golem = resolve(&catalog, "minecraft:iron_golem", version, saved);
        assert_eq!(
            golem.variant.id, "crackiness_medium",
            "DataVersion {version}"
        );
        assert!(!golem.variant_fallback);
        let VariantModel::Parts(parts) = &golem.variant.model else {
            panic!("expected Iron Golem parts");
        };
        assert_eq!(parts.textures[0], "entity/iron_golem/iron_golem");
        assert_eq!(
            parts.textures[1],
            "entity/iron_golem/iron_golem_crackiness_medium"
        );
        assert_eq!(parts.texture_overlays.len(), 1);
        assert_eq!(parts.texture_overlays[0].texture, 1);
    }
}

#[test]
fn permanent_modifiers_apply_to_max_health_in_operation_order() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3465, 3955, 4903] {
        let legacy = version < 3953;
        let (attribute_key, id_key, base_key, modifiers_key) = if legacy {
            ("Attributes", "Name", "Base", "Modifiers")
        } else {
            ("attributes", "id", "base", "modifiers")
        };
        let attribute_id = if version < 4080 {
            "generic.max_health"
        } else {
            "max_health"
        };
        let modifiers = [
            (2, "add_multiplied_total", 0.5),
            (1, "add_multiplied_base", 1.0),
            (0, "add_value", 100.0),
        ]
        .map(|(index, operation, amount)| {
            if legacy {
                compound(&[
                    ("UUID", NbtValue::IntArray(vec![0, 0, 0, index])),
                    ("Name", NbtValue::String(operation.into())),
                    ("Operation", NbtValue::Int(index)),
                    ("Amount", NbtValue::Double(amount)),
                ])
            } else {
                compound(&[
                    ("id", NbtValue::String(format!("test:modifier_{index}"))),
                    ("operation", NbtValue::String(operation.into())),
                    ("amount", NbtValue::Double(amount)),
                ])
            }
        });
        let saved = compound(&[
            ("Health", NbtValue::Float(300.0)),
            (
                attribute_key,
                list(vec![compound(&[
                    (id_key, NbtValue::String(attribute_id.into())),
                    (base_key, NbtValue::Double(100.0)),
                    (modifiers_key, list(modifiers.into())),
                ])]),
            ),
        ]);
        // (100 + 100) * (1 + 1) * (1 + 0.5) = 600, whose midpoint is 300.
        let wither = resolve(&catalog, "minecraft:wither", version, saved);
        assert_eq!(wither.variant.id, "powered", "DataVersion {version}");
    }
}

#[test]
fn absent_unrecognized_and_malformed_attributes_follow_vanilla_defaults() {
    let catalog = EntityCatalog::builtin().unwrap();
    let modern = |id: &str, base| {
        list(vec![compound(&[
            ("id", NbtValue::String(id.into())),
            ("base", base),
        ])])
    };
    for (version, attribute, expected) in [
        (
            4903,
            modern("generic.max_health", NbtValue::Double(100.0)),
            "powered",
        ),
        (
            3955,
            modern("max_health", NbtValue::Double(100.0)),
            "powered",
        ),
        (4903, NbtValue::String("invalid list".into()), "powered"),
        (
            4903,
            modern("max_health", NbtValue::String("invalid base".into())),
            "powered",
        ),
        (
            4671,
            modern("max_health", NbtValue::String("invalid base".into())),
            "default",
        ),
        (
            4903,
            modern("max_health", NbtValue::Double(f64::NAN)),
            "default",
        ),
        (4903, modern("max_health", NbtValue::Double(0.0)), "default"),
    ] {
        let saved = compound(&[
            ("Health", NbtValue::Float(120.0)),
            ("attributes", attribute),
        ]);
        let wither = resolve(&catalog, "minecraft:wither", version, saved);
        assert_eq!(wither.variant.id, expected, "DataVersion {version}");
    }

    let raised_max_health = modern("max_health", NbtValue::Double(600.0));
    let saved = compound(&[("attributes", raised_max_health)]);
    for (version, expected) in [(4189, "powered"), (4325, "default")] {
        let wither = resolve(&catalog, "minecraft:wither", version, saved.clone());
        assert_eq!(
            wither.variant.id, expected,
            "DataVersion {version}: no Health"
        );
    }

    let saved = compound(&[
        ("Health", NbtValue::Float(600.0)),
        ("attributes", modern("max_health", NbtValue::Double(2000.0))),
    ]);
    let wither = resolve(&catalog, "minecraft:wither", 4903, saved);
    assert_eq!(wither.variant.id, "default", "maximum clamps to 1024");
}
