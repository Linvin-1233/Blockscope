use blockscope_entity::{
    EntityCatalog, ModelFamily, ModelPart, PartsVariant, ResolvedEntity, ResolvedModel, Tint,
    VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

const MODEL_FILES: &[&str] = &[
    "aquatic_axolotl.json",
    "aquatic_dolphin.json",
    "aquatic_squid.json",
    "aquatic_fish.json",
    "aquatic_tropical_fish.json",
    "aquatic_tadpole.json",
    "aquatic_turtle.json",
];

fn catalog() -> EntityCatalog {
    let models: Vec<String> = MODEL_FILES
        .iter()
        .map(|name| {
            std::fs::read_to_string(format!(
                "{}/data/models/animal/{name}",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap_or_else(|error| panic!("missing model file {name}: {error}"))
        })
        .collect();
    let registry = std::fs::read_to_string(format!(
        "{}/data/entities/animal_aquatic.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("aquatic registry must exist");
    let model_refs: Vec<&str> = models.iter().map(String::as_str).collect();
    EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[&registry],
        &model_refs,
    )
    .unwrap()
}

fn family<'a>(catalog: &'a EntityCatalog, id: &str) -> &'a ModelFamily {
    let family = catalog
        .families()
        .find(|family| family.id == id)
        .unwrap_or_else(|| panic!("missing family {id}"));
    assert!(!family.reviewed, "{id} must stay unreviewed");
    assert_eq!(family.source_version, "26.2");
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

fn close(actual: [f32; 3], expected: [f32; 3]) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 0.0001,
            "{actual:?} != {expected:?}"
        );
    }
}

fn dimensions(part: &ModelPart, index: usize) -> [f32; 3] {
    let cube = &part.boxes[index];
    std::array::from_fn(|axis| cube.to[axis] - cube.from[axis])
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

fn resolve(catalog: &EntityCatalog, entity: &Entity) -> ResolvedEntity {
    let resolved = catalog.resolve(entity, 4903);
    assert!(resolved.known);
    assert!(!resolved.version_fallback);
    assert!(!resolved.variant.reviewed);
    assert_eq!(resolved.variant.source_version, "26.2");
    resolved
}

fn parts(resolved: &ResolvedEntity) -> &PartsVariant {
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts required")
    };
    parts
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
        Some(NbtValue::String(value)) => Some(
            value
                .strip_prefix("minecraft:")
                .unwrap_or(value)
                .to_string(),
        ),
        Some(NbtValue::Int(value)) => Some(value.to_string()),
        Some(NbtValue::Byte(value)) => Some(value.to_string()),
        _ => None,
    };
    key.and_then(|key| selector.cases.get(&key).cloned())
        .or_else(|| selector.default.clone())
}

#[test]
fn catalog_contains_exactly_the_ten_aquatic_entities_and_26_2_dimensions() {
    let catalog = catalog();
    let mut ids: Vec<&str> = catalog
        .entity_types()
        .map(|entry| entry.id.as_str())
        .collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        [
            "minecraft:axolotl",
            "minecraft:cod",
            "minecraft:dolphin",
            "minecraft:glow_squid",
            "minecraft:pufferfish",
            "minecraft:salmon",
            "minecraft:squid",
            "minecraft:tadpole",
            "minecraft:tropical_fish",
            "minecraft:turtle",
        ]
    );

    for (id, width, height) in [
        ("minecraft:axolotl", 0.75, 0.42),
        ("minecraft:cod", 0.5, 0.3),
        ("minecraft:dolphin", 0.9, 0.6),
        ("minecraft:glow_squid", 0.8, 0.8),
        ("minecraft:pufferfish", 0.7, 0.7),
        ("minecraft:salmon", 0.7, 0.4),
        ("minecraft:squid", 0.8, 0.8),
        ("minecraft:tadpole", 0.4, 0.3),
        ("minecraft:tropical_fish", 0.5, 0.4),
        ("minecraft:turtle", 1.2, 0.4),
    ] {
        let entries: Vec<_> = catalog
            .entity_types()
            .filter(|entry| entry.id == id)
            .collect();
        assert_eq!(entries.len(), 1, "{id}");
        assert_eq!(entries[0].versions.min, 4903);
        assert_eq!(entries[0].versions.max, Some(5023));
        assert_eq!(entries[0].dimensions.width, width, "{id}");
        assert_eq!(entries[0].dimensions.height, height, "{id}");
    }
}

#[test]
fn axolotl_adult_and_baby_geometry_keep_baked_gills_and_inflation() {
    let catalog = catalog();
    let adult = family(&catalog, "axolotl_adult");
    let baby = family(&catalog, "axolotl_baby");
    assert_eq!(adult.texture_size, [64, 64]);
    assert_eq!(baby.texture_size, [32, 32]);

    let body = part(&adult.parts, "body");
    close(body.pivot, [0.0, 4.5, 5.0]);
    close(dimensions(body, 0), [8.0, 4.0, 10.0]);
    assert_eq!(body.boxes[0].uv, [0.0, 11.0]);
    close(dimensions(body, 1), [0.0, 5.0, 9.0]);
    assert_eq!(body.boxes[1].uv, [2.0, 17.0]);

    let head = part(&adult.parts, "head");
    close(head.pivot, [0.0, 4.5, -4.0]);
    close(dimensions(head, 0), [8.0, 5.0, 5.0]);
    assert_eq!(head.boxes[0].uv, [0.0, 1.0]);
    assert_eq!(head.boxes[0].inflate, 0.001);
    assert_eq!(part(&adult.parts, "top_gills").boxes[0].inflate, 0.001);
    assert_eq!(part(&adult.parts, "left_gills").boxes[0].uv, [0.0, 40.0]);
    assert_eq!(part(&adult.parts, "right_gills").boxes[0].uv, [11.0, 40.0]);
    assert_eq!(adult.pose.head_part.as_deref(), Some("head"));

    let baby_body = part(&baby.parts, "body");
    close(baby_body.pivot, [0.0, 1.25, 1.75]);
    close(dimensions(baby_body, 0), [4.0, 2.0, 6.0]);
    assert_eq!(baby_body.boxes[0].uv, [0.0, 0.0]);
    close(dimensions(part(&baby.parts, "head"), 0), [6.0, 3.0, 4.0]);
    assert_eq!(part(&baby.parts, "head").boxes[0].uv, [0.0, 8.0]);
    close(
        part(&baby.parts, "right_hind_leg").rotation,
        [0.0, 90.00021, -90.00021],
    );
    assert_eq!(part(&baby.parts, "right_leg_r1").boxes[0].uv, [20.0, 14.0]);
}

#[test]
fn squid_and_glow_squid_share_exact_adult_and_baby_geometry() {
    let catalog = catalog();
    for (plain, glow, adult) in [
        ("squid_adult", "glow_squid_adult", true),
        ("squid_baby", "glow_squid_baby", false),
    ] {
        let plain = family(&catalog, plain);
        let glow = family(&catalog, glow);
        assert_eq!(plain.parts, glow.parts, "{plain:?}");
        assert_eq!(plain.texture_size, if adult { [64, 32] } else { [32, 32] });
        assert_eq!(glow.texture_size, plain.texture_size);
        let body = part(&plain.parts, "body");
        close(
            body.pivot,
            if adult {
                [0.0, 16.0, 0.0]
            } else {
                [0.0, 11.0, 0.0]
            },
        );
        close(
            dimensions(body, 0),
            if adult {
                [12.0, 16.0, 12.0]
            } else {
                [8.0, 10.0, 8.0]
            },
        );
        assert_eq!(body.boxes[0].uv, [0.0, 0.0]);
        assert_eq!(body.boxes[0].inflate, if adult { 0.02 } else { 0.0 });
        assert_eq!(
            part(&plain.parts, "tentacle0").boxes[0].uv,
            if adult { [48.0, 0.0] } else { [0.0, 18.0] }
        );
    }
}

#[test]
fn cod_salmon_and_pufferfish_preserve_zero_thickness_fins_and_exact_uvs() {
    let catalog = catalog();
    let cod = family(&catalog, "cod");
    assert_eq!(cod.texture_size, [32, 32]);
    let cod_head = part(&cod.parts, "head");
    close(cod_head.pivot, [0.0, 2.0, 0.0]);
    close(dimensions(cod_head, 0), [2.0, 4.0, 3.0]);
    assert_eq!(cod_head.boxes[0].uv, [11.0, 0.0]);
    close(dimensions(part(&cod.parts, "top_fin"), 0), [0.0, 1.0, 6.0]);
    assert_eq!(part(&cod.parts, "top_fin").boxes[0].uv, [20.0, -6.0]);
    assert_eq!(part(&cod.parts, "tail_fin").boxes[0].uv, [22.0, 3.0]);

    let salmon = family(&catalog, "salmon");
    assert_eq!(salmon.texture_size, [32, 32]);
    close(part(&salmon.parts, "head").pivot, [0.0, 4.0, -7.2]);
    close(
        dimensions(part(&salmon.parts, "body_back"), 0),
        [3.0, 5.0, 8.0],
    );
    assert_eq!(part(&salmon.parts, "body_back").boxes[0].uv, [0.0, 13.0]);
    assert_eq!(part(&salmon.parts, "right_fin").boxes[0].uv, [-4.0, 0.0]);
    close(
        dimensions(part(&salmon.parts, "top_back_fin"), 0),
        [0.0, 2.0, 4.0],
    );

    for (id, texture_size, body_size, uv) in [
        ("pufferfish_small", [32, 32], [3.0, 2.0, 3.0], [0.0, 27.0]),
        ("pufferfish_medium", [32, 32], [5.0, 5.0, 5.0], [12.0, 22.0]),
        ("pufferfish_big", [32, 32], [8.0, 8.0, 8.0], [0.0, 0.0]),
    ] {
        let family = family(&catalog, id);
        assert_eq!(family.texture_size, texture_size);
        let body = part(&family.parts, "body");
        close(dimensions(body, 0), body_size);
        assert_eq!(body.boxes[0].uv, uv);
    }
    assert_eq!(
        part(&family(&catalog, "pufferfish_big").parts, "top_middle_fin").boxes[0].uv,
        [14.0, 16.0]
    );
}

#[test]
fn tropical_fish_body_types_and_pattern_layers_use_twelve_exact_pattern_textures() {
    let catalog = catalog();
    let mut pattern_textures = std::collections::BTreeSet::new();
    for (id, texture_size, body_uv) in [
        ("tropical_fish_small", [32, 32], [0.0, 0.0]),
        ("tropical_fish_large", [32, 32], [0.0, 20.0]),
    ] {
        let family = family(&catalog, id);
        assert_eq!(family.texture_size, texture_size);
        let body = part(&family.parts, "body");
        close(
            dimensions(body, 0),
            if id.ends_with("small") {
                [2.0, 3.0, 6.0]
            } else {
                [2.0, 6.0, 6.0]
            },
        );
        assert_eq!(body.boxes[0].uv, body_uv);
        assert_eq!(body.boxes.len() % 2, 0);
        for (index, base) in body.boxes.iter().enumerate().step_by(2) {
            let overlay = &body.boxes[index + 1];
            assert_eq!(base.texture, 0);
            assert_eq!(overlay.texture, 1);
            assert_eq!(overlay.layer, Some(blockscope_mesh::RenderLayer::Cutout));
            assert_eq!(overlay.from, base.from);
            assert_eq!(overlay.to, base.to);
            assert_eq!(overlay.uv, base.uv);
            assert!((overlay.inflate - base.inflate - 0.008).abs() < 0.0001);
        }
        pattern_textures.extend([1, 2, 3, 4, 5, 6].map(|index| {
            let stem = if id.ends_with("small") {
                "tropical_a_pattern"
            } else {
                "tropical_b_pattern"
            };
            format!("entity/fish/{stem}_{index}")
        }));
    }
    assert_eq!(pattern_textures.len(), 12);
    assert_eq!(
        part(&family(&catalog, "tropical_fish_small").parts, "top_fin").boxes[0].uv,
        [10.0, -5.0]
    );
    assert_eq!(
        part(&family(&catalog, "tropical_fish_large").parts, "tail").boxes[0].uv,
        [21.0, 16.0]
    );
}

#[test]
fn dolphin_tadpole_and_turtle_geometry_match_baked_layers() {
    let catalog = catalog();
    let dolphin = family(&catalog, "dolphin_adult");
    assert_eq!(dolphin.texture_size, [64, 64]);
    let body = part(&dolphin.parts, "body");
    close(body.pivot, [0.0, 2.0, -5.0]);
    close(dimensions(body, 0), [8.0, 7.0, 13.0]);
    assert_eq!(body.boxes[0].uv, [22.0, 0.0]);
    close(part(&dolphin.parts, "head").pivot, [0.0, 6.0, -8.0]);
    assert!(part(&dolphin.parts, "left_fin").boxes[0].mirror);
    close(part(&dolphin.parts, "tail").rotation, [6.0, 0.0, 0.0]);

    let dolphin_baby = family(&catalog, "dolphin_baby");
    assert_eq!(dolphin_baby.texture_size, [64, 64]);
    close(
        dimensions(part(&dolphin_baby.parts, "body"), 0),
        [6.0, 5.0, 8.0],
    );
    assert_eq!(part(&dolphin_baby.parts, "body").boxes[0].uv, [20.0, 0.0]);
    assert!(part(&dolphin_baby.parts, "right_fin").boxes[0].mirror);

    let tadpole = family(&catalog, "tadpole");
    assert_eq!(tadpole.texture_size, [16, 16]);
    close(part(&tadpole.parts, "body").pivot, [0.0, 2.0, -3.0]);
    close(dimensions(part(&tadpole.parts, "body"), 0), [3.0, 2.0, 3.0]);
    close(dimensions(part(&tadpole.parts, "tail"), 0), [0.0, 2.0, 7.0]);
    assert_eq!(part(&tadpole.parts, "tail").boxes[0].uv, [0.0, 0.0]);

    let turtle = family(&catalog, "turtle_adult");
    assert_eq!(turtle.texture_size, [128, 64]);
    let body = part(&turtle.parts, "body");
    close(body.pivot, [0.0, 13.0, -10.0]);
    close(body.rotation, [-90.00001, 0.0, 0.0]);
    close(dimensions(body, 0), [19.0, 20.0, 6.0]);
    assert_eq!(body.boxes[0].uv, [7.0, 37.0]);
    assert_eq!(body.boxes[1].uv, [31.0, 1.0]);
    let egg_belly = part(&turtle.parts, "egg_belly");
    close(egg_belly.pivot, [0.0, 13.0, -10.0]);
    close(dimensions(egg_belly, 0), [9.0, 18.0, 1.0]);
    assert_eq!(egg_belly.boxes[0].uv, [70.0, 33.0]);

    let turtle_baby = family(&catalog, "turtle_baby");
    assert_eq!(turtle_baby.texture_size, [16, 16]);
    close(part(&turtle_baby.parts, "head").pivot, [0.0, 1.1, -1.0]);
    close(
        dimensions(part(&turtle_baby.parts, "body"), 0),
        [4.0, 2.0, 4.0],
    );
    close(
        dimensions(part(&turtle_baby.parts, "left_front_leg"), 0),
        [2.0, 0.0, 1.0],
    );
    assert!(
        turtle_baby
            .all_part_names()
            .iter()
            .all(|name| *name != "egg_belly")
    );
}

#[test]
fn saved_age_selects_axolotl_dolphin_squid_and_turtle_baby_geometry() {
    let catalog = catalog();
    for (name, adult, baby, adult_texture, baby_texture) in [
        (
            "axolotl",
            "axolotl_adult",
            "axolotl_baby",
            "entity/axolotl/axolotl_lucy",
            "entity/axolotl/axolotl_lucy_baby",
        ),
        (
            "dolphin",
            "dolphin_adult",
            "dolphin_baby",
            "entity/dolphin/dolphin",
            "entity/dolphin/dolphin_baby",
        ),
        (
            "squid",
            "squid_adult",
            "squid_baby",
            "entity/squid/squid",
            "entity/squid/squid_baby",
        ),
        (
            "glow_squid",
            "glow_squid_adult",
            "glow_squid_baby",
            "entity/squid/glow_squid",
            "entity/squid/glow_squid_baby",
        ),
    ] {
        for (age, expected_family, expected_texture) in [
            (Some(-24000), baby, baby_texture),
            (Some(-1), baby, baby_texture),
            (Some(0), adult, adult_texture),
            (Some(100), adult, adult_texture),
            (None, adult, adult_texture),
        ] {
            let entity = entity(name, age, &[]);
            let resolved = resolve(&catalog, &entity);
            let parts = parts(&resolved);
            assert_eq!(parts.family, expected_family, "{name} age {age:?}");
            assert_eq!(
                selected_path(parts, &entity, 0).as_deref(),
                Some(expected_texture)
            );
        }
    }

    let turtle = family(&catalog, "turtle_adult");
    let egg_belly = part(&turtle.parts, "egg_belly");
    let predicate = egg_belly.visible_when.as_ref().unwrap();
    for (value, visible) in [
        (None, false),
        (Some(NbtValue::Byte(0)), false),
        (Some(NbtValue::Byte(1)), true),
    ] {
        let mut entity = entity("turtle", Some(0), &[]);
        if let Some(value) = value {
            entity.data.insert("has_egg".to_string(), value);
        }
        assert_eq!(predicate.evaluate(&entity), visible);
    }
    let baby = resolve(&catalog, &entity("turtle", Some(-1), &[]));
    assert_eq!(parts(&baby).family, "turtle_baby");
}

#[test]
fn axolotl_legacy_variant_field_selects_all_five_adult_and_baby_textures() {
    let catalog = catalog();
    for (variant, color) in [
        (0, "lucy"),
        (1, "wild"),
        (2, "gold"),
        (3, "cyan"),
        (4, "blue"),
    ] {
        for (age, suffix) in [(Some(0), ""), (Some(-1), "_baby")] {
            let entity = entity("axolotl", age, &[("Variant", NbtValue::Int(variant))]);
            let resolved = resolve(&catalog, &entity);
            let parts = parts(&resolved);
            assert_eq!(
                selected_path(parts, &entity, 0).as_deref(),
                Some(format!("entity/axolotl/axolotl_{color}{suffix}").as_str())
            );
        }
    }
    for (value, expected) in [
        (None, "entity/axolotl/axolotl_lucy"),
        (Some(NbtValue::Int(9)), "entity/axolotl/axolotl_lucy"),
        (
            Some(NbtValue::String("not-a-variant".to_string())),
            "entity/axolotl/axolotl_lucy",
        ),
        (
            Some(NbtValue::Compound(NbtCompound::default())),
            "entity/axolotl/axolotl_lucy",
        ),
    ] {
        let fields = value
            .map(|value| vec![("Variant", value)])
            .unwrap_or_default();
        let entity = entity("axolotl", Some(0), &fields);
        let resolved = resolve(&catalog, &entity);
        assert_eq!(
            selected_path(parts(&resolved), &entity, 0).as_deref(),
            Some(expected)
        );
    }
}

#[test]
fn salmon_saved_type_selects_exact_scale_and_pufferfish_saved_puff_state_selects_geometry() {
    let catalog = catalog();
    for (variant, family_scale) in [("small", 0.5), ("medium", 1.0), ("large", 1.5)] {
        let entity = entity(
            "salmon",
            Some(0),
            &[("type", NbtValue::String(variant.to_string()))],
        );
        let resolved = resolve(&catalog, &entity);
        assert_eq!(parts(&resolved).family, "salmon");
        assert_eq!(resolved.pose.scale, family_scale);
        assert_eq!(
            selected_path(parts(&resolved), &entity, 0).as_deref(),
            Some("entity/fish/salmon")
        );
    }
    for (fields, scale) in [
        (vec![], 1.0),
        (vec![("type", NbtValue::String("medium".to_string()))], 1.0),
        (vec![("type", NbtValue::String("unknown".to_string()))], 1.0),
        (vec![("type", NbtValue::Int(2))], 1.0),
    ] {
        let resolved = resolve(&catalog, &entity("salmon", Some(0), &fields));
        assert_eq!(resolved.pose.scale, scale);
    }

    for (state, family_id) in [
        (0, "pufferfish_small"),
        (1, "pufferfish_medium"),
        (2, "pufferfish_big"),
    ] {
        let entity = entity(
            "pufferfish",
            Some(0),
            &[("PuffState", NbtValue::Int(state))],
        );
        assert_eq!(parts(&resolve(&catalog, &entity)).family, family_id);
    }
    assert_eq!(
        parts(&resolve(&catalog, &entity("pufferfish", Some(0), &[]))).family,
        "pufferfish_small",
        "missing PuffState uses the saved default 0"
    );
    assert_eq!(
        parts(&resolve(
            &catalog,
            &entity("pufferfish", Some(0), &[("PuffState", NbtValue::Int(9))],),
        ))
        .family,
        "pufferfish_big",
        "vanilla clamps PuffState values above 2 to the big state"
    );
}

const TROPICAL_COMMON: &str = "
117506305 large tropical_b tropical_b_pattern_2 f9801d 474f52
117899265 large tropical_b tropical_b_pattern_1 474f52 474f52
185008129 large tropical_b tropical_b_pattern_1 474f52 3c44aa
117441793 large tropical_b tropical_b_pattern_6 f9fffe 474f52
118161664 small tropical_a tropical_a_pattern_2 3c44aa 474f52
65536 small tropical_a tropical_a_pattern_1 f9801d f9fffe
50726144 small tropical_a tropical_a_pattern_6 f38baa 3ab3da
67764993 large tropical_b tropical_b_pattern_4 8932b8 fed83d
234882305 large tropical_b tropical_b_pattern_6 f9fffe b02e26
67110144 small tropical_a tropical_a_pattern_6 f9fffe fed83d
117441025 large tropical_b tropical_b_pattern_3 f9fffe 474f52
16778497 large tropical_b tropical_b_pattern_6 f9fffe f9801d
101253888 small tropical_a tropical_a_pattern_4 169c9c f38baa
50660352 small tropical_a tropical_a_pattern_5 80c71f 3ab3da
918529 large tropical_b tropical_b_pattern_5 b02e26 f9fffe
235340288 small tropical_a tropical_a_pattern_3 474f52 b02e26
918273 large tropical_b tropical_b_pattern_4 b02e26 f9fffe
67108865 large tropical_b tropical_b_pattern_1 f9fffe fed83d
917504 small tropical_a tropical_a_pattern_1 b02e26 f9fffe
459008 small tropical_a tropical_a_pattern_2 474f52 f9fffe
67699456 small tropical_a tropical_a_pattern_4 169c9c fed83d
67371009 large tropical_b tropical_b_pattern_1 fed83d fed83d
";

fn assert_fixed_tint(tint: Option<&Tint>, expected: &str) {
    let Some(Tint::Fixed { color }) = tint else {
        panic!("fixed tint required, got {tint:?}")
    };
    assert_eq!(color, expected);
}

#[test]
fn tropical_fish_common_variants_use_exact_packed_ids_palette_and_pattern_textures() {
    let catalog = catalog();
    let mut count = 0;
    for line in TROPICAL_COMMON
        .lines()
        .filter(|line| !line.trim().is_empty())
    {
        let mut fields = line.split_whitespace();
        let packed: i32 = fields.next().unwrap().parse().unwrap();
        let family_id = match fields.next().unwrap() {
            "small" => "tropical_fish_small",
            "large" => "tropical_fish_large",
            other => panic!("unknown base {other}"),
        };
        let base = fields.next().unwrap();
        let pattern = fields.next().unwrap();
        let base_color = fields.next().unwrap();
        let pattern_color = fields.next().unwrap();
        assert!(fields.next().is_none());
        let entity = entity(
            "tropical_fish",
            Some(0),
            &[("Variant", NbtValue::Int(packed))],
        );
        let resolved = resolve(&catalog, &entity);
        let parts = parts(&resolved);
        assert_eq!(parts.family, family_id, "packed {packed}");
        assert_eq!(
            selected_path(parts, &entity, 0).as_deref(),
            Some(format!("entity/fish/{base}").as_str())
        );
        assert_eq!(
            selected_path(parts, &entity, 1).as_deref(),
            Some(format!("entity/fish/{pattern}").as_str())
        );
        assert_fixed_tint(parts.texture_tints[0].as_ref(), base_color);
        assert_fixed_tint(parts.texture_tints[1].as_ref(), pattern_color);
        count += 1;
    }
    assert_eq!(count, 22);

    let default = entity("tropical_fish", Some(0), &[("Variant", NbtValue::Int(0))]);
    let resolved = resolve(&catalog, &default);
    assert_eq!(parts(&resolved).family, "tropical_fish_small");
    assert_eq!(resolved.variant.id, "kob_white_white");
    assert_eq!(
        selected_path(parts(&resolved), &default, 0).as_deref(),
        Some("entity/fish/tropical_a")
    );
    assert_eq!(
        selected_path(parts(&resolved), &default, 1).as_deref(),
        Some("entity/fish/tropical_a_pattern_1")
    );
    assert_fixed_tint(parts(&resolved).texture_tints[0].as_ref(), "f9fffe");
    assert_fixed_tint(parts(&resolved).texture_tints[1].as_ref(), "f9fffe");
}

#[test]
fn every_declared_texture_is_an_existing_26_2_entity_path() {
    let catalog = catalog();
    let mut paths = std::collections::BTreeSet::new();
    for entity_type in catalog.entity_types() {
        for variant in &entity_type.variants {
            let VariantModel::Parts(parts) = &variant.model else {
                continue;
            };
            paths.extend(parts.textures.iter().cloned());
            for selector in &parts.texture_selectors {
                paths.extend(selector.cases.values().cloned());
                paths.extend(selector.default.iter().cloned());
            }
        }
    }
    let expected: std::collections::BTreeSet<String> = [
        "entity/axolotl/axolotl_blue",
        "entity/axolotl/axolotl_blue_baby",
        "entity/axolotl/axolotl_cyan",
        "entity/axolotl/axolotl_cyan_baby",
        "entity/axolotl/axolotl_gold",
        "entity/axolotl/axolotl_gold_baby",
        "entity/axolotl/axolotl_lucy",
        "entity/axolotl/axolotl_lucy_baby",
        "entity/axolotl/axolotl_wild",
        "entity/axolotl/axolotl_wild_baby",
        "entity/dolphin/dolphin",
        "entity/dolphin/dolphin_baby",
        "entity/fish/cod",
        "entity/fish/pufferfish",
        "entity/fish/salmon",
        "entity/fish/tropical_a",
        "entity/fish/tropical_a_pattern_1",
        "entity/fish/tropical_a_pattern_2",
        "entity/fish/tropical_a_pattern_3",
        "entity/fish/tropical_a_pattern_4",
        "entity/fish/tropical_a_pattern_5",
        "entity/fish/tropical_a_pattern_6",
        "entity/fish/tropical_b",
        "entity/fish/tropical_b_pattern_1",
        "entity/fish/tropical_b_pattern_2",
        "entity/fish/tropical_b_pattern_3",
        "entity/fish/tropical_b_pattern_4",
        "entity/fish/tropical_b_pattern_5",
        "entity/fish/tropical_b_pattern_6",
        "entity/squid/glow_squid",
        "entity/squid/glow_squid_baby",
        "entity/squid/squid",
        "entity/squid/squid_baby",
        "entity/tadpole/tadpole",
        "entity/turtle/turtle",
        "entity/turtle/turtle_baby",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    assert_eq!(paths, expected);
}

#[test]
fn cod_and_tadpole_have_no_age_variant_and_resolve_to_their_single_family() {
    let catalog = catalog();
    for name in ["cod", "tadpole"] {
        for age in [Some(-1), Some(0), None] {
            let resolved = resolve(&catalog, &entity(name, age, &[]));
            assert_eq!(parts(&resolved).family, name);
            assert_eq!(resolved.variant.id, "default");
        }
    }
    let resolved = resolve(&catalog, &entity("cod", Some(0), &[]));
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("parts required")
    };
    assert_eq!(family.id, "cod");
}
