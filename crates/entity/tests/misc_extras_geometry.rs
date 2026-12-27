use blockscope_entity::{
    EntityCatalog, ModelFamily, ModelPart, ResolvedEntity, ResolvedModel, Tint, VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::path::Path;

fn catalog() -> EntityCatalog {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let models = [
        "data/models/misc/extras_crystal.json",
        "data/models/misc/extras_projectiles.json",
    ]
    .map(|path| std::fs::read_to_string(root.join(path)).expect("misc extras model file"));
    let entities = std::fs::read_to_string(root.join("data/entities/misc_extras.json"))
        .expect("misc extras entity registry");
    EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[&entities],
        &[&models[0], &models[1]],
    )
    .unwrap()
}

fn entity(id: &str) -> Entity {
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: NbtCompound::default(),
    }
}

fn with_show_bottom(value: i8) -> Entity {
    let mut entity = entity("end_crystal");
    entity
        .data
        .insert("ShowBottom".to_string(), NbtValue::Byte(value));
    entity
}

fn family(resolved: &ResolvedEntity) -> &ModelFamily {
    match &resolved.model {
        ResolvedModel::Parts { family } => family,
        _ => panic!("expected parts model for {}", resolved.entity_type.id),
    }
}

fn parts(resolved: &ResolvedEntity) -> &blockscope_entity::PartsVariant {
    match &resolved.variant.model {
        VariantModel::Parts(parts) => parts,
        _ => panic!("expected parts variant for {}", resolved.entity_type.id),
    }
}

fn assert_close(actual: [f32; 3], expected: [f32; 3], label: &str) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 1e-4,
            "{label} axis {axis}: {actual:?} != {expected:?}"
        );
    }
}

fn part<'a>(family: &'a ModelFamily, name: &str) -> &'a ModelPart {
    fn walk<'a>(parts: &'a [ModelPart], name: &str) -> Option<&'a ModelPart> {
        for part in parts {
            if part.name == name {
                return Some(part);
            }
            if let Some(found) = walk(&part.children, name) {
                return Some(found);
            }
        }
        None
    }
    walk(&family.parts, name).unwrap_or_else(|| panic!("part {name} not found"))
}

#[test]
fn end_crystal_keeps_the_26_2_parts_texture_scale_and_show_bottom() {
    let catalog = catalog();
    let resolved = catalog.resolve(&entity("end_crystal"), 4903);
    assert!(resolved.known);
    assert_eq!(resolved.variant.id, "default");
    assert_eq!(resolved.variant.model_kind(), "parts");
    assert_eq!(resolved.dimensions.width, 2.0);
    assert_eq!(resolved.dimensions.height, 2.0);
    assert!(!resolved.variant.reviewed);
    assert_eq!(resolved.variant.source_version, "26.2");
    assert_eq!(resolved.pose.scale, 2.0);

    let family = family(&resolved);
    assert_eq!(family.id, "end_crystal");
    assert_eq!(family.texture_size, [64, 32]);
    assert_eq!(family.translation, [0.0, -0.5, 0.0]);
    assert!(!family.reviewed);
    assert_eq!(family.source_version, "26.2");
    assert_eq!(
        parts(&resolved).textures,
        ["entity/end_crystal/end_crystal"]
    );

    // The 26.2 60-degree diagonal quaternion has the equivalent XYZ Euler
    // [39.23152, 14.477512, 39.23152]; inner parts inherit it from outer_glass.
    let outer = part(family, "outer_glass");
    assert_eq!(outer.pivot, [0.0, 24.0, 0.0]);
    assert_close(
        outer.rotation,
        [39.23152, 14.477512, 39.23152],
        "outer tilt",
    );
    assert_eq!(outer.scale, [1.0; 3]);
    assert_eq!(outer.boxes[0].from, [-4.0, -4.0, -4.0]);
    assert_eq!(outer.boxes[0].to, [4.0, 4.0, 4.0]);
    assert_eq!(outer.boxes[0].uv, [0.0, 0.0]);

    let inner = part(family, "inner_glass");
    assert_eq!(inner.pivot, [0.0, 24.0, 0.0]);
    assert_eq!(inner.rotation, [0.0; 3]);
    assert_eq!(inner.scale, [0.875; 3]);
    assert_eq!(inner.boxes[0].uv, [0.0, 0.0]);

    let cube = part(family, "cube");
    assert_eq!(cube.pivot, [0.0, 24.0, 0.0]);
    assert_eq!(cube.rotation, [0.0; 3]);
    assert_eq!(cube.scale, [0.765625; 3]);
    assert_eq!(cube.boxes[0].uv, [32.0, 0.0]);

    let base = part(family, "base");
    assert_eq!(base.boxes[0].from, [-6.0, 0.0, -6.0]);
    assert_eq!(base.boxes[0].to, [6.0, 4.0, 6.0]);
    assert_eq!(base.boxes[0].uv, [0.0, 16.0]);

    // EndCrystal.ShowBottom defaults to true; only an explicit false hides the base.
    assert!(!resolved.pose.hidden_parts.contains("base"));
    let hidden = catalog.resolve(&with_show_bottom(0), 4903);
    assert!(hidden.pose.hidden_parts.contains("base"));
    let shown = catalog.resolve(&with_show_bottom(1), 4903);
    assert!(!shown.pose.hidden_parts.contains("base"));
}

#[test]
fn llama_spit_keeps_the_26_2_seven_box_layer_and_texture() {
    let catalog = catalog();
    let resolved = catalog.resolve(&entity("llama_spit"), 4903);
    assert!(resolved.known);
    assert_eq!(resolved.variant.model_kind(), "parts");
    assert_eq!(resolved.dimensions.width, 0.25);
    assert_eq!(resolved.dimensions.height, 0.25);

    let family = family(&resolved);
    assert_eq!(family.id, "llama_spit");
    assert_eq!(family.texture_size, [64, 32]);
    assert_eq!(family.translation, [0.0, 0.15, 0.0]);
    assert_eq!(parts(&resolved).textures, ["entity/llama/llama_spit"]);
    assert_eq!(resolved.pose.scale, 1.0);

    let main = part(family, "main");
    assert_eq!(main.rotation, [0.0; 3]);
    let boxes: Vec<([f32; 3], [f32; 3], [f32; 2])> = main
        .boxes
        .iter()
        .map(|model_box| (model_box.from, model_box.to, model_box.uv))
        .collect();
    assert_eq!(
        boxes,
        vec![
            ([-4.0, 0.0, 0.0], [-2.0, 2.0, 2.0], [0.0, 0.0]),
            ([0.0, -4.0, 0.0], [2.0, -2.0, 2.0], [0.0, 0.0]),
            ([0.0, 0.0, -4.0], [2.0, 2.0, -2.0], [0.0, 0.0]),
            ([0.0, 0.0, 0.0], [2.0, 2.0, 2.0], [0.0, 0.0]),
            ([2.0, 0.0, 0.0], [4.0, 2.0, 2.0], [0.0, 0.0]),
            ([0.0, 2.0, 0.0], [2.0, 4.0, 2.0], [0.0, 0.0]),
            ([0.0, 0.0, 2.0], [2.0, 2.0, 4.0], [0.0, 0.0]),
        ]
    );
}

#[test]
fn ominous_item_spawner_reads_the_saved_lowercase_item_stack() {
    let catalog = catalog();
    for version in [3837, 4080, 4325, 4671, 4903] {
        assert_ominous_item_spawner(&catalog, version);
    }
    assert!(
        catalog
            .resolve(&entity("ominous_item_spawner"), 3700)
            .version_fallback
    );
}

fn assert_ominous_item_spawner(catalog: &EntityCatalog, version: i32) {
    let resolved = catalog.resolve(&entity("ominous_item_spawner"), version);
    assert!(resolved.known);
    assert!(!resolved.version_fallback, "at {version}");
    assert_eq!(resolved.variant.model_kind(), "item");
    assert_eq!(resolved.dimensions.width, 0.25);
    assert_eq!(resolved.dimensions.height, 0.25);

    let VariantModel::Item(item) = &resolved.variant.model else {
        panic!("ominous item spawner must render its saved item");
    };
    assert!(item.stack.get(&NbtCompound::default()).is_none());
    let mut stack = NbtCompound::default();
    stack.insert(
        "id".to_string(),
        NbtValue::String("minecraft:wind_charge".to_string()),
    );
    stack.insert("count".to_string(), NbtValue::Int(3));
    let mut data = NbtCompound::default();
    data.insert("item".to_string(), NbtValue::Compound(stack.clone()));
    let mut saved = entity("ominous_item_spawner");
    saved.data = data;
    let resolved = catalog.resolve(&saved, version);
    let VariantModel::Item(item) = &resolved.variant.model else {
        panic!("ominous item spawner must render its saved item");
    };
    assert_eq!(
        item.stack.get(&saved.data),
        Some(&NbtValue::Compound(stack.clone()))
    );
    assert_eq!(item.transform.scale, [1.0; 3]);

    let mut uppercase = entity("ominous_item_spawner");
    uppercase
        .data
        .insert("Item".to_string(), NbtValue::Compound(stack));
    assert!(item.stack.get(&uppercase.data).is_none());
}

#[test]
fn shulker_bullet_keeps_the_spark_cross_renderer_scale_and_offset() {
    let catalog = catalog();
    let resolved = catalog.resolve(&entity("shulker_bullet"), 4903);
    assert!(resolved.known);
    assert_eq!(resolved.variant.model_kind(), "parts");
    assert_eq!(resolved.dimensions.width, 0.3125);
    assert_eq!(resolved.dimensions.height, 0.3125);
    assert_eq!(resolved.pose.scale, 0.5);

    let family = family(&resolved);
    assert_eq!(family.id, "shulker_bullet");
    assert_eq!(family.texture_size, [64, 32]);
    assert_eq!(family.translation, [0.0, 0.15, 0.0]);
    assert_eq!(parts(&resolved).textures, ["entity/shulker/spark"]);

    let main = part(family, "main");
    assert_eq!(main.rotation, [0.0; 3]);
    let boxes: Vec<([f32; 3], [f32; 3], [f32; 2])> = main
        .boxes
        .iter()
        .map(|model_box| (model_box.from, model_box.to, model_box.uv))
        .collect();
    assert_eq!(
        boxes,
        vec![
            ([-4.0, -4.0, -1.0], [4.0, 4.0, 1.0], [0.0, 0.0]),
            ([-1.0, -4.0, -4.0], [1.0, 4.0, 4.0], [0.0, 10.0]),
            ([-4.0, -1.0, -4.0], [4.0, 1.0, 4.0], [20.0, 0.0]),
        ]
    );
}

#[test]
fn both_modern_wind_charges_share_the_zero_phase_wind_charge_layer() {
    let catalog = catalog();
    for id in ["wind_charge", "breeze_wind_charge"] {
        for version in [3837, 4080, 4435, 4671, 4903, 5023] {
            let resolved = catalog.resolve(&entity(id), version);
            assert!(!resolved.version_fallback, "{id} at {version}");
        }
        let resolved = catalog.resolve(&entity(id), 3837);
        assert!(resolved.known, "{id}");
        assert_eq!(resolved.variant.model_kind(), "parts", "{id}");
        assert_eq!(resolved.dimensions.width, 0.3125, "{id}");
        assert_eq!(resolved.dimensions.height, 0.3125, "{id}");
        assert_eq!(resolved.pose.scale, 1.0, "{id}");

        let family = family(&resolved);
        assert_eq!(family.id, "wind_charge", "{id}");
        assert_eq!(family.texture_size, [64, 32], "{id}");
        assert_eq!(family.translation, [0.0; 3], "{id}");
        assert_eq!(part(family, "bone").scale, [1.0, -1.0, 1.0], "{id}");
        assert!(parts(&resolved).tint.is_none(), "{id}");
        assert_eq!(
            parts(&resolved).textures,
            ["entity/projectiles/wind_charge"],
            "{id}"
        );

        let chain = part(family, "wind_charge");
        assert_eq!(chain.boxes[0].from, [-2.0, -2.0, -2.0], "{id}");
        assert_eq!(chain.boxes[0].to, [2.0, 2.0, 2.0], "{id}");
        assert_eq!(chain.boxes[0].uv, [0.0, 0.0], "{id}");

        let wind = part(family, "wind");
        assert_eq!(wind.rotation, [0.0; 3], "{id}");
        assert_eq!(wind.boxes.len(), 2, "{id}");
        assert_eq!(wind.boxes[0].from, [-4.0, -1.0, -4.0], "{id}");
        assert_eq!(wind.boxes[0].to, [4.0, 1.0, 4.0], "{id}");
        assert_eq!(wind.boxes[0].uv, [15.0, 20.0], "{id}");
        assert_eq!(wind.boxes[1].from, [-3.0, -2.0, -3.0], "{id}");
        assert_eq!(wind.boxes[1].to, [3.0, 2.0, 3.0], "{id}");
        assert_eq!(wind.boxes[1].uv, [0.0, 9.0], "{id}");
    }
}

#[test]
fn experimental_wind_charge_uses_the_legacy_translucent_shell() {
    let catalog = catalog();
    let wind_charge = entity("wind_charge");
    for version in [3698, 3700] {
        let resolved = catalog.resolve(&wind_charge, version);
        assert!(!resolved.version_fallback, "at {version}");
        assert_eq!(resolved.dimensions.width, 0.3125);
        assert_eq!(resolved.dimensions.height, 0.3125);
        assert_eq!(family(&resolved).texture_size, [64, 64]);
        assert_eq!(
            parts(&resolved).textures,
            ["entity/projectiles/wind_charge"]
        );
        assert!(matches!(
            parts(&resolved).tint.as_ref(),
            Some(Tint::Fixed { color }) if color == "#FFFFFF80"
        ));
        let wind = part(family(&resolved), "wind");
        assert_eq!(wind.boxes.len(), 2);
        assert_eq!(wind.boxes[0].uv, [20.0, 48.0]);
        assert_eq!(wind.boxes[1].uv, [0.0, 8.0]);
        let inner = part(family(&resolved), "cube_r1");
        assert_eq!(inner.rotation, [90.0, 0.0, -90.0]);
        assert_eq!(inner.boxes[0].inflate, -0.6);
        assert_eq!(part(family(&resolved), "cube_r2").boxes[0].inflate, -0.3);
    }
    assert!(catalog.resolve(&wind_charge, 3578).version_fallback);
    assert!(
        catalog
            .resolve(&entity("breeze_wind_charge"), 3700)
            .version_fallback
    );
}

#[test]
fn extras_cover_only_the_inspected_release_window() {
    let catalog = catalog();
    for id in ["end_crystal", "llama_spit", "shulker_bullet"] {
        assert!(catalog.resolve(&entity(id), 4785).version_fallback, "{id}");
    }
    for id in [
        "end_crystal",
        "llama_spit",
        "ominous_item_spawner",
        "shulker_bullet",
        "wind_charge",
        "breeze_wind_charge",
    ] {
        let entity = entity(id);
        for version in [4786, 4903, 5023] {
            assert!(
                !catalog.resolve(&entity, version).version_fallback,
                "{id} at {version}"
            );
        }
        assert!(catalog.resolve(&entity, 5024).version_fallback, "{id}");
    }

    for family in catalog.families() {
        assert!(!family.reviewed, "{} must stay unreviewed", family.id);
    }
}
