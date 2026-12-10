use blockscope_entity::{
    EntityCatalog, ModelFamily, ModelPart, PartsVariant, ResolvedModel, Tint, VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

fn catalog(name: &str) -> EntityCatalog {
    let path = format!(
        "{}/data/models/animal/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let models = std::fs::read_to_string(path).expect("companion model file must exist");
    let registry = std::fs::read_to_string(format!(
        "{}/data/entities/animal_companions.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("actual companion registry must exist");
    let mut registry: serde_json::Value = serde_json::from_str(&registry).unwrap();
    registry["entities"]
        .as_array_mut()
        .unwrap()
        .retain(|entity| entity["id"].as_str() == Some(format!("minecraft:{name}").as_str()));
    assert_eq!(registry["entities"].as_array().unwrap().len(), 1);
    EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[&registry.to_string()],
        &[&models],
    )
    .unwrap()
}

fn family(catalog: &EntityCatalog, id: &str) -> ModelFamily {
    let family = catalog.families().find(|family| family.id == id).unwrap();
    assert!(!family.reviewed);
    assert_eq!(family.source_version, "26.2");
    family.clone()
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
            (actual[axis] - expected[axis]).abs() < 0.0001,
            "{actual:?} != {expected:?}"
        );
    }
}

#[test]
fn rabbit_adult_and_baby_preserve_distinct_unwrapped_geometry() {
    let catalog = catalog("rabbit");
    let adult = family(&catalog, "rabbit_adult");
    let baby = family(&catalog, "rabbit_baby");
    assert_eq!(adult.texture_size, [64, 64]);
    assert_eq!(baby.texture_size, [32, 32]);
    let head = part(&adult.parts, "head");
    close(head.pivot, [0.0, 6.2929, -4.1213]);
    close(dimensions(head, 0), [5.0; 3]);
    assert_eq!(head.boxes[0].uv, [0.0, 16.0]);
    close(part(&adult.parts, "body").rotation, [22.500053, 0.0, 0.0]);
    close(dimensions(part(&baby.parts, "body_r1"), 0), [4.0, 3.0, 6.0]);
    assert_eq!(part(&baby.parts, "body_r1").boxes[0].uv, [0.0, 8.0]);
    assert!(part(&baby.parts, "right_hind_leg").rotation[1] > 179.99);
}

#[test]
fn wolf_adult_and_baby_preserve_mirror_inflation_and_collar_slots() {
    let catalog = catalog("wolf");
    let adult = family(&catalog, "wolf_adult");
    let baby = family(&catalog, "wolf_baby");
    assert_eq!(adult.texture_size, [64, 32]);
    assert_eq!(baby.texture_size, [32, 32]);
    let head = part(&adult.parts, "real_head");
    close(dimensions(head, 0), [6.0, 6.0, 4.0]);
    close(head.pivot, [-1.0, 10.5, -7.0]);
    assert!(part(&adult.parts, "right_front_leg").boxes[0].mirror);
    assert!(!part(&adult.parts, "left_front_leg").boxes[0].mirror);
    let head = part(&baby.parts, "head");
    close(dimensions(head, 0), [6.0, 5.0, 5.0]);
    assert_eq!(head.boxes[0].inflate, 0.025);
    for family in [&adult, &baby] {
        let head = part(
            &family.parts,
            if family.id == "wolf_adult" {
                "real_head"
            } else {
                "head"
            },
        );
        let base: Vec<_> = head.boxes.iter().filter(|cube| cube.texture == 0).collect();
        let collar: Vec<_> = head.boxes.iter().filter(|cube| cube.texture == 1).collect();
        assert_eq!(base.len(), collar.len());
        for (base, collar) in base.into_iter().zip(collar) {
            assert_eq!(base.from, collar.from);
            assert_eq!(base.to, collar.to);
            assert_eq!(base.uv, collar.uv);
            assert!(collar.visible_when.is_some());
        }
    }
}

#[test]
fn cat_keeps_root_scale_out_of_cuboid_dimensions_and_uvs() {
    let catalog = catalog("cat");
    let adult = family(&catalog, "cat_adult");
    let baby = family(&catalog, "cat_baby");
    assert_eq!(adult.texture_size, [64, 32]);
    assert_eq!(baby.texture_size, [32, 32]);
    let head = part(&adult.parts, "head");
    close(dimensions(head, 0), [5.0, 4.0, 5.0]);
    close(head.pivot, [0.0, 9.0, -9.0]);
    assert_eq!(head.boxes[0].uv, [0.0, 0.0]);
    close(adult.translation, [0.0, -0.0002, 0.0]);
    close(dimensions(part(&adult.parts, "body"), 0), [4.0, 16.0, 6.0]);
    assert_eq!(part(&adult.parts, "tail2").boxes[0].inflate, -0.02);
    close(dimensions(part(&baby.parts, "head"), 0), [5.0, 4.0, 4.0]);
    close(dimensions(part(&baby.parts, "body"), 0), [4.0, 3.0, 7.0]);
    let collar = head.boxes.iter().find(|cube| cube.texture == 1).unwrap();
    assert_eq!(collar.inflate, 0.01);
    assert_eq!(collar.from, head.boxes[0].from);
    assert_eq!(collar.to, head.boxes[0].to);
    assert_eq!(collar.uv, head.boxes[0].uv);
    assert!(baby.notes.as_deref().unwrap().contains("root scale 1.01"));
    assert!(
        part(&baby.parts, "head")
            .boxes
            .iter()
            .all(|cube| cube.texture == 0)
    );
}

#[test]
fn fox_adult_and_baby_keep_tail_parent_and_separate_atlases() {
    let catalog = catalog("fox");
    let adult = family(&catalog, "fox_adult");
    let baby = family(&catalog, "fox_baby");
    assert_eq!(adult.texture_size, [48, 32]);
    assert_eq!(baby.texture_size, [32, 32]);
    close(part(&adult.parts, "head").pivot, [-1.0, 7.5, -3.0]);
    close(dimensions(part(&adult.parts, "head"), 0), [8.0, 6.0, 6.0]);
    let body = part(&adult.parts, "body");
    assert_eq!(body.children[0].name, "tail");
    close(body.children[0].pivot, [-4.0, -7.0, -7.0]);
    close(body.children[0].rotation, [3.0, 0.0, 0.0]);
    assert_eq!(
        part(&adult.parts, "right_front_leg").boxes[0].inflate,
        0.001
    );
    close(dimensions(part(&baby.parts, "head"), 0), [6.0, 5.0, 5.0]);
    assert_eq!(part(&baby.parts, "tail").boxes[0].uv, [0.0, 20.0]);
}

#[test]
fn custom_catalog_uses_saved_age_and_registry_scale_without_resizing_cat_uvs() {
    for name in ["rabbit", "wolf", "cat", "fox"] {
        let catalog = catalog(name);
        let adult_scale = if name == "cat" { 0.8 } else { 1.0 };
        for (age, small) in [
            (Some(NbtValue::Int(-24000)), true),
            (Some(NbtValue::Int(-1)), true),
            (Some(NbtValue::Int(0)), false),
            (Some(NbtValue::Int(100)), false),
            (Some(NbtValue::String("-1".to_string())), false),
            (None, false),
        ] {
            let mut data = NbtCompound::default();
            if let Some(age) = age {
                data.insert("Age".to_string(), age);
            }
            let entity = Entity {
                id: format!("minecraft:{name}"),
                local_pos: [0.0; 3],
                rotation: [0.0; 2],
                motion: None,
                data,
            };
            let resolved = catalog.resolve(&entity, 4903);
            let ResolvedModel::Parts { family } = resolved.model else {
                panic!("parts required")
            };
            assert_eq!(
                family.id,
                format!("{name}_{}", if small { "baby" } else { "adult" })
            );
            assert_eq!(resolved.pose.scale, if small { 1.0 } else { adult_scale });
        }
    }
}

#[test]
fn wolf_collar_visibility_uses_persisted_owner_not_always_saved_collar_color() {
    let catalog = catalog("wolf");
    for id in ["wolf_adult", "wolf_baby"] {
        let family = family(&catalog, id);
        let head = part(
            &family.parts,
            if id == "wolf_adult" {
                "real_head"
            } else {
                "head"
            },
        );
        let predicate = head
            .boxes
            .iter()
            .find(|cube| cube.texture == 1)
            .unwrap()
            .visible_when
            .as_ref()
            .unwrap();
        let mut entity = Entity {
            id: "minecraft:wolf".to_string(),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data: NbtCompound::default(),
        };
        entity
            .data
            .insert("CollarColor".to_string(), NbtValue::Byte(14));
        assert!(!predicate.evaluate(&entity));
        entity
            .data
            .insert("Owner".to_string(), NbtValue::IntArray(vec![1, 2, 3, 4]));
        assert!(predicate.evaluate(&entity));
    }
}

fn entity(name: &str, age: i32, fields: &[(&str, NbtValue)]) -> Entity {
    let mut data = NbtCompound::default();
    data.insert("Age".to_string(), NbtValue::Int(age));
    for (key, value) in fields {
        data.insert((*key).to_string(), value.clone());
    }
    Entity {
        id: format!("minecraft:{name}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn selected_path(parts: &PartsVariant, entity: &Entity, slot: usize) -> Option<String> {
    let Some(selector) = parts
        .texture_selectors
        .iter()
        .find(|selector| selector.slot == slot)
    else {
        return parts.textures.get(slot).cloned();
    };
    let key = match selector.source.get(&entity.data) {
        Some(NbtValue::String(value)) => Some(value.clone()),
        Some(NbtValue::Int(value)) => Some(value.to_string()),
        _ => None,
    };
    key.and_then(|key| selector.cases.get(&key).cloned())
        .or_else(|| selector.default.clone())
}

fn assert_selection(catalog: &EntityCatalog, entity: &Entity, expected: &str, tame: bool) {
    let resolved = catalog.resolve(entity, 4903);
    assert!(resolved.known);
    assert!(!resolved.variant_fallback);
    assert!(!resolved.version_fallback);
    let small = matches!(entity.data.get("Age"), Some(NbtValue::Int(age)) if *age < 0);
    let name = entity.id.strip_prefix("minecraft:").unwrap();
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts required")
    };
    assert_eq!(
        parts.family,
        format!("{name}_{}", if small { "baby" } else { "adult" })
    );
    assert_eq!(selected_path(parts, entity, 0).as_deref(), Some(expected));
    assert_eq!(
        resolved.pose.scale,
        if name == "cat" && !small { 0.8 } else { 1.0 }
    );
    assert!(!resolved.variant.reviewed);
    assert_eq!(resolved.variant.source_version, "26.2");
    assert_eq!(
        resolved.variant.id,
        if tame {
            if small { "tame_baby" } else { "tame" }
        } else if small {
            "baby"
        } else {
            "default"
        }
    );
}

#[test]
fn actual_registry_sweeps_all_rabbit_cat_wolf_and_fox_texture_cases() {
    let mut count = 0;
    for name in ["rabbit", "cat", "wolf", "fox"] {
        let catalog = catalog(name);
        let cases: Vec<(&str, &str)> = match name {
            "rabbit" => vec![
                ("0", "brown"),
                ("1", "white"),
                ("2", "black"),
                ("3", "white_splotched"),
                ("4", "gold"),
                ("5", "salt"),
                ("99", "caerbannog"),
            ],
            "cat" => [
                "tabby",
                "black",
                "red",
                "siamese",
                "british_shorthair",
                "calico",
                "persian",
                "ragdoll",
                "white",
                "jellie",
                "all_black",
            ]
            .map(|v| (v, v))
            .to_vec(),
            "wolf" => [
                "pale", "spotted", "snowy", "black", "ashen", "rusty", "woods", "chestnut",
                "striped",
            ]
            .map(|v| (v, v))
            .to_vec(),
            "fox" => vec![("red", ""), ("snow", "_snow")],
            _ => unreachable!(),
        };
        for age in [0, -1] {
            let sample = catalog.resolve(&entity(name, age, &[]), 4903);
            let VariantModel::Parts(sample_parts) = &sample.variant.model else {
                panic!("parts required")
            };
            // `animal_state` resolves the wolf and fox coats from saved state, so
            // the resolved variant no longer carries the declared selector.
            if matches!(name, "rabbit" | "cat") {
                assert_eq!(sample_parts.texture_selectors.len(), 1);
                let selector = &sample_parts.texture_selectors[0];
                assert_eq!(selector.slot, 0);
                assert_eq!(selector.cases.len(), cases.len());
                for (key, _) in &cases {
                    let key = if name == "cat" {
                        format!("minecraft:{key}")
                    } else {
                        (*key).to_string()
                    };
                    assert!(selector.cases.contains_key(&key), "{name}: missing {key}");
                }
            } else {
                assert!(sample_parts.texture_selectors.is_empty());
            }
            for (key, texture) in &cases {
                for tame in [false, true] {
                    if tame && name != "wolf" {
                        continue;
                    }
                    let (source, value) = match name {
                        "rabbit" => ("RabbitType", NbtValue::Int(key.parse().unwrap())),
                        "fox" => ("Type", NbtValue::String((*key).to_string())),
                        _ => ("variant", NbtValue::String(format!("minecraft:{key}"))),
                    };
                    let mut fields = vec![(source, value)];
                    if tame {
                        fields.push(("Owner", NbtValue::IntArray(vec![1, 2, 3, 4])));
                    }
                    let stem = match name {
                        "wolf" => format!(
                            "wolf{}{}",
                            if *texture == "pale" {
                                String::new()
                            } else {
                                format!("_{texture}")
                            },
                            if tame { "_tame" } else { "" }
                        ),
                        "fox" => format!("fox{texture}"),
                        _ => format!("{name}_{texture}"),
                    };
                    let expected =
                        format!("entity/{name}/{stem}{}", if age < 0 { "_baby" } else { "" });
                    assert_selection(&catalog, &entity(name, age, &fields), &expected, tame);
                    count += 1;
                }
            }
        }
    }
    assert_eq!(count, 76);
}

#[test]
fn actual_registry_missing_unknown_and_wrong_type_variants_use_documented_defaults() {
    for (name, source, default) in [
        ("rabbit", "RabbitType", "rabbit_brown"),
        ("cat", "variant", "cat_black"),
        ("wolf", "variant", "wolf"),
        ("fox", "Type", "fox"),
    ] {
        let catalog = catalog(name);
        for age in [0, -1] {
            for value in [
                None,
                Some(NbtValue::String("minecraft:unknown".to_string())),
                Some(NbtValue::Compound(NbtCompound::default())),
            ] {
                let fields = value.map(|value| vec![(source, value)]).unwrap_or_default();
                let expected = format!(
                    "entity/{name}/{default}{}",
                    if age < 0 { "_baby" } else { "" }
                );
                assert_selection(&catalog, &entity(name, age, &fields), &expected, false);
            }
        }
    }
}

#[test]
fn actual_registry_collar_texture_tints_preserve_base_and_baby_cat_blocker() {
    for name in ["cat", "wolf"] {
        let catalog = catalog(name);
        for age in [0, -1] {
            for color in [0, 14, 15] {
                let entity = entity(
                    name,
                    age,
                    &[
                        ("Owner", NbtValue::IntArray(vec![1, 2, 3, 4])),
                        ("CollarColor", NbtValue::Byte(color)),
                    ],
                );
                let resolved = catalog.resolve(&entity, 4903);
                let VariantModel::Parts(parts) = &resolved.variant.model else {
                    panic!("parts required")
                };
                assert!(parts.tint.is_none());
                if name == "cat" && age < 0 {
                    assert_eq!(parts.textures.len(), 1);
                    assert!(parts.texture_tints.is_empty());
                    continue;
                }
                assert_eq!(parts.texture_tints.len(), 2);
                assert!(parts.texture_tints[0].is_none());
                // WolfCollarLayer and CatCollarLayer tint with
                // DyeColor.getTextureDiffuseColor, resolved by animal_state.
                let Some(Tint::Fixed { color: tint }) = &parts.texture_tints[1] else {
                    panic!("collar fixed tint required")
                };
                let expected = [
                    "f9fffe", "f9801d", "c74ebd", "3ab3da", "fed83d", "80c71f", "f38baa", "474f52",
                    "9d9d97", "169c9c", "8932b8", "3c44aa", "835432", "5e7c16", "b02e26", "1d1d21",
                ][usize::from(color as u8)];
                assert_eq!(tint, expected);
                assert_eq!(
                    parts.textures[1],
                    format!(
                        "entity/{name}/{name}_collar{}",
                        if age < 0 { "_baby" } else { "" }
                    )
                );
            }
        }
    }
}

#[test]
fn actual_registry_uses_the_26_x_contract_and_ignores_legacy_aliases_as_saved_fields() {
    let text = std::fs::read_to_string(format!(
        "{}/data/entities/animal_companions.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let registry: serde_json::Value = serde_json::from_str(&text).unwrap();
    let entries = registry["entities"].as_array().unwrap();
    assert_eq!(entries.len(), 4);
    for entry in entries {
        assert_eq!(
            entry["versions"],
            serde_json::json!({"min": 4786, "max": 5023})
        );
        assert_eq!(entry["defaultVariant"], "default");
    }
    for (name, field, value, expected) in [
        ("cat", "CatType", NbtValue::Int(10), "entity/cat/cat_black"),
        (
            "wolf",
            "Variant",
            NbtValue::String("minecraft:spotted".to_string()),
            "entity/wolf/wolf",
        ),
        (
            "fox",
            "type",
            NbtValue::String("snow".to_string()),
            "entity/fox/fox",
        ),
        (
            "rabbit",
            "variant",
            NbtValue::String("minecraft:gold".to_string()),
            "entity/rabbit/rabbit_brown",
        ),
    ] {
        assert_selection(
            &catalog(name),
            &entity(name, 0, &[(field, value)]),
            expected,
            false,
        );
    }
}
