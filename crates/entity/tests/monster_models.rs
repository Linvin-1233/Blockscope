use blockscope_entity::{
    EntityCatalog, ModelFamily, ModelPart, ResolvedEntity, ResolvedModel, VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::sync::Arc;

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0],
        motion: None,
        data,
    }
}

fn byte(data: &mut NbtCompound, key: &str, value: i8) {
    data.insert(key.to_string(), NbtValue::Byte(value));
}

fn int(data: &mut NbtCompound, key: &str, value: i32) {
    data.insert(key.to_string(), NbtValue::Int(value));
}

fn family(resolved: &ResolvedEntity) -> Arc<ModelFamily> {
    match &resolved.model {
        ResolvedModel::Parts { family } => family.clone(),
        _ => panic!("expected parts model"),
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

fn max_texture_index(parts: &[ModelPart]) -> usize {
    parts
        .iter()
        .map(|part| {
            part.boxes
                .iter()
                .map(|box_| box_.texture)
                .max()
                .unwrap_or(0)
                .max(max_texture_index(&part.children))
        })
        .max()
        .unwrap_or(0)
}

fn texture_slots(resolved: &ResolvedEntity) -> usize {
    match &resolved.variant.model {
        VariantModel::Parts(parts) => parts.textures.len(),
        _ => 0,
    }
}

#[test]
fn remaining_monsters_resolve_exact_families_and_dimensions() {
    let catalog = EntityCatalog::builtin().unwrap();
    let cases = [
        ("minecraft:slime", "slime", 0.52, 0.52),
        ("minecraft:magma_cube", "magma_cube", 0.52, 0.52),
        ("minecraft:blaze", "blaze", 0.6, 1.8),
        ("minecraft:ghast", "ghast", 4.0, 4.0),
        ("minecraft:phantom", "phantom", 0.9, 0.5),
        ("minecraft:guardian", "guardian", 0.85, 0.85),
        ("minecraft:elder_guardian", "elder_guardian", 1.9975, 1.9975),
        ("minecraft:shulker", "shulker", 1.0, 1.0),
        ("minecraft:wither", "wither", 0.9, 3.5),
        ("minecraft:ender_dragon", "ender_dragon", 16.0, 8.0),
        ("minecraft:ravager", "ravager", 1.95, 2.2),
        ("minecraft:vex", "vex", 0.4, 0.8),
        ("minecraft:allay", "allay", 0.35, 0.6),
        ("minecraft:iron_golem", "iron_golem", 1.4, 2.7),
        ("minecraft:snow_golem", "snow_golem", 0.7, 1.9),
        ("minecraft:hoglin", "hoglin", 1.3964844, 1.4),
        ("minecraft:zoglin", "zoglin", 1.3964844, 1.4),
        ("minecraft:silverfish", "silverfish", 0.4, 0.3),
        ("minecraft:endermite", "endermite", 0.4, 0.3),
        ("minecraft:breeze", "breeze", 0.6, 1.77),
        ("minecraft:creaking", "creaking", 0.9, 2.7),
        ("minecraft:warden", "warden", 0.9, 2.9),
    ];

    for (id, expected_family, width, height) in cases {
        let resolved = catalog.resolve(&entity(id, NbtCompound::default()), 4903);
        assert!(resolved.known, "{id}");
        assert_eq!(family(&resolved).id, expected_family, "{id}");
        assert_eq!(resolved.dimensions.width, width, "{id}");
        assert_eq!(resolved.dimensions.height, height, "{id}");
        assert_eq!(resolved.variant.id, "default", "{id}");
        assert!(
            texture_slots(&resolved) > max_texture_index(&family(&resolved).parts),
            "{id} has a box texture index beyond its slots"
        );
    }
}

#[test]
fn early_creakings_resolve_the_inactive_body_only_in_verified_releases() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in ["minecraft:creaking_transient", "minecraft:creaking"] {
        let entity = entity(id, NbtCompound::default());
        for version in [4080, 4082] {
            let resolved = catalog.resolve(&entity, version);
            assert!(resolved.known, "{id}/{version}");
            assert!(!resolved.version_fallback, "{id}/{version}");
            assert_eq!(resolved.dimensions.width, 0.9);
            assert_eq!(resolved.dimensions.height, 2.7);
            assert!(!resolved.variant.reviewed);
            let VariantModel::Parts(parts) = &resolved.variant.model else {
                panic!("{id}/{version} must resolve to a parts model");
            };
            assert_eq!(parts.textures, ["entity/creaking/creaking"]);
            let family = family(&resolved);
            assert_eq!(family.texture_size, [64, 64]);
            assert_eq!(max_texture_index(&family.parts), 0);
            assert_eq!(family.pose.head_part, None);
            assert!(!family.reviewed);
            let head = part(&family, "head");
            assert_eq!(head.boxes.len(), 4);
            assert_eq!(head.boxes[2].from, [-1.0, 29.0, 0.0]);
            assert_eq!(head.boxes[2].to, [8.0, 43.0, 0.0]);
        }
        assert!(catalog.resolve(&entity, 3955).version_fallback, "{id}");
    }

    let transient = entity("minecraft:creaking_transient", NbtCompound::default());
    assert!(catalog.resolve(&transient, 4189).version_fallback);
    let regular = entity("minecraft:creaking", NbtCompound::default());
    assert_eq!(family(&catalog.resolve(&regular, 4189)).id, "creaking");
}

#[test]
fn hoglin_and_zoglin_babies_select_the_26_2_geometry() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut baby = NbtCompound::default();
    byte(&mut baby, "IsBaby", 1);

    let hoglin = catalog.resolve(&entity("minecraft:hoglin", baby.clone()), 4903);
    assert_eq!(hoglin.variant.id, "baby");
    assert!(!hoglin.variant_fallback);
    assert_eq!(family(&hoglin).id, "hoglin_baby");

    let zoglin = catalog.resolve(&entity("minecraft:zoglin", baby), 4903);
    assert_eq!(zoglin.variant.id, "baby");
    assert!(!zoglin.variant_fallback);
    assert_eq!(family(&zoglin).id, "zoglin_baby");

    let adult = catalog.resolve(&entity("minecraft:hoglin", NbtCompound::default()), 4903);
    assert_eq!(adult.variant.id, "default");
    assert_eq!(family(&adult).id, "hoglin");
}

#[test]
fn hoglin_saved_age_selects_babies_without_changing_zoglin_is_baby_contract() {
    let catalog = EntityCatalog::builtin().unwrap();
    for age in [-24000, -1, 0, 100] {
        let mut data = NbtCompound::default();
        int(&mut data, "Age", age);
        let hoglin = catalog.resolve(&entity("minecraft:hoglin", data.clone()), 4903);
        let expected_family = if age < 0 { "hoglin_baby" } else { "hoglin" };
        assert_eq!(family(&hoglin).id, expected_family, "hoglin Age={age}");
        assert_eq!(hoglin.variant.id, if age < 0 { "baby" } else { "default" });
        assert!(!hoglin.variant_fallback);

        let zoglin = catalog.resolve(&entity("minecraft:zoglin", data.clone()), 4903);
        assert_eq!(family(&zoglin).id, "zoglin", "zoglin Age={age}");
        assert_eq!(zoglin.variant.id, "default");
        byte(&mut data, "IsBaby", 1);
        for (id, expected_family) in [
            ("minecraft:hoglin", "hoglin_baby"),
            ("minecraft:zoglin", "zoglin_baby"),
        ] {
            let resolved = catalog.resolve(&entity(id, data.clone()), 4903);
            assert_eq!(family(&resolved).id, expected_family, "{id} Age={age}");
            assert_eq!(resolved.variant.id, "baby");
        }
    }
}

#[test]
fn baked_root_scales_are_applied_to_flying_monsters() {
    let catalog = EntityCatalog::builtin().unwrap();

    let ghast = catalog.resolve(&entity("minecraft:ghast", NbtCompound::default()), 4903);
    let ghast_scale = ghast.pose.scale;
    assert_eq!(ghast_scale, 4.5);
    let ghast = family(&ghast);
    let body = part(&ghast, "body");
    assert_eq!(body.pivot, [0.0, 6.4, 0.0]);
    assert_eq!(body.boxes[0].from, [-8.0, -1.6, -8.0]);
    assert_eq!(body.boxes[0].to, [8.0, 14.4, 8.0]);
    assert_eq!(body.boxes[0].uv, [0.0, 0.0]);
    assert_eq!(ghast.texture_size, [64, 32]);
    let ghast_y = |y: f32| y * ghast_scale + ghast.translation[1] * 16.0;
    assert!((ghast_y(body.pivot[1]) - 28.856).abs() < 1e-5);
    assert!((ghast_y(body.boxes[0].to[1]) - 64.856).abs() < 1e-5);
    assert!((ghast_y(part(&ghast, "tentacle1").pivot[1]) + 2.644).abs() < 1e-5);

    let elder = catalog.resolve(
        &entity("minecraft:elder_guardian", NbtCompound::default()),
        4903,
    );
    let elder_scale = elder.pose.scale;
    assert_eq!(elder_scale, 2.35);
    let elder = family(&elder);
    let head = part(&elder, "head");
    assert_eq!(head.pivot, [0.0, 24.0, 0.0]);
    assert_eq!(head.boxes[0].from, [-6.0, 2.0, -8.0]);
    assert_eq!(head.boxes[0].to, [6.0, 14.0, 8.0]);
    assert_eq!(head.boxes[0].uv, [0.0, 0.0]);
    assert_eq!(elder.texture_size, [64, 64]);
    let elder_y = |y: f32| y * elder_scale + elder.translation[1] * 16.0;
    assert!((elder_y(head.pivot[1]) - 56.4216).abs() < 1e-5);
    assert!((elder_y(head.boxes[0].to[1]) - 32.9216).abs() < 1e-5);
}

#[test]
fn slime_and_magma_cube_scale_with_the_size_field() {
    let catalog = EntityCatalog::builtin().unwrap();

    for entity_id in ["minecraft:slime", "minecraft:magma_cube"] {
        let mut data = NbtCompound::default();
        let one = catalog.resolve(&entity(entity_id, data.clone()), 4903);
        assert_eq!(one.pose.scale, 1.0, "{entity_id}");

        for (size, scale) in [
            (-1, 1.0),
            (0, 1.0),
            (1, 2.0),
            (2, 3.0),
            (3, 4.0),
            (4, 5.0),
            (64, 65.0),
            (126, 127.0),
            (127, 127.0),
        ] {
            int(&mut data, "Size", size);
            let resolved = catalog.resolve(&entity(entity_id, data.clone()), 4903);
            assert_eq!(resolved.pose.scale, scale, "{entity_id} saved Size {size}");
        }
    }
}

#[test]
fn monster_pose_rules_point_at_the_expected_head_part() {
    let catalog = EntityCatalog::builtin().unwrap();
    let cases = [
        ("minecraft:blaze", Some("head")),
        ("minecraft:phantom", Some("head")),
        ("minecraft:guardian", Some("head")),
        ("minecraft:shulker", Some("head")),
        ("minecraft:wither", Some("center_head")),
        ("minecraft:ender_dragon", Some("head")),
        ("minecraft:ravager", Some("head")),
        ("minecraft:breeze", Some("head")),
        ("minecraft:creaking", Some("head")),
        ("minecraft:warden", Some("head")),
        ("minecraft:ghast", None),
    ];

    for (id, expected) in cases {
        let resolved = catalog.resolve(&entity(id, NbtCompound::default()), 4903);
        assert_eq!(resolved.pose.head_part.as_deref(), expected, "{id}");
    }
}

#[test]
fn phantom_size_uses_the_renderer_scale_table() {
    let catalog = EntityCatalog::builtin().unwrap();

    let zero = catalog.resolve(&entity("minecraft:phantom", NbtCompound::default()), 4903);
    assert_eq!(zero.pose.scale, 1.0);

    let mut data = NbtCompound::default();
    for (size, scale) in [
        (-1, 1.0),
        (0, 1.0),
        (1, 1.15),
        (2, 1.3),
        (3, 1.45),
        (4, 1.6),
        (64, 10.6),
        (65, 10.6),
    ] {
        int(&mut data, "size", size);
        let resolved = catalog.resolve(&entity("minecraft:phantom", data.clone()), 4903);
        assert_eq!(resolved.pose.scale, scale, "phantom size {size}");
    }
}

#[test]
fn phantom_size_source_is_version_specific_and_wrong_types_use_the_default() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, source, ignored) in [
        (4189, "Size", "size"),
        (4325, "size", "Size"),
        (4435, "size", "Size"),
        (4438, "size", "Size"),
        (4440, "size", "Size"),
        (4554, "size", "Size"),
        (4556, "size", "Size"),
        (4671, "size", "Size"),
        (4786, "size", "Size"),
    ] {
        let mut data = NbtCompound::default();
        int(&mut data, ignored, 64);
        assert_eq!(
            catalog
                .resolve(&entity("minecraft:phantom", data.clone()), version)
                .pose
                .scale,
            1.0,
            "DataVersion {version} must ignore {ignored}"
        );
        int(&mut data, source, 4);
        assert_eq!(
            catalog
                .resolve(&entity("minecraft:phantom", data.clone()), version)
                .pose
                .scale,
            1.6,
            "DataVersion {version} must read {source}"
        );
        data.insert(source.into(), NbtValue::Float(4.0));
        assert_eq!(
            catalog
                .resolve(&entity("minecraft:phantom", data), version)
                .pose
                .scale,
            1.0
        );
    }
    for id in ["minecraft:slime", "minecraft:magma_cube"] {
        for value in [
            NbtValue::String("4".into()),
            NbtValue::Double(4.0),
            NbtValue::Long(i64::MIN),
            NbtValue::Long(i64::MAX),
        ] {
            let expected = if value == NbtValue::Long(i64::MAX) {
                127.0
            } else {
                1.0
            };
            let mut data = NbtCompound::default();
            data.insert("Size".into(), value);
            assert_eq!(
                catalog.resolve(&entity(id, data), 4903).pose.scale,
                expected
            );
        }
    }
}

#[test]
fn wither_keeps_the_renderer_scale_and_warden_keeps_its_overlays() {
    let catalog = EntityCatalog::builtin().unwrap();

    let wither = catalog.resolve(&entity("minecraft:wither", NbtCompound::default()), 4903);
    assert_eq!(wither.pose.scale, 2.0);
    match &wither.variant.model {
        VariantModel::Parts(parts) => assert_eq!(parts.scale, 2.0),
        _ => panic!("expected parts model"),
    }

    let warden = catalog.resolve(&entity("minecraft:warden", NbtCompound::default()), 4903);
    assert_eq!(texture_slots(&warden), 6);
    let warden_family = family(&warden);
    assert_eq!(part(&warden_family, "head").boxes.len(), 4);
    assert_eq!(part(&warden_family, "body").boxes.len(), 4);
    assert_eq!(part(&warden_family, "right_leg").boxes.len(), 4);
    assert_eq!(part(&warden_family, "right_tendril").boxes.len(), 2);
}

#[test]
fn shulker_exposes_all_sixteen_dye_textures_and_uncolored() {
    let catalog = EntityCatalog::builtin().unwrap();
    let resolved = catalog.resolve(&entity("minecraft:shulker", NbtCompound::default()), 4903);
    match &resolved.variant.model {
        VariantModel::Parts(parts) => {
            assert_eq!(parts.texture_selectors.len(), 1);
            let selector = &parts.texture_selectors[0];
            assert_eq!(selector.slot, 0);
            assert_eq!(selector.cases.len(), 17);
            assert_eq!(
                selector.cases.get("14").map(String::as_str),
                Some("entity/shulker/shulker_red")
            );
            assert_eq!(
                selector.cases.get("16").map(String::as_str),
                Some("entity/shulker/shulker")
            );
            assert_eq!(selector.default.as_deref(), Some("entity/shulker/shulker"));
        }
        _ => panic!("expected parts model"),
    }
}

#[test]
fn ender_dragon_and_phantom_use_an_eyes_texture_slot() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (entity_id, family_id) in [
        ("minecraft:ender_dragon", "ender_dragon"),
        ("minecraft:phantom", "phantom"),
    ] {
        let resolved = catalog.resolve(&entity(entity_id, NbtCompound::default()), 4903);
        assert_eq!(family(&resolved).id, family_id);
        assert_eq!(texture_slots(&resolved), 2, "{entity_id}");
        let family = family(&resolved);
        assert_eq!(max_texture_index(&family.parts), 1, "{entity_id}");
    }
}

#[test]
fn breeze_experiment_uses_its_registered_eyes_and_wind_geometry() {
    let catalog = EntityCatalog::builtin().unwrap();
    let breeze = entity("minecraft:breeze", NbtCompound::default());
    for version in [3698, 3700] {
        let resolved = catalog.resolve(&breeze, version);
        let family = family(&resolved);
        let eyes = &part(&family, "eyes").boxes;
        let eye_boxes: Vec<_> = eyes
            .iter()
            .map(|cuboid| (cuboid.from, cuboid.to, cuboid.uv, cuboid.texture))
            .collect();
        assert_eq!(
            eye_boxes,
            [
                ([-5.0, 22.0, -4.2], [5.0, 25.0, -0.2], [4.0, 24.0], 1),
                ([-4.0, 21.0, -4.0], [4.0, 22.0, -3.0], [7.0, 16.0], 1),
            ],
            "{version}"
        );
        assert!(!resolved.version_fallback, "{version}");
        assert_eq!(resolved.dimensions.height, 1.7, "{version}");
        assert_eq!(part(&family, "head").boxes.len(), 1, "{version}");
        assert_eq!(part(&family, "wind_top").boxes.len(), 3, "{version}");
        assert_eq!(family.texture_size, [32, 32], "{version}");
        assert_eq!(family.texture_sizes.get(&2), Some(&[128, 128]), "{version}");
    }
}

#[test]
fn breeze_wind_geometry_uses_its_own_texture_slot() {
    let catalog = EntityCatalog::builtin().unwrap();
    let breeze = entity("minecraft:breeze", NbtCompound::default());
    for version in [3837, 3839, 3953, 4903] {
        let resolved = catalog.resolve(&breeze, version);
        assert_eq!(texture_slots(&resolved), 3, "{version}");
        let family = family(&resolved);
        assert_eq!(part(&family, "eyes").boxes.len(), 4, "{version}");
        assert_eq!(max_texture_index(&family.parts), 2, "{version}");
        assert_eq!(part(&family, "wind_bottom").pivot[1], 0.0, "{version}");
        assert_eq!(part(&family, "wind_top").pivot[1], 13.0, "{version}");
    }
}
