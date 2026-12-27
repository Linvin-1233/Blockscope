use blockscope_entity::{EntityCatalog, ModelPart, ResolvedEntity, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

const SPECIES: &[&str] = &["donkey", "mule", "skeleton_horse", "zombie_horse", "horse"];
const RELEASES: &[i32] = &[
    3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554, 4556,
];

fn compound(fields: &[(&str, NbtValue)]) -> NbtValue {
    let mut compound = NbtCompound::default();
    for (name, value) in fields {
        compound.insert((*name).into(), value.clone());
    }
    NbtValue::Compound(compound)
}

fn stack(item: &str, version: i32) -> NbtValue {
    let count = if version < 3837 {
        ("Count", NbtValue::Byte(1))
    } else {
        ("count", NbtValue::Int(1))
    };
    compound(&[("id", NbtValue::String(format!("minecraft:{item}"))), count])
}

fn resolve(species: &str, version: i32, age: i32, fields: &[(&str, NbtValue)]) -> ResolvedEntity {
    let NbtValue::Compound(mut data) = compound(fields) else {
        unreachable!()
    };
    data.insert("Age".into(), NbtValue::Int(age));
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

fn parts(entity: &ResolvedEntity) -> &[ModelPart] {
    let ResolvedModel::Parts { family } = &entity.model else {
        panic!("expected equine parts")
    };
    assert_eq!(family.texture_size, [64, 64]);
    &family.parts
}

fn find<'a>(parts: &'a [ModelPart], name: &str) -> Option<&'a ModelPart> {
    for part in parts {
        if part.name == name {
            return Some(part);
        }
        if let Some(child) = find(&part.children, name) {
            return Some(child);
        }
    }
    None
}

fn textures(entity: &ResolvedEntity) -> &[String] {
    let VariantModel::Parts(model) = &entity.variant.model else {
        panic!("expected equine textures")
    };
    &model.textures
}

#[test]
fn every_audited_release_has_real_adult_and_foal_catalog_entries() {
    for &version in RELEASES {
        for &species in SPECIES {
            for age in [0, -24000] {
                let mount = resolve(species, version, age, &[]);
                assert!(!mount.version_fallback, "{version}/{species}/{age}");
                assert!(!mount.variant_fallback, "{version}/{species}/{age}");
                assert_eq!(mount.variant.id, if age < 0 { "baby" } else { "default" });
                assert!(
                    !textures(&mount)[0].ends_with("_baby"),
                    "{version}/{species}"
                );
            }
        }
    }
    assert!(resolve("horse", 4557, 0, &[]).version_fallback);
    assert!(resolve("donkey", 4557, 0, &[]).version_fallback);
}

#[test]
fn foal_leg_layers_change_before_species_scale_moves_into_the_rig() {
    let old = resolve("donkey", 3955, -24000, &[]);
    let split = resolve("donkey", 4080, -24000, &[]);
    let baked = resolve("donkey", 4189, -24000, &[]);
    assert!(find(parts(&old), "left_front_baby_leg").is_some());
    assert_eq!(
        find(parts(&split), "left_front_leg").unwrap().scale,
        [0.5; 3]
    );
    assert_eq!(split.pose.scale, 0.87);
    assert_eq!(baked.pose.scale, 1.0);
    assert_eq!(
        find(parts(&baked), "__jar_root__").unwrap().scale,
        [0.87; 3]
    );
    assert!(
        find(parts(&baked), "__jar_cube_left_front_leg_0")
            .unwrap()
            .boxes[0]
            .mirror
    );
    assert_eq!(
        find(parts(&resolve("horse", 3578, 0, &[])), "body")
            .unwrap()
            .pivot[1],
        13.0
    );
}

#[test]
fn chest_and_reins_follow_saved_state_and_the_saddle_atlas_boundary() {
    let passengers = NbtValue::List(NbtList {
        element_type: NbtTagType::Compound,
        values: vec![compound(&[(
            "id",
            NbtValue::String("minecraft:pig".into()),
        )])],
    });
    for version in [3578, 3837, 4080, 4189, 4325, 4556] {
        let plain = resolve("donkey", version, 0, &[]);
        assert!(plain.pose.hidden_parts.contains("left_chest"));
        let separately_textured = version >= 4325;
        let saddle = stack("saddle", version);
        let (path, value, stale_path, stale_value) = if separately_textured {
            (
                "equipment",
                compound(&[("saddle", saddle.clone())]),
                "SaddleItem",
                saddle,
            )
        } else {
            (
                "SaddleItem",
                saddle.clone(),
                "equipment",
                compound(&[("saddle", saddle)]),
            )
        };
        let equipped = resolve(
            "donkey",
            version,
            -24000,
            &[("ChestedHorse", NbtValue::Byte(1)), (path, value.clone())],
        );
        assert!(!equipped.pose.hidden_parts.contains("left_chest"));
        assert_eq!(
            textures(&equipped).len(),
            if separately_textured { 2 } else { 1 }
        );
        let prefix = if separately_textured {
            "animal_saddle_"
        } else {
            ""
        };
        let saddle_name = format!("{prefix}saddle");
        let line_name = format!("{prefix}left_saddle_line");
        assert!(find(parts(&equipped), &saddle_name).is_some());
        assert!(!equipped.pose.hidden_parts.contains(&saddle_name));
        assert!(equipped.pose.hidden_parts.contains(&line_name));
        let ridden = resolve(
            "donkey",
            version,
            0,
            &[(path, value), ("Passengers", passengers.clone())],
        );
        assert!(!ridden.pose.hidden_parts.contains(&line_name));
        let stale = resolve("donkey", version, 0, &[(stale_path, stale_value)]);
        assert_eq!(textures(&stale), textures(&plain));
        assert!(stale.pose.hidden_parts.contains("saddle") || separately_textured);
    }
}

#[test]
fn horse_armor_reads_each_saved_slot_and_keeps_the_foal_rig() {
    for (version, key, path) in [
        (3700, "ArmorItem", "entity/horse/armor/horse_armor_iron"),
        (
            3837,
            "body_armor_item",
            "entity/horse/armor/horse_armor_iron",
        ),
        (4080, "body_armor_item", "entity/equipment/horse_body/iron"),
        (4189, "body_armor_item", "entity/equipment/horse_body/iron"),
        (4325, "equipment", "entity/equipment/horse_body/iron"),
        (4556, "equipment", "entity/equipment/horse_body/iron"),
    ] {
        let armor = stack("iron_horse_armor", version);
        let armor = if key == "equipment" {
            compound(&[("body", armor)])
        } else {
            armor
        };
        for age in [0, -24000] {
            let horse = resolve("horse", version, age, &[(key, armor.clone())]);
            let coat = &find(parts(&horse), "body").unwrap().boxes[0];
            let armor_body = &find(parts(&horse), "animal_armor_body").unwrap().boxes[0];
            assert_eq!((armor_body.from, armor_body.to), (coat.from, coat.to));
            assert!(
                armor_body.inflate > coat.inflate,
                "{version}/{age}: armor torso must clear the coat in the strict depth test"
            );
        }
        let horse = resolve("horse", version, -24000, &[(key, armor)]);
        assert_eq!(textures(&horse).last().unwrap(), path, "{version}");
        let leg = if version < 4080 {
            "animal_armor_left_front_baby_leg"
        } else {
            "animal_armor_left_front_leg"
        };
        assert!(find(parts(&horse), leg).is_some(), "{version}");
    }
    let leather = resolve(
        "horse",
        4325,
        0,
        &[(
            "equipment",
            compound(&[("body", stack("leather_horse_armor", 4325))]),
        )],
    );
    assert_eq!(
        textures(&leather).last().unwrap(),
        "entity/equipment/horse_body/leather"
    );

    let equipped = resolve(
        "horse",
        4556,
        0,
        &[(
            "equipment",
            compound(&[
                ("saddle", stack("saddle", 4556)),
                ("body", stack("copper_horse_armor", 4556)),
            ]),
        )],
    );
    assert!(textures(&equipped).ends_with(&[
        "entity/equipment/horse_body/copper".into(),
        "entity/equipment/horse_saddle/saddle".into(),
    ]));
}

#[test]
fn saved_scale_multiplies_either_renderer_or_baked_species_scale() {
    for (version, scale, list, id, name, base, modifiers, amount, operation) in [
        (
            3837,
            0.87,
            "Attributes",
            "Name",
            "generic.scale",
            "Base",
            "Modifiers",
            "Amount",
            "Operation",
        ),
        (
            3953,
            0.87,
            "attributes",
            "id",
            "generic.scale",
            "base",
            "modifiers",
            "amount",
            "operation",
        ),
        (
            4080,
            0.87,
            "attributes",
            "id",
            "scale",
            "base",
            "modifiers",
            "amount",
            "operation",
        ),
        (
            4556,
            1.0,
            "attributes",
            "id",
            "scale",
            "base",
            "modifiers",
            "amount",
            "operation",
        ),
    ] {
        let old = version < 3953;
        let operator = |index, name: &str| {
            if old {
                NbtValue::Int(index)
            } else {
                NbtValue::String(name.into())
            }
        };
        let modifier = |index, name, value| {
            compound(&[
                (
                    "id",
                    NbtValue::String(format!("minecraft:scale_test_{index}")),
                ),
                ("UUID", NbtValue::IntArray(vec![0, 0, 0, index])),
                (amount, NbtValue::Double(value)),
                (operation, operator(index, name)),
            ])
        };
        let attributes = NbtValue::List(NbtList {
            element_type: NbtTagType::Compound,
            values: vec![compound(&[
                (id, NbtValue::String(format!("minecraft:{name}"))),
                (base, NbtValue::Double(2.0)),
                (
                    modifiers,
                    NbtValue::List(NbtList {
                        element_type: NbtTagType::Compound,
                        values: vec![
                            modifier(0, "add_value", 0.5),
                            modifier(1, "add_multiplied_base", 0.2),
                            modifier(2, "add_multiplied_total", 0.25),
                        ],
                    }),
                ),
            ])],
        });
        let donkey = resolve("donkey", version, -24000, &[(list, attributes)]);
        assert!((donkey.pose.scale - 3.75 * scale).abs() < 1e-6, "{version}");
    }
}

#[test]
fn exact_equine_audit_does_not_claim_reads_for_custom_catalogs() {
    let custom = EntityCatalog::from_json(
        r#"{"schemaVersion":1,"versions":[{"label":"1.21.10","dataVersion":4556}]}"#,
        &[r#"{"schemaVersion":1,"entities":[{
            "id":"minecraft:horse", "versions":{"min":4556,"max":4556}, "category":"animal",
            "dimensions":{"width":1.3964844,"height":1.6}, "defaultVariant":"default",
            "variants":[{"id":"default","model":{"kind":"parts","family":"horse_adult",
                "scale":0.7,"textures":["entity/horse/horse_white"]},"reviewed":false,"sourceVersion":"custom"}]
        }]}"#],
        &[include_str!("../data/models/animal/horse.json")],
    )
    .unwrap();
    let mut data = NbtCompound::default();
    data.insert(
        "equipment".into(),
        compound(&[("saddle", stack("saddle", 4556))]),
    );
    let horse = Entity {
        id: "minecraft:horse".into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    };
    let builtin = EntityCatalog::builtin().unwrap();
    assert!(
        builtin
            .equine_consumed_paths(&horse, 4556)
            .unwrap()
            .contains("equipment.saddle.id")
    );
    let resolved = custom.resolve(&horse, 4556);
    assert!(!resolved.variant_fallback);
    assert_eq!(resolved.pose.scale, 0.7);
    assert_eq!(textures(&resolved), ["entity/horse/horse_white"]);
    assert!(custom.equine_consumed_paths(&horse, 4556).is_none());
}
