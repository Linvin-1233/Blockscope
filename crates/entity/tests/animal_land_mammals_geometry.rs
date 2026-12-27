use blockscope_entity::{
    EntityCatalog, EntityCategory, ModelFamily, ModelPart, PartsVariant, ResolvedModel,
    VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::fs;
use std::path::Path;

fn catalog() -> EntityCatalog {
    let models_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/models/animal");
    let mut model_files = fs::read_dir(&models_dir)
        .expect("animal model directory")
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("land_mammals") && name.ends_with(".json"))
        })
        .collect::<Vec<_>>();
    model_files.sort();
    assert_eq!(model_files.len(), 7, "all land mammal model batches");
    let models = model_files
        .iter()
        .map(|path| fs::read_to_string(path).expect("land mammal model file"))
        .collect::<Vec<_>>();
    let model_refs = models.iter().map(String::as_str).collect::<Vec<_>>();
    let registry = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("data/entities/animal_land_mammals.json"),
    )
    .expect("land mammal entity registry");

    EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[&registry],
        &model_refs,
    )
    .expect("custom land mammal catalog must load")
}

fn entity(name: &str, age: Option<i32>, fields: &[(&str, NbtValue)]) -> Entity {
    let mut data = NbtCompound::default();
    if let Some(age) = age {
        data.insert("Age".to_string(), NbtValue::Int(age));
    }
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

fn family(catalog: &EntityCatalog, id: &str) -> ModelFamily {
    let family = catalog
        .families()
        .find(|family| family.id == id)
        .unwrap_or_else(|| panic!("missing model family {id}"));
    assert!(!family.reviewed, "{id} must remain unreviewed");
    assert_eq!(family.source_version, "26.2", "{id}");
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

fn close(actual: [f32; 3], expected: [f32; 3]) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 1e-4,
            "{actual:?} != {expected:?}"
        );
    }
}

fn close2(actual: [f32; 2], expected: [f32; 2]) {
    for axis in 0..2 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 1e-6,
            "{actual:?} != {expected:?}"
        );
    }
}

fn assert_box(
    part: &ModelPart,
    index: usize,
    from: [f32; 3],
    to: [f32; 3],
    uv: [f32; 2],
    inflate: f32,
    mirror: bool,
) {
    let cube = &part.boxes[index];
    close(cube.from, from);
    close(cube.to, to);
    close2(cube.uv, uv);
    assert!((cube.inflate - inflate).abs() < 1e-5, "{cube:?}");
    assert_eq!(cube.mirror, mirror);
}

fn selected_texture(parts: &PartsVariant, entity: &Entity, slot: usize) -> Option<String> {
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

fn resolved_parts(
    catalog: &EntityCatalog,
    entity: &Entity,
) -> (PartsVariant, blockscope_entity::ResolvedEntity) {
    let resolved = catalog.resolve(entity, 4903);
    assert!(resolved.known);
    assert!(!resolved.variant_fallback);
    assert!(!resolved.version_fallback);
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("expected parts variant");
    };
    ((**parts).clone(), resolved)
}

fn equipment_body(item: &str) -> NbtValue {
    let mut stack = NbtCompound::default();
    stack.insert("id".to_string(), NbtValue::String(item.to_string()));
    let mut equipment = NbtCompound::default();
    equipment.insert("body".to_string(), NbtValue::Compound(stack));
    NbtValue::Compound(equipment)
}

#[test]
fn custom_catalog_covers_exactly_the_fifteen_land_mammal_ids_and_26_2_dimensions() {
    let catalog = catalog();
    let expected = [
        ("armadillo", 0.7, 0.65),
        ("camel", 1.7, 2.375),
        ("donkey", 1.3964844, 1.5),
        ("goat", 0.9, 1.3),
        ("llama", 0.9, 1.87),
        ("mooshroom", 0.9, 1.4),
        ("mule", 1.3964844, 1.6),
        ("ocelot", 0.6, 0.7),
        ("panda", 1.3, 1.25),
        ("polar_bear", 1.4, 1.4),
        ("sniffer", 1.9, 1.75),
        ("strider", 0.9, 1.7),
        ("trader_llama", 0.9, 1.87),
        ("skeleton_horse", 1.3964844, 1.6),
        ("zombie_horse", 1.3964844, 1.6),
    ];
    assert_eq!(catalog.entity_types().count(), expected.len());
    for (name, width, height) in expected {
        let resolved = catalog.resolve(&entity(name, Some(0), &[]), 4903);
        assert!(resolved.known);
        assert_eq!(resolved.entity_type.id, format!("minecraft:{name}"));
        assert_eq!(resolved.entity_type.category, EntityCategory::Animal);
        assert_eq!(
            resolved.entity_type.versions,
            blockscope_entity::VersionRange {
                min: 4786,
                max: Some(5023)
            }
        );
        assert!((resolved.dimensions.width - width).abs() < 1e-7, "{name}");
        assert!((resolved.dimensions.height - height).abs() < 1e-7, "{name}");
    }
}

#[derive(serde::Deserialize)]
struct GeometryCase {
    id: String,
    size: [u32; 2],
    part: String,
    pivot: [f32; 3],
    rotation: [f32; 3],
    from: [f32; 3],
    to: [f32; 3],
    uv: [f32; 2],
    inflate: f32,
    mirror: bool,
}

const BAKED_GEOMETRY: &str = r#"[
{"id":"armadillo_adult","size":[64,64],"part":"body","pivot":[0,3,4],"rotation":[0,0,0],"from":[-4,2,-6],"to":[4,10,6],"uv":[0,20],"inflate":0.3,"mirror":false},
{"id":"armadillo_baby","size":[64,64],"part":"body","pivot":[0,4,0.5],"rotation":[0,0,0],"from":[-2.5,2,-3],"to":[2.5,6,4],"uv":[0,0],"inflate":0.3,"mirror":false},
{"id":"camel_adult","size":[128,128],"part":"head","pivot":[0,23,-10],"rotation":[0,0,0],"from":[-3.5,22,-25],"to":[3.5,30,-6],"uv":[60,24],"inflate":0.0,"mirror":false},
{"id":"camel_baby","size":[64,64],"part":"body","pivot":[0,17,0],"rotation":[0,0,0],"from":[-4.5,13,-8],"to":[4.5,21,8],"uv":[0,14],"inflate":0.0,"mirror":false},
{"id":"donkey_adult","size":[64,64],"part":"body","pivot":[0,9.87792,5],"rotation":[0,0,0],"from":[-5,7.87792,-12],"to":[5,17.87792,10],"uv":[0,32],"inflate":0.05,"mirror":false},
{"id":"donkey_baby","size":[64,64],"part":"head_r1","pivot":[1,19,-7],"rotation":[-22.500053,0,0],"from":[-3,18.6,-15.4],"to":[3,22.6,-6.4],"uv":[0,0],"inflate":0.0,"mirror":false},
{"id":"goat_adult","size":[64,64],"part":"body","pivot":[0,0,0],"rotation":[0,0,0],"from":[-4,6,-7],"to":[5,17,9],"uv":[1,1],"inflate":0.0,"mirror":false},
{"id":"goat_baby","size":[64,64],"part":"body","pivot":[0,6.2,0],"rotation":[0,0,0],"from":[-3,3.5,-4.5],"to":[3,8.5,4.5],"uv":[0,10],"inflate":0.0,"mirror":false},
{"id":"llama_adult","size":[128,64],"part":"body","pivot":[0,19,2],"rotation":[-90.00001,0,0],"from":[-6,11,-5],"to":[6,29,5],"uv":[29,0],"inflate":0.0,"mirror":false},
{"id":"llama_baby","size":[64,64],"part":"body","pivot":[0,10,2.5],"rotation":[0,0,0],"from":[-4,7,-6],"to":[4,13,7],"uv":[0,15],"inflate":0.0,"mirror":false},
{"id":"trader_llama_adult","size":[128,64],"part":"body","pivot":[0,19,2],"rotation":[-90.00001,0,0],"from":[-6,11,-5],"to":[6,29,5],"uv":[29,0],"inflate":0.0,"mirror":false},
{"id":"trader_llama_baby","size":[64,64],"part":"body","pivot":[0,10,2.5],"rotation":[0,0,0],"from":[-4,7,-6],"to":[4,13,7],"uv":[0,15],"inflate":0.0,"mirror":false},
{"id":"mooshroom_adult","size":[64,64],"part":"body","pivot":[0,19,2],"rotation":[-90.00001,0,0],"from":[-6,11,-5],"to":[6,29,5],"uv":[18,4],"inflate":0.0,"mirror":false},
{"id":"mooshroom_baby","size":[64,64],"part":"head","pivot":[0,10.431,-5.1667],"rotation":[0,0,0],"from":[-3,9,-10],"to":[3,15,-5],"uv":[0,18],"inflate":0.0,"mirror":false},
{"id":"mule_adult","size":[64,64],"part":"body","pivot":[0,11.07872,5],"rotation":[0,0,0],"from":[-5,9.07872,-12],"to":[5,19.07872,10],"uv":[0,32],"inflate":0.05,"mirror":false},
{"id":"mule_baby","size":[64,64],"part":"body","pivot":[1,10,0],"rotation":[0,0,0],"from":[-4,7,-7],"to":[4,13,7],"uv":[0,13],"inflate":0.0,"mirror":false},
{"id":"ocelot_adult","size":[64,32],"part":"body","pivot":[0,12,-10],"rotation":[-90.00001,0,0],"from":[-2,-7,-18],"to":[2,9,-12],"uv":[20,0],"inflate":0.0,"mirror":false},
{"id":"ocelot_baby","size":[32,32],"part":"head","pivot":[0,4,-3.125],"rotation":[0,0,0],"from":[-2.5,3,-6],"to":[2.5,7,-2],"uv":[0,0],"inflate":0.0,"mirror":false},
{"id":"panda_adult","size":[64,64],"part":"body","pivot":[0,14,0],"rotation":[-90.00001,0,0],"from":[-9.5,1,-6.5],"to":[9.5,27,6.5],"uv":[0,25],"inflate":0.0,"mirror":false},
{"id":"panda_baby","size":[64,64],"part":"body","pivot":[0,5.5,2.5],"rotation":[0,0,0],"from":[-4.5,2,-3],"to":[4.5,9,8],"uv":[0,11],"inflate":0.0,"mirror":false},
{"id":"polar_bear_adult","size":[128,64],"part":"body","pivot":[-2,19.8032,12],"rotation":[-90.00001,0,0],"from":[-7,18.8032,5],"to":[7,32.8032,16],"uv":[0,19],"inflate":0.0,"mirror":false},
{"id":"polar_bear_baby","size":[64,64],"part":"body","pivot":[0,6.5,0],"rotation":[0,0,0],"from":[-4,3,-6],"to":[4,10,6],"uv":[0,9],"inflate":0.0,"mirror":false},
{"id":"sniffer_adult","size":[192,192],"part":"body","pivot":[0,19,0],"rotation":[0,0,0],"from":[-12.5,4,-20],"to":[12.5,33,20],"uv":[62,68],"inflate":0.0,"mirror":false},
{"id":"sniffer_baby","size":[128,128],"part":"body","pivot":[6,3,-9.5],"rotation":[0,0,0],"from":[-7,3,-10],"to":[7,17,10],"uv":[0,35],"inflate":0.25,"mirror":false},
{"id":"strider_adult","size":[64,128],"part":"body","pivot":[0,23,0],"rotation":[0,0,0],"from":[-8,15,-8],"to":[8,29,8],"uv":[0,0],"inflate":0.0,"mirror":false},
{"id":"strider_baby","size":[32,32],"part":"body","pivot":[0,7.25,0],"rotation":[0,0,0],"from":[-3.5,4,-4],"to":[3.5,11,4],"uv":[0,0],"inflate":0.0,"mirror":false},
{"id":"skeleton_horse_adult","size":[64,64],"part":"head_parts","pivot":[0,20,-12],"rotation":[-30.000001,0,0],"from":[-2.05,14,-14],"to":[1.95,26,-7],"uv":[0,35],"inflate":0.0,"mirror":false},
{"id":"skeleton_horse_baby","size":[64,64],"part":"head_parts","pivot":[0,14,-6],"rotation":[-35.00199,0,0],"from":[-2,12,-8],"to":[2,20,-4],"uv":[30,0],"inflate":0.0,"mirror":false},
{"id":"zombie_horse_adult","size":[64,64],"part":"body","pivot":[0,13,5],"rotation":[0,0,0],"from":[-5,11,-12],"to":[5,21,10],"uv":[0,32],"inflate":0.05,"mirror":false},
{"id":"zombie_horse_baby","size":[64,64],"part":"head_parts","pivot":[0,14,-6],"rotation":[-35.00199,0,0],"from":[-2,12,-8],"to":[2,20,-4],"uv":[30,0],"inflate":0.0,"mirror":false}
]"#;

#[test]
fn every_baked_family_keeps_the_26_2_atlas_and_representative_unwrapped_geometry() {
    let catalog = catalog();
    let cases: Vec<GeometryCase> = serde_json::from_str(BAKED_GEOMETRY).unwrap();
    assert_eq!(catalog.families().count(), cases.len());
    for case in cases {
        let family = family(&catalog, &case.id);
        assert_eq!(family.texture_size, case.size, "{}", case.id);
        let model_part = part(&family.parts, &case.part);
        close(model_part.pivot, case.pivot);
        close(model_part.rotation, case.rotation);
        assert_box(
            model_part,
            0,
            case.from,
            case.to,
            case.uv,
            case.inflate,
            case.mirror,
        );
    }
}

#[test]
fn saved_age_or_is_baby_selects_the_baby_family_for_every_entity() {
    let catalog = catalog();
    let families = [
        ("armadillo", "armadillo_adult", "armadillo_baby"),
        ("camel", "camel_adult", "camel_baby"),
        ("donkey", "donkey_adult", "donkey_baby"),
        ("goat", "goat_adult", "goat_baby"),
        ("llama", "llama_adult", "llama_baby"),
        ("mooshroom", "mooshroom_adult", "mooshroom_baby"),
        ("mule", "mule_adult", "mule_baby"),
        ("ocelot", "ocelot_adult", "ocelot_baby"),
        ("panda", "panda_adult", "panda_baby"),
        ("polar_bear", "polar_bear_adult", "polar_bear_baby"),
        ("sniffer", "sniffer_adult", "sniffer_baby"),
        ("strider", "strider_adult", "strider_baby"),
        ("trader_llama", "trader_llama_adult", "trader_llama_baby"),
        (
            "skeleton_horse",
            "skeleton_horse_adult",
            "skeleton_horse_baby",
        ),
        ("zombie_horse", "zombie_horse_adult", "zombie_horse_baby"),
    ];
    for (name, adult, baby) in families {
        for (age, expected, is_baby) in [
            (Some(-24000), baby, true),
            (Some(-1), baby, true),
            (Some(0), adult, false),
            (Some(100), adult, false),
            (None, adult, false),
        ] {
            let resolved = catalog.resolve(&entity(name, age, &[]), 4903);
            let ResolvedModel::Parts { family } = resolved.model else {
                panic!("{name} must use parts");
            };
            assert_eq!(family.id, expected, "{name} age {age:?}");
            assert_eq!(
                resolved.variant.id,
                if is_baby { "baby" } else { "default" }
            );
        }
        let resolved = catalog.resolve(&entity(name, None, &[("IsBaby", NbtValue::Byte(1))]), 4903);
        let ResolvedModel::Parts { family } = resolved.model else {
            panic!("{name} must use parts");
        };
        assert_eq!(family.id, baby, "{name} IsBaby");
    }
}

#[test]
fn mooshroom_and_llama_textures_follow_persisted_type_variant_and_equipment() {
    let catalog = catalog();

    for (age, expected_red, expected_brown) in [
        (0, "entity/cow/mooshroom_red", "entity/cow/mooshroom_brown"),
        (
            -1,
            "entity/cow/mooshroom_red_baby",
            "entity/cow/mooshroom_brown_baby",
        ),
    ] {
        for (value, expected) in [
            (None, expected_red),
            (Some("red"), expected_red),
            (Some("brown"), expected_brown),
            (Some("minecraft:brown"), expected_red),
        ] {
            let fields = value
                .map(|value| vec![("Type", NbtValue::String(value.to_string()))])
                .unwrap_or_default();
            let sample = entity("mooshroom", Some(age), &fields);
            let (parts, resolved) = resolved_parts(&catalog, &sample);
            assert_eq!(
                resolved.variant.id,
                if age < 0 { "baby" } else { "default" }
            );
            assert_eq!(
                selected_texture(&parts, &sample, 0).as_deref(),
                Some(expected)
            );
        }
    }

    let builtin = EntityCatalog::builtin().unwrap();
    let llama_cases = [
        (
            "0",
            "entity/llama/llama_creamy",
            "entity/llama/llama_creamy_baby",
        ),
        (
            "1",
            "entity/llama/llama_white",
            "entity/llama/llama_white_baby",
        ),
        (
            "2",
            "entity/llama/llama_brown",
            "entity/llama/llama_brown_baby",
        ),
        (
            "3",
            "entity/llama/llama_gray",
            "entity/llama/llama_gray_baby",
        ),
    ];
    for name in ["llama", "trader_llama"] {
        for age in [0, -1] {
            for (variant, adult, baby) in llama_cases {
                let sample = entity(
                    name,
                    Some(age),
                    &[("Variant", NbtValue::Int(variant.parse().unwrap()))],
                );
                let (parts, resolved) = resolved_parts(builtin, &sample);
                assert_eq!(
                    selected_texture(&parts, &sample, 0).as_deref(),
                    Some(if age < 0 { baby } else { adult })
                );
                if name == "trader_llama" {
                    assert_eq!(parts.textures.len(), 2);
                    assert_eq!(
                        selected_texture(&parts, &sample, 1).as_deref(),
                        Some(if age < 0 {
                            "entity/equipment/llama_body/trader_llama_baby"
                        } else {
                            "entity/equipment/llama_body/trader_llama"
                        })
                    );
                } else {
                    assert_eq!(parts.textures.len(), 1);
                }
                assert!(!resolved.variant.reviewed);
            }
        }
        let unknown = entity(
            name,
            Some(0),
            &[("Variant", NbtValue::String("minecraft:unknown".to_string()))],
        );
        let (parts, _) = resolved_parts(builtin, &unknown);
        assert_eq!(
            selected_texture(&parts, &unknown, 0).as_deref(),
            Some("entity/llama/llama_creamy")
        );
    }

    let carpet_cases = [
        ("minecraft:red_carpet", "entity/equipment/llama_body/red"),
        (
            "minecraft:light_blue_carpet",
            "entity/equipment/llama_body/light_blue",
        ),
        (
            "minecraft:black_carpet",
            "entity/equipment/llama_body/black",
        ),
    ];
    for (item, expected) in carpet_cases {
        let sample = entity("llama", Some(0), &[("equipment", equipment_body(item))]);
        let (parts, resolved) = resolved_parts(builtin, &sample);
        assert_eq!(
            selected_texture(&parts, &sample, 1).as_deref(),
            Some(expected)
        );
        let ResolvedModel::Parts { family } = &resolved.model else {
            panic!("llama must use a part model");
        };
        let body = part(&family.parts, "body");
        assert!(body.boxes.iter().any(|cube| cube.texture == 1));
        assert!(resolved.pose.scale > 0.0);
    }

    let none = entity("llama", Some(0), &[]);
    let (_, resolved) = resolved_parts(builtin, &none);
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("llama must use a part model");
    };
    let body = part(&family.parts, "body");
    assert!(body.boxes.iter().all(|cube| cube.texture == 0));

    let trader = entity("trader_llama", Some(0), &[]);
    let (parts, resolved) = resolved_parts(builtin, &trader);
    assert_eq!(
        selected_texture(&parts, &trader, 1).as_deref(),
        Some("entity/equipment/llama_body/trader_llama")
    );
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("trader llama must use a part model");
    };
    let body = part(&family.parts, "body");
    let decor = body
        .boxes
        .iter()
        .find(|cube| cube.texture == 1)
        .expect("trader decor box");
    assert!(decor.visible_when.is_none());
}

#[test]
fn llama_and_chested_horse_visibility_uses_persisted_chested_horse_and_age() {
    let catalog = catalog();
    let model = family(&catalog, "llama_adult");
    let right_chest = part(&model.parts, "right_chest");
    let predicate = right_chest.visible_when.as_ref().expect("chest visibility");
    let chested = entity("llama", Some(0), &[("ChestedHorse", NbtValue::Byte(1))]);
    let bare = entity("llama", Some(0), &[]);
    assert!(predicate.evaluate(&chested));
    assert!(!predicate.evaluate(&bare));

    let baby_model = family(&catalog, "llama_baby");
    let baby_chest = part(&baby_model.parts, "right_chest");
    let baby_predicate = baby_chest.visible_when.as_ref().unwrap();
    assert!(!baby_predicate.evaluate(&entity(
        "llama",
        Some(-1),
        &[("ChestedHorse", NbtValue::Byte(1))],
    )));

    for id in ["donkey_adult", "mule_adult"] {
        let family = family(&catalog, id);
        let chest = part(&family.parts, "right_chest");
        assert!(chest.visible_when.as_ref().unwrap().evaluate(&chested));
    }
}

#[test]
fn panda_genes_follow_vanilla_recessive_rule_for_all_textures_and_babies() {
    let catalog = catalog();
    let cases = [
        ("normal", "normal", "panda"),
        ("lazy", "normal", "panda_lazy"),
        ("worried", "normal", "panda_worried"),
        ("playful", "normal", "panda_playful"),
        ("aggressive", "normal", "panda_aggressive"),
        ("brown", "normal", ""),
        ("brown", "brown", "panda_brown"),
        ("normal", "brown", ""),
        ("weak", "weak", "panda_weak"),
        ("weak", "normal", ""),
        ("normal", "weak", ""),
        ("lazy", "brown", "panda_lazy"),
        ("brown", "weak", ""),
        ("weak", "brown", ""),
    ];
    let baby_names = [
        ("panda", "panda_baby"),
        ("panda_lazy", "lazy_panda_baby"),
        ("panda_worried", "worried_panda_baby"),
        ("panda_playful", "playful_panda_baby"),
        ("panda_aggressive", "aggressive_panda_baby"),
        ("panda_brown", "brown_panda_baby"),
        ("panda_weak", "weak_panda_baby"),
    ];
    for (main, hidden, stem) in cases {
        let expected_adult = if stem.is_empty() { "panda" } else { stem };
        let expected_baby = baby_names
            .iter()
            .find(|(adult, _)| *adult == expected_adult)
            .map(|(_, baby)| *baby)
            .unwrap();
        for (age, prefix, expected) in [
            (0, "entity/panda/", expected_adult),
            (-1, "entity/panda/", expected_baby),
        ] {
            let sample = entity(
                "panda",
                Some(age),
                &[
                    ("MainGene", NbtValue::String(main.to_string())),
                    ("HiddenGene", NbtValue::String(hidden.to_string())),
                ],
            );
            let (parts, resolved) = resolved_parts(&catalog, &sample);
            assert_eq!(
                selected_texture(&parts, &sample, 0).as_deref(),
                Some(format!("{prefix}{expected}").as_str()),
                "{main}/{hidden} age {age}"
            );
            assert_eq!(
                resolved.variant.id,
                if age < 0 {
                    if main == "brown" && hidden == "brown" {
                        "baby_brown"
                    } else if main == "weak" && hidden == "weak" {
                        "baby_weak"
                    } else {
                        "baby"
                    }
                } else if main == "brown" && hidden == "brown" {
                    "brown"
                } else if main == "weak" && hidden == "weak" {
                    "weak"
                } else {
                    "default"
                }
            );
            assert!(!resolved.variant.reviewed);
        }
    }

    for sample in [
        entity("panda", Some(0), &[]),
        entity(
            "panda",
            Some(0),
            &[("MainGene", NbtValue::String("unknown".to_string()))],
        ),
    ] {
        let (parts, _) = resolved_parts(&catalog, &sample);
        assert_eq!(
            selected_texture(&parts, &sample, 0).as_deref(),
            Some("entity/panda/panda")
        );
    }
}

#[test]
fn goat_horns_use_saved_flags_while_screaming_keeps_the_same_geometry_and_texture() {
    let catalog = catalog();
    for (age, expected_family, expected_texture) in [
        (0, "goat_adult", "entity/goat/goat"),
        (-1, "goat_baby", "entity/goat/goat_baby"),
    ] {
        for (left, right) in [
            (None, None),
            (Some(false), Some(false)),
            (Some(true), Some(false)),
            (Some(false), Some(true)),
        ] {
            let mut fields = Vec::new();
            if let Some(left) = left {
                fields.push(("HasLeftHorn", NbtValue::Byte(if left { 1 } else { 0 })));
            }
            if let Some(right) = right {
                fields.push(("HasRightHorn", NbtValue::Byte(if right { 1 } else { 0 })));
            }
            fields.push(("IsScreamingGoat", NbtValue::Byte(1)));
            let sample = entity("goat", Some(age), &fields);
            let (parts, resolved) = resolved_parts(&catalog, &sample);
            assert_eq!(
                selected_texture(&parts, &sample, 0).as_deref(),
                Some(expected_texture)
            );
            let ResolvedModel::Parts { family } = resolved.model else {
                panic!("goat parts")
            };
            assert_eq!(family.id, expected_family);

            let model = self::family(&catalog, expected_family);
            for (name, visible) in [
                ("left_horn", left.unwrap_or(true)),
                ("right_horn", right.unwrap_or(true)),
            ] {
                let predicate = part(&model.parts, name)
                    .visible_when
                    .as_ref()
                    .expect("horn visibility");
                assert_eq!(
                    predicate.evaluate(&sample),
                    visible,
                    "{name} {left:?}/{right:?}"
                );
            }
        }
    }
}

#[test]
fn every_family_keeps_finite_uv_planes_texture_slots_and_unique_parts() {
    let catalog = catalog();
    let mut zero_thickness = 0;
    for family in catalog.families() {
        assert!(!family.reviewed, "{}", family.id);
        assert_eq!(family.source_version, "26.2", "{}", family.id);
        assert!(family.texture_size.iter().all(|value| *value > 0));
        if let Some(head) = &family.pose.head_part {
            assert!(
                family.all_part_names().contains(&head.as_str()),
                "{} head {head}",
                family.id
            );
        }
        fn walk(family: &ModelFamily, part: &ModelPart) {
            for cube in &part.boxes {
                assert!(cube.from.iter().all(|value| value.is_finite()));
                assert!(cube.to.iter().all(|value| value.is_finite()));
                assert!(cube.uv.iter().all(|value| value.is_finite()));
                let dimensions =
                    std::array::from_fn::<f32, 3, _>(|axis| cube.to[axis] - cube.from[axis]);
                assert!(dimensions.iter().all(|value| *value >= 0.0));
                assert!(
                    dimensions.iter().filter(|value| **value == 0.0).count() <= 1,
                    "{} {} has invalid zero dimensions {dimensions:?}",
                    family.id,
                    part.name
                );
                assert!(
                    cube.uv[0] >= 0.0
                        && cube.uv[1] >= 0.0
                        && cube.uv[0] < family.texture_size[0] as f32
                        && cube.uv[1] < family.texture_size[1] as f32,
                    "{} {} UV {:?}",
                    family.id,
                    part.name,
                    cube.uv
                );
            }
            for child in &part.children {
                walk(family, child);
            }
        }
        for part in &family.parts {
            walk(family, part);
        }
        fn max_texture(part: &ModelPart) -> usize {
            part.boxes
                .iter()
                .map(|cube| cube.texture)
                .chain(part.children.iter().map(max_texture))
                .max()
                .unwrap_or(0)
        }
        let max_texture = family.parts.iter().map(max_texture).max().unwrap_or(0);
        assert!(
            max_texture < 2,
            "{} uses unsupported texture slot {max_texture}",
            family.id
        );
        if family.id.starts_with("llama") || family.id.starts_with("trader_llama") {
            assert_eq!(max_texture, 0, "{} baked coat slot", family.id);
        }

        fn count_planes(part: &ModelPart) -> usize {
            let own = part
                .boxes
                .iter()
                .filter(|cube| {
                    std::array::from_fn::<f32, 3, _>(|axis| cube.to[axis] - cube.from[axis])
                        .contains(&0.0)
                })
                .count();
            own + part.children.iter().map(count_planes).sum::<usize>()
        }
        zero_thickness += family.parts.iter().map(count_planes).sum::<usize>();
    }
    assert!(
        zero_thickness >= 10,
        "zero-thickness faces must be preserved"
    );
}

#[test]
fn llama_decor_boxes_use_a_second_texture_slot_without_resizing_base_uvs() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (id, age, version, atlas, inflate) in [
        ("llama", 0, 4903, [128, 64], 0.5),
        ("trader_llama", 0, 4903, [128, 64], 0.5),
        ("trader_llama", -1, 4903, [64, 64], 0.2),
        ("llama", -1, 4671, [128, 64], 0.5),
        ("trader_llama", -1, 4671, [128, 64], 0.5),
    ] {
        let sample = entity(
            id,
            Some(age),
            &[("equipment", equipment_body("minecraft:red_carpet"))],
        );
        let resolved = catalog.resolve(&sample, version);
        let ResolvedModel::Parts { family } = &resolved.model else {
            panic!("llama must use a part model");
        };
        assert_eq!(family.texture_size, atlas);
        let body = part(&family.parts, "body");
        assert_eq!(body.boxes.len(), 2, "{id}");
        assert_eq!(body.boxes[0].texture, 0);
        assert_eq!(body.boxes[1].texture, 1);
        close(body.boxes[0].from, body.boxes[1].from);
        close(body.boxes[0].to, body.boxes[1].to);
        close2(body.boxes[0].uv, body.boxes[1].uv);
        assert!((body.boxes[1].inflate - inflate).abs() < 1e-6);
        if version == 4671 {
            close(body.scale, [0.625, 0.45454544, 0.45454544]);
            close(
                std::array::from_fn(|axis| body.boxes[0].to[axis] - body.boxes[0].from[axis]),
                [12.0, 18.0, 10.0],
            );
        }
    }
    let sample = entity("llama", Some(-1), &[]);
    let resolved = catalog.resolve(&sample, 4903);
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("llama must use a part model");
    };
    let body = part(&family.parts, "body");
    assert_eq!(body.boxes.len(), 1);
    assert!(body.boxes.iter().all(|cube| cube.texture == 0));
}

#[test]
fn skeleton_and_zombie_horses_share_identical_baked_geometry() {
    let catalog = catalog();
    for (skeleton, zombie) in [
        ("skeleton_horse_adult", "zombie_horse_adult"),
        ("skeleton_horse_baby", "zombie_horse_baby"),
    ] {
        let left = family(&catalog, skeleton);
        let right = family(&catalog, zombie);
        assert_eq!(left.parts, right.parts);
        assert_eq!(left.texture_size, right.texture_size);
        assert_eq!(left.pose, right.pose);
    }
}

#[test]
fn strider_does_not_claim_the_environmental_cold_texture_as_saved_state() {
    let catalog = catalog();
    for (age, expected) in [
        (0, "entity/strider/strider"),
        (-1, "entity/strider/strider_baby"),
    ] {
        let sample = entity("strider", Some(age), &[]);
        let (parts, _) = resolved_parts(&catalog, &sample);
        assert_eq!(
            selected_texture(&parts, &sample, 0).as_deref(),
            Some(expected)
        );
        assert_eq!(parts.textures.len(), 1);
        assert!(parts.texture_selectors.is_empty());
        assert!(parts.tint.is_none());
        assert!(parts.texture_tints.is_empty());
    }
}
