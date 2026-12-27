use blockscope_entity::{EntityCatalog, ModelPart, ResolvedEntity, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

fn resolve(catalog: &EntityCatalog, id: &str, baby: bool, version: i32) -> ResolvedEntity {
    let mut data = NbtCompound::default();
    if baby {
        data.insert("IsBaby".into(), NbtValue::Byte(1));
    }
    catalog.resolve(
        &Entity {
            id: format!("minecraft:{id}"),
            local_pos: [0.0; 3],
            rotation: [0.0, 25.0],
            motion: None,
            data,
        },
        version,
    )
}

fn part<'a>(parts: &'a [ModelPart], name: &str) -> Option<&'a ModelPart> {
    parts.iter().find_map(|part| {
        if part.name == name {
            Some(part)
        } else {
            self::part(&part.children, name)
        }
    })
}

fn resolved_part<'a>(entity: &'a ResolvedEntity, name: &str) -> &'a ModelPart {
    let ResolvedModel::Parts { family } = &entity.model else {
        panic!("expected a parts model");
    };
    part(&family.parts, name).unwrap_or_else(|| panic!("missing {name}"))
}

#[test]
fn each_historical_release_resolves_adults_and_babies_without_fallback() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [
        3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554,
        4556, 4671,
    ] {
        for id in ["zombie", "husk", "drowned"] {
            for baby in [false, true] {
                let entity = resolve(&catalog, id, baby, version);
                assert!(
                    entity.known && !entity.version_fallback && !entity.variant_fallback,
                    "{id} baby={baby} data version {version}"
                );
                assert_eq!(entity.variant.id, if baby { "baby" } else { "default" });
            }
        }
    }
}

#[test]
fn historical_baby_scale_preserves_adult_cuboid_uv_dimensions() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3578, 4080, 4556, 4671] {
        for id in ["zombie", "husk", "drowned"] {
            let entity = resolve(&catalog, id, true, version);
            let VariantModel::Parts(model) = &entity.variant.model else {
                panic!("expected a parts variant");
            };
            assert_eq!(model.textures[0], format!("entity/zombie/{id}"));
            let head = resolved_part(&entity, "head");
            assert_eq!(head.scale, [0.75; 3], "{id} {version}");
            assert_eq!(head.boxes[0].to[0] - head.boxes[0].from[0], 8.0);
            let arm = resolved_part(&entity, "left_arm");
            assert_eq!(arm.scale, [0.5; 3]);
            assert_eq!(arm.boxes[0].to[1] - arm.boxes[0].from[1], 12.0);
            assert_eq!(arm.boxes[0].mirror, id != "drowned");
        }
    }
    let legacy_hat = resolve(&catalog, "drowned", true, 3955);
    let baked_hat = resolve(&catalog, "drowned", true, 4080);
    assert_eq!(resolved_part(&legacy_hat, "hat").scale, [2.0 / 3.0; 3]);
    assert_eq!(resolved_part(&baked_hat, "hat").scale, [1.0; 3]);
}

#[test]
fn drowned_outer_layer_uses_the_same_left_limb_atlas_as_its_base() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3578, 4080, 4556, 4671] {
        for baby in [false, true] {
            let entity = resolve(&catalog, "drowned", baby, version);
            let VariantModel::Parts(model) = &entity.variant.model else {
                panic!("expected a parts variant");
            };
            assert_eq!(model.textures[1], "entity/zombie/drowned_outer_layer");
            let outer = &resolved_part(&entity, "left_arm").boxes[1];
            assert_eq!(outer.texture, 1);
            assert_eq!(outer.uv, [32.0, 48.0]);
            assert_eq!(outer.inflate, 0.25);
        }
    }
}

#[test]
fn dedicated_baby_atlases_and_geometry_start_in_26_1() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [4786, 4788, 4790, 4903, 5023] {
        for id in ["zombie", "husk", "drowned"] {
            let entity = resolve(&catalog, id, true, version);
            let VariantModel::Parts(model) = &entity.variant.model else {
                panic!("expected a parts variant");
            };
            assert_eq!(model.textures[0], format!("entity/zombie/{id}_baby"));
            if id == "drowned" {
                assert_eq!(model.textures[1], "entity/zombie/drowned_outer_layer_baby");
            }
            let head = resolved_part(&entity, "head");
            assert_eq!(head.scale, [1.0; 3]);
            assert_eq!(head.boxes[0].to[0] - head.boxes[0].from[0], 6.0);
            assert_eq!(head.boxes[0].uv, [3.0, 3.0]);
        }
    }
}

#[test]
fn resting_zombie_arms_bend_toward_each_other_even_for_drowned() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in ["zombie", "husk", "drowned"] {
        let entity = resolve(&catalog, id, false, 4556);
        let right = entity.pose.part_rotations.get("right_arm");
        let left = entity.pose.part_rotations.get("left_arm");
        let angle = 0.1_f32.to_degrees();
        for (actual, expected) in [
            (right, [80.0, -angle, -angle]),
            (left, [80.0, angle, angle]),
        ] {
            assert!(
                actual.is_some_and(|actual| actual
                    .iter()
                    .zip(expected)
                    .all(|(actual, expected)| (actual - expected).abs() < 0.0001)),
                "{id}: {actual:?}, expected {expected:?}"
            );
        }
    }
}
