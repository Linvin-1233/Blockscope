use blockscope_entity::{
    EntityCatalog, ModelBox, ModelFamily, ModelPart, ResolvedEntity, ResolvedModel, VariantModel,
};
use blockscope_mesh::RenderLayer;
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

const MODEL_FILES: &[&str] = &[
    include_str!("../data/models/animal/historical_camel.json"),
    include_str!("../data/models/animal/new26_camel_husk.json"),
    include_str!("../data/models/animal/new26_copper_golem.json"),
    include_str!("../data/models/animal/new26_happy_ghast.json"),
    include_str!("../data/models/animal/new26_happy_ghast_baby.json"),
    include_str!("../data/models/animal/new26_nautilus.json"),
    include_str!("../data/models/monster/new26_zombie_nautilus.json"),
    include_str!("../data/models/monster/new26_zombie_nautilus_coral.json"),
    include_str!("../data/models/monster/new26_sulfur_cube.json"),
];

fn catalog() -> EntityCatalog {
    EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[include_str!("../data/entities/new26.json")],
        MODEL_FILES,
    )
    .unwrap()
}

fn family<'a>(catalog: &'a EntityCatalog, id: &str) -> &'a ModelFamily {
    catalog
        .families()
        .find(|family| family.id == id)
        .unwrap_or_else(|| panic!("missing family {id}"))
}

fn part<'a>(parts: &'a [ModelPart], name: &str) -> &'a ModelPart {
    fn find<'a>(parts: &'a [ModelPart], name: &str) -> Option<&'a ModelPart> {
        for part in parts {
            if part.name == name {
                return Some(part);
            }
            if let Some(found) = find(&part.children, name) {
                return Some(found);
            }
        }
        None
    }
    find(parts, name).unwrap_or_else(|| panic!("missing part {name}"))
}

fn close(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 1.0e-4,
        "expected {expected}, got {actual}"
    );
}

fn close3(actual: [f32; 3], expected: [f32; 3]) {
    for axis in 0..3 {
        close(actual[axis], expected[axis]);
    }
}

fn box_bounds(model_box: &ModelBox) -> ([f32; 3], [f32; 3]) {
    (model_box.from, model_box.to)
}

fn equipment(slot: &str, item: &str) -> NbtCompound {
    let mut stack = NbtCompound::default();
    stack.insert("id".to_string(), NbtValue::String(item.to_string()));
    let mut equipment = NbtCompound::default();
    equipment.insert(slot.to_string(), NbtValue::Compound(stack));
    let mut data = NbtCompound::default();
    data.insert("equipment".to_string(), NbtValue::Compound(equipment));
    data
}

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn resolve(
    catalog: &EntityCatalog,
    id: &str,
    data_version: i32,
    data: NbtCompound,
) -> ResolvedEntity {
    catalog.resolve(&entity(id, data), data_version)
}

fn parts_variant(resolved: &ResolvedEntity) -> &blockscope_entity::PartsVariant {
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts variant required");
    };
    parts
}

#[test]
fn new26_models_resolve_only_after_their_historical_release() {
    let catalog = catalog();
    for (id, absent, released) in [
        ("camel_husk", 4556, &[4671][..]),
        ("copper_golem", 4440, &[4554, 4556, 4671]),
        ("happy_ghast", 4325, &[4435, 4438, 4440, 4554, 4556, 4671]),
        ("nautilus", 4556, &[4671]),
        ("zombie_nautilus", 4556, &[4671]),
    ] {
        assert!(resolve(&catalog, id, absent, NbtCompound::default()).version_fallback);
        for &version in released {
            let resolved = resolve(&catalog, id, version, NbtCompound::default());
            assert!(!resolved.version_fallback, "{id} at {version}");
            assert!(matches!(resolved.model, ResolvedModel::Parts { .. }));
        }
    }
}

#[test]
fn happy_ghast_requires_a_real_harness_for_the_equipped_model() {
    let catalog = catalog();
    for item in ["minecraft:air", "minecraft:iron_horse_armor"] {
        let resolved = resolve(&catalog, "happy_ghast", 4435, equipment("body", item));
        assert_eq!(resolved.variant.id, "default", "{item}");
    }
    let resolved = resolve(
        &catalog,
        "happy_ghast",
        4435,
        equipment("body", "minecraft:red_harness"),
    );
    assert_eq!(resolved.variant.id, "harnessed");
}

#[test]
fn equipped_happy_ghast_raises_unridden_goggles() {
    let catalog = catalog();
    let ghast = entity("happy_ghast", equipment("body", "minecraft:blue_harness"));
    let resolved = catalog.resolve(&ghast, 4435);
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("parts required");
    };
    let goggles = part(&family.parts, "goggles");
    close(goggles.pivot[1], -9.0);
    close(goggles.rotation[0], 0.7854_f32.to_degrees());

    let mut ridden = ghast.clone();
    ridden.data.insert(
        "Passengers".into(),
        NbtValue::List(NbtList {
            element_type: NbtTagType::Compound,
            values: vec![NbtValue::Compound(NbtCompound::default())],
        }),
    );
    assert!(!goggles.visible_when.as_ref().unwrap().evaluate(&ridden));
    let lowered = part(&family.parts, "goggles_lowered");
    assert!(lowered.visible_when.as_ref().unwrap().evaluate(&ridden));
    close(lowered.pivot[1], -14.0);
    close(lowered.rotation[0], 0.0);
}

#[test]
fn happy_ghast_baby_uses_the_baked_double_harness_transform() {
    let catalog = catalog();
    let mut data = equipment("body", "minecraft:blue_harness");
    data.insert("Age".into(), NbtValue::Int(-24000));
    let resolved = resolve(&catalog, "happy_ghast", 4435, data);
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("parts required");
    };
    let harness_root = part(&family.parts, "baby_harness_root");
    close(harness_root.scale[0] * resolved.pose.scale, 0.225625);
    close(
        family.translation[1] + harness_root.pivot[1] * resolved.pose.scale / 16.0,
        1.501 - 18.597391 / 16.0,
    );
    close3(part(&family.parts, "body").scale, [0.9375; 3]);
}

#[test]
fn new26_ids_use_exact_versions_dimensions_and_unreviewed_provenance() {
    let catalog = catalog();
    let expected = [
        ("camel_husk", 4786, 1.7, 2.375, "animal"),
        ("copper_golem", 4786, 0.49, 0.98, "misc"),
        ("happy_ghast", 4435, 4.0, 4.0, "animal"),
        ("nautilus", 4671, 0.875, 0.95, "animal"),
        ("sulfur_cube", 4786, 0.49, 0.49, "monster"),
        ("zombie_nautilus", 4671, 0.875, 0.95, "monster"),
    ];
    for (id, first, width, height, category) in expected {
        for data_version in [4903, 5023] {
            let resolved = resolve(&catalog, id, data_version, NbtCompound::default());
            assert!(resolved.known, "{id} at {data_version}");
            assert_eq!(resolved.entity_type.versions.min, first, "{id}");
            assert_eq!(resolved.entity_type.versions.max, Some(5023), "{id}");
            assert_eq!(resolved.entity_type.category.as_str(), category, "{id}");
            close(resolved.dimensions.width, width);
            close(resolved.dimensions.height, height);
            assert_eq!(resolved.variant.source_version, "26.2", "{id}");
            assert!(!resolved.variant.reviewed, "{id}");
            let ResolvedModel::Parts { family } = &resolved.model else {
                panic!("{id} must use parts");
            };
            assert_eq!(family.source_version, "26.2", "{id}");
            assert!(!family.reviewed, "{id}");
        }
    }
}

#[test]
fn camel_husk_keeps_baked_adult_geometry_and_saved_saddle_layer() {
    let catalog = catalog();
    let family = family(&catalog, "camel_husk");
    assert_eq!(family.texture_size, [128, 128]);
    assert_eq!(family.translation, [0.0; 3]);

    let body = part(&family.parts, "body");
    assert_eq!(body.pivot, [0.0, 20.0, 9.5]);
    assert_eq!(
        box_bounds(&body.boxes[0]),
        ([-7.5, 20.0, -14.0], [7.5, 32.0, 13.0])
    );
    assert_eq!(body.boxes[0].uv, [0.0, 25.0]);

    let head = part(&family.parts, "head");
    assert_eq!(head.pivot, [0.0, 23.0, -10.0]);
    assert_eq!(
        box_bounds(&head.boxes[0]),
        ([-3.5, 22.0, -25.0], [3.5, 30.0, -6.0])
    );
    assert_eq!(head.boxes.len(), 3);

    let saddle = part(&family.parts, "saddle");
    assert_eq!(saddle.boxes.len(), 3);
    assert_eq!(saddle.boxes[0].texture, 1);
    assert_eq!(saddle.boxes[0].uv, [74.0, 64.0]);
    assert_eq!(saddle.boxes[0].inflate, 0.05);
    assert!(saddle.visible_when.is_some());

    let saddle_variant = resolve(
        &catalog,
        "camel_husk",
        4903,
        equipment("saddle", "minecraft:saddle"),
    );
    let parts = parts_variant(&saddle_variant);
    assert_eq!(
        parts.textures,
        vec![
            "entity/camel/camel_husk".to_string(),
            "entity/equipment/camel_husk_saddle/saddle".to_string()
        ]
    );
}

// CamelHusk.canBeABaby() returns false, so Age must not create a second family.
#[test]
fn camel_husk_has_no_saved_baby_variant() {
    let catalog = catalog();
    let mut data = NbtCompound::default();
    data.insert("Age".to_string(), NbtValue::Int(-24000));
    let resolved = resolve(&catalog, "camel_husk", 4903, data);
    let ResolvedModel::Parts { family } = resolved.model else {
        panic!("parts required");
    };
    assert_eq!(family.id, "camel_husk");
}

#[test]
fn camel_husk_1_21_11_uses_the_baby_scale_from_saved_age() {
    let catalog = catalog();
    let mut baby = equipment("saddle", "minecraft:saddle");
    baby.insert("Age".into(), NbtValue::Int(-24000));
    let historical = resolve(&catalog, "camel_husk", 4671, baby.clone());
    let ResolvedModel::Parts { family } = historical.model else {
        panic!("parts required");
    };
    let root = part(&family.parts, "__jar_root__");
    close(root.scale[0] * historical.pose.scale, 0.45);
    close(root.pivot[1], 10.7912);
    close(resolve(&catalog, "camel_husk", 4786, baby).pose.scale, 1.0);
}

#[test]
fn camel_husk_restores_its_saved_sitting_pose() {
    let catalog = catalog();
    let mut sitting = equipment("saddle", "minecraft:saddle");
    sitting.insert("LastPoseTick".into(), NbtValue::Long(-300));
    for version in [4671, 4786] {
        let resolved = resolve(&catalog, "camel_husk", version, sitting.clone());
        let ResolvedModel::Parts { family } = &resolved.model else {
            panic!("parts required");
        };
        close(part(&family.parts, "body").pivot[1], 0.1);
        close(part(&family.parts, "right_front_leg").rotation[0], 90.0);
        assert_eq!(
            parts_variant(&resolved).textures[1],
            "entity/equipment/camel_husk_saddle/saddle"
        );
    }
}

#[test]
fn camel_husk_only_has_reins_when_ridden() {
    let catalog = catalog();
    let mut camel = entity("camel_husk", equipment("saddle", "minecraft:saddle"));
    let model = family(&catalog, "camel_husk");
    let saddle = part(&model.parts, "saddle").visible_when.as_ref().unwrap();
    let reins = part(&model.parts, "saddle_reins")
        .visible_when
        .as_ref()
        .unwrap();
    assert!(saddle.evaluate(&camel));
    assert!(!reins.evaluate(&camel));
    camel.data.insert(
        "Passengers".into(),
        NbtValue::List(NbtList {
            element_type: NbtTagType::Compound,
            values: vec![NbtValue::Compound(NbtCompound::default())],
        }),
    );
    assert!(reins.evaluate(&camel));
    let wrong_saddle = entity("camel_husk", equipment("saddle", "minecraft:air"));
    assert!(!saddle.evaluate(&wrong_saddle));
}

#[test]
fn copper_golem_uses_oxidation_prefixes_in_1_21() {
    let catalog = catalog();
    let mut data = NbtCompound::default();
    data.insert("weather_state".into(), NbtValue::String("exposed".into()));
    for version in [4554, 4556, 4671] {
        let resolved = resolve(&catalog, "copper_golem", version, data.clone());
        assert_eq!(
            parts_variant(&resolved).textures,
            [
                "entity/copper_golem/exposed_copper_golem",
                "entity/copper_golem/exposed_copper_golem_eyes"
            ]
        );
    }
    let resolved = resolve(&catalog, "copper_golem", 4786, data);
    assert_eq!(
        parts_variant(&resolved).textures,
        [
            "entity/copper_golem/copper_golem_exposed",
            "entity/copper_golem/copper_golem_eyes_exposed"
        ]
    );
}

#[test]
fn copper_golem_oxidation_and_eye_overlay_are_exact() {
    let catalog = catalog();
    let family = family(&catalog, "copper_golem");
    assert_eq!(family.texture_size, [64, 64]);
    let body = part(&family.parts, "body");
    assert_eq!(body.pivot, [0.0, 5.0, 0.0]);
    assert_eq!(
        box_bounds(&body.boxes[0]),
        ([-4.0, 5.0, -3.0], [4.0, 11.0, 3.0])
    );

    let head = part(&family.parts, "head");
    assert_eq!(head.pivot, [0.0, 11.0, 0.0]);
    assert_eq!(
        box_bounds(&head.boxes[0]),
        ([-4.0, 11.0, -5.0], [4.0, 16.0, 5.0])
    );
    assert_eq!(head.boxes[0].inflate, 0.015);
    assert_eq!(head.boxes[0].uv, [0.0, 0.0]);

    let eye = head
        .boxes
        .iter()
        .find(|model_box| model_box.texture == 1)
        .expect("copper golem eye overlay");
    assert_eq!(eye.from, head.boxes[0].from);
    assert_eq!(eye.to, head.boxes[0].to);
    assert_eq!(eye.uv, head.boxes[0].uv);
    assert_eq!(eye.layer, Some(RenderLayer::Translucent));

    for (state, texture, eyes) in [
        (
            "unaffected",
            "entity/copper_golem/copper_golem",
            "entity/copper_golem/copper_golem_eyes",
        ),
        (
            "exposed",
            "entity/copper_golem/copper_golem_exposed",
            "entity/copper_golem/copper_golem_eyes_exposed",
        ),
        (
            "weathered",
            "entity/copper_golem/copper_golem_weathered",
            "entity/copper_golem/copper_golem_eyes_weathered",
        ),
        (
            "oxidized",
            "entity/copper_golem/copper_golem_oxidized",
            "entity/copper_golem/copper_golem_eyes_oxidized",
        ),
    ] {
        let mut data = NbtCompound::default();
        data.insert(
            "weather_state".to_string(),
            NbtValue::String(state.to_string()),
        );
        let resolved = resolve(&catalog, "copper_golem", 4903, data);
        assert_eq!(resolved.variant.id, state);
        assert_eq!(
            parts_variant(&resolved).textures,
            vec![texture.to_string(), eyes.to_string()],
            "{state}"
        );
    }
}

#[test]
fn happy_ghast_babies_and_adult_harness_layer_are_exact() {
    let catalog = catalog();
    let adult = family(&catalog, "happy_ghast");
    assert_eq!(adult.texture_size, [64, 64]);
    close(adult.translation[1], 1.501 + 72.048004 / 16.0);
    let adult_variant = resolve(&catalog, "happy_ghast", 4903, NbtCompound::default());
    let adult_parts = parts_variant(&adult_variant);
    close(adult_parts.scale, 4.0);

    let body = part(&adult.parts, "body");
    assert_eq!(body.pivot, [0.0, -16.0, 0.0]);
    assert_eq!(
        box_bounds(&body.boxes[0]),
        ([-8.0, -24.0, -8.0], [8.0, -8.0, 8.0])
    );
    let tentacle = part(&adult.parts, "tentacle0");
    assert_eq!(tentacle.pivot, [-3.75, -23.0, -5.0]);
    assert_eq!(
        box_bounds(&tentacle.boxes[0]),
        ([-4.75, -28.0, -6.0], [-2.75, -23.0, -4.0])
    );

    let mut baby_data = NbtCompound::default();
    baby_data.insert("Age".to_string(), NbtValue::Int(-24000));
    let baby = resolve(&catalog, "happy_ghast", 4903, baby_data);
    let ResolvedModel::Parts {
        family: baby_family,
    } = &baby.model
    else {
        panic!("parts required");
    };
    assert_eq!(baby_family.id, "happy_ghast_baby");
    close(baby_family.translation[1], 1.501 - 1.2008 / 16.0);
    close(parts_variant(&baby).scale, 0.95);
    let baby_body = part(&baby_family.parts, "body");
    assert_eq!(baby_body.pivot, [0.0, -16.0, 0.0]);
    assert_eq!(
        box_bounds(&baby_body.boxes[0]),
        ([-8.0, -24.0, -8.0], [8.0, -8.0, 8.0])
    );

    let harnessed = resolve(
        &catalog,
        "happy_ghast",
        4903,
        equipment("body", "minecraft:blue_harness"),
    );
    let ResolvedModel::Parts {
        family: harnessed_family,
    } = &harnessed.model
    else {
        panic!("parts required");
    };
    assert_eq!(harnessed_family.id, "happy_ghast_harnessed");
    let harnessed_body = part(&harnessed_family.parts, "body");
    close3(harnessed_body.scale, [0.9375; 3]);
    let harness = part(&harnessed_family.parts, "harness");
    assert_eq!(
        box_bounds(&harness.boxes[0]),
        ([-8.0, -24.0, -8.0], [8.0, -8.0, 8.0])
    );
    assert_eq!(harness.boxes[0].texture, 1);
    let goggles = part(&harnessed_family.parts, "goggles");
    assert_eq!(goggles.boxes[0].inflate, 0.15);
    let parts = parts_variant(&harnessed);
    let selector = &parts.texture_selectors[0];
    assert_eq!(selector.slot, 1);
    assert_eq!(
        selector.cases.get("blue_harness"),
        Some(&"entity/equipment/happy_ghast_body/blue_harness".to_string())
    );
    assert_eq!(selector.cases.len(), 16);
}

#[test]
fn nautilus_families_preserve_baby_and_zombie_coral_geometry() {
    let catalog = catalog();
    let nautilus = family(&catalog, "nautilus");
    assert_eq!(nautilus.texture_size, [128, 128]);
    let shell = part(&nautilus.parts, "shell");
    assert_eq!(shell.pivot, [0.0, 8.01, -1.0]);
    let (from, to) = box_bounds(&shell.boxes[0]);
    close3(from, [-7.0, 8.01, -8.0]);
    close3(to, [7.0, 18.01, 8.0]);
    assert_eq!(shell.boxes[0].uv, [0.0, 0.0]);
    assert_eq!(shell.boxes[1].to[2] - shell.boxes[1].from[2], 20.0);

    let mouth = part(&nautilus.parts, "lower_mouth");
    assert_eq!(mouth.boxes[0].inflate, -0.001);

    let armor = part(&nautilus.parts, "armor_shell");
    assert_eq!(armor.boxes.len(), 3);
    assert_eq!(armor.boxes[0].inflate, 0.01);
    assert_eq!(armor.boxes[0].texture, 2);
    let saddle = part(&nautilus.parts, "saddle_shell");
    assert_eq!(saddle.boxes[0].inflate, 0.2);
    assert_eq!(saddle.boxes[0].texture, 1);

    let mut baby_data = NbtCompound::default();
    baby_data.insert("Age".to_string(), NbtValue::Int(-24000));
    let baby = resolve(&catalog, "nautilus", 4903, baby_data);
    let ResolvedModel::Parts {
        family: baby_family,
    } = &baby.model
    else {
        panic!("parts required");
    };
    assert_eq!(baby_family.id, "nautilus_baby");
    assert_eq!(baby_family.texture_size, [64, 64]);
    assert_eq!(part(&baby_family.parts, "shell").pivot, [2.5, 4.0, -2.5]);

    let mut warm_data = NbtCompound::default();
    warm_data.insert(
        "variant".to_string(),
        NbtValue::String("minecraft:warm".to_string()),
    );
    let warm = resolve(&catalog, "zombie_nautilus", 4903, warm_data);
    let ResolvedModel::Parts {
        family: warm_family,
    } = &warm.model
    else {
        panic!("parts required");
    };
    assert_eq!(warm_family.id, "zombie_nautilus_coral");
    assert_eq!(warm_family.translation, [0.0, 0.0, 0.0]);
    assert!(
        part(&warm_family.parts, "yellow_coral_second").boxes[0].from[2]
            == part(&warm_family.parts, "yellow_coral_second").boxes[0].to[2]
    );
    close(
        part(&warm_family.parts, "yellow_coral_second").rotation[1],
        (-0.7854_f32).to_degrees(),
    );
    assert_eq!(warm_family.texture_size, [128, 128]);
}

#[test]
fn sulfur_cube_preserves_size_shell_and_baby_states() {
    let catalog = catalog();
    let adult = family(&catalog, "sulfur_cube");
    assert_eq!(adult.texture_size, [128, 128]);
    let cube = part(&adult.parts, "cube");
    assert_eq!(
        box_bounds(&cube.boxes[0]),
        ([-9.0, 0.0, -9.0], [9.0, 18.0, 9.0])
    );
    assert_eq!(cube.boxes[0].uv, [0.0, 0.0]);
    let inner = part(&adult.parts, "inner_cube");
    assert_eq!(
        box_bounds(&inner.boxes[0]),
        ([-8.0, 1.0, -8.0], [8.0, 17.0, 8.0])
    );
    assert_eq!(inner.boxes[0].texture, 1);
    assert_eq!(inner.boxes[0].layer, Some(RenderLayer::Translucent));
    assert!(inner.visible_when.is_some());

    let mut size_one = NbtCompound::default();
    size_one.insert("Size".to_string(), NbtValue::Int(0));
    let small_adult = resolve(&catalog, "sulfur_cube", 4903, size_one);
    close(small_adult.pose.scale, 0.4995);

    let mut size_two = NbtCompound::default();
    size_two.insert("Size".to_string(), NbtValue::Int(1));
    let large_adult = resolve(&catalog, "sulfur_cube", 4903, size_two);
    close(large_adult.pose.scale, 0.999);

    let mut baby_data = NbtCompound::default();
    baby_data.insert("Age".to_string(), NbtValue::Int(-24000));
    let baby = resolve(&catalog, "sulfur_cube", 4903, baby_data);
    let ResolvedModel::Parts {
        family: baby_family,
    } = &baby.model
    else {
        panic!("parts required");
    };
    assert_eq!(baby_family.id, "sulfur_cube_small");
    close(baby.pose.scale, 0.999);
    let baby_cube = part(&baby_family.parts, "cube");
    assert_eq!(
        box_bounds(&baby_cube.boxes[0]),
        ([-5.0, 0.0, -5.0], [5.0, 10.0, 5.0])
    );
    assert_eq!(part(&baby_family.parts, "inner_cube").boxes[0].texture, 1);
    assert_eq!(baby_family.texture_size, [64, 64]);
}
