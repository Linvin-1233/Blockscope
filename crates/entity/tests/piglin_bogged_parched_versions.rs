use blockscope_entity::{EntityCatalog, ModelPart, ResolvedEntity, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

fn resolve(id: &str, version: i32, flags: &[(&str, i8)]) -> ResolvedEntity {
    let catalog = EntityCatalog::builtin().unwrap();
    let entity = Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: NbtCompound {
            entries: flags
                .iter()
                .map(|(key, value)| (key.to_string(), NbtValue::Byte(*value)))
                .collect(),
        },
    };
    catalog.resolve(&entity, version)
}

fn assert_catalog_match(resolved: &ResolvedEntity, id: &str, version: i32) {
    assert!(
        resolved.known && !resolved.version_fallback && !resolved.variant_fallback,
        "{id} at {version} should have an exact catalog match"
    );
}

fn part<'a>(resolved: &'a ResolvedEntity, name: &str) -> &'a ModelPart {
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("parts required");
    };
    family.parts.iter().find(|part| part.name == name).unwrap()
}

#[test]
fn historical_piglin_adults_and_babies_match_without_fallback() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (_, version) in catalog
        .versions()
        .iter()
        .filter(|(_, v)| (3578..=4556).contains(v))
    {
        for id in ["piglin", "zombified_piglin"] {
            let adult = resolve(id, *version, &[]);
            assert_catalog_match(&adult, id, *version);
            assert_eq!(adult.variant.id, "default");
            let baby = resolve(id, *version, &[("IsBaby", 1)]);
            assert_catalog_match(&baby, id, *version);
            assert_eq!(baby.variant.id, "baby");
        }
    }
}

#[test]
fn historical_piglin_babies_scale_the_head_and_arms_without_shrinking_the_uvs() {
    // AgeableListModel pre-1.21.2 and PIGLIN_BABY / ZOMBIFIED_PIGLIN_BABY since 1.21.2.
    for version in [3578, 4080, 4556, 4671] {
        for id in ["piglin", "zombified_piglin"] {
            let adult = resolve(id, version, &[]);
            let baby = resolve(id, version, &[("IsBaby", 1)]);
            let VariantModel::Parts(parts) = &baby.variant.model else {
                panic!("parts required");
            };
            assert_eq!(parts.textures, [format!("entity/piglin/{id}")]);
            for (name, pivot, scale) in [
                ("head", [0.0, 12.0, 0.0], 0.75),
                ("right_arm", [-2.5, 11.0, 0.0], 0.5),
            ] {
                let baby_part = part(&baby, name);
                let adult_part = part(&adult, name);
                assert_eq!(baby_part.pivot, pivot);
                assert_eq!(baby_part.scale, [scale; 3]);
                for (baby_box, adult_box) in baby_part.boxes.iter().zip(&adult_part.boxes) {
                    assert_eq!(baby_box.uv, adult_box.uv);
                    for axis in 0..3 {
                        assert_eq!(
                            baby_box.to[axis] - baby_box.from[axis],
                            adult_box.to[axis] - adult_box.from[axis]
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn piglins_use_their_own_static_arm_and_ear_poses() {
    for version in [3578, 4080, 4556, 4671] {
        for flags in [&[][..], &[("IsBaby", 1)][..]] {
            let piglin = resolve("piglin", version, flags);
            let zombified = resolve("zombified_piglin", version, flags);
            let bob = 0.1_f32.to_degrees();
            let ear_flap = 0.08_f32.to_degrees();
            for (name, sign) in [("right", -1.0), ("left", 1.0)] {
                let arm = format!("{name}_arm");
                assert_eq!(piglin.pose.part_rotations[&arm], [0.0, 0.0, sign * bob]);
                let undead = zombified.pose.part_rotations[&arm];
                assert!((undead[0] - 80.0).abs() < 0.001);
                assert!((undead[1] - sign * bob).abs() < 0.001);
                assert!((undead[2] - sign * bob).abs() < 0.001);
                let ear = format!("{name}_ear");
                assert!(
                    (piglin.pose.part_rotations[&ear][2] - sign * (30.0 + ear_flap)).abs() < 0.001
                );
                assert!(
                    (zombified.pose.part_rotations[&ear][2] - sign * (30.0 + ear_flap)).abs()
                        < 0.001
                );
            }
        }
    }
}

#[test]
fn experimental_bogged_uses_the_shearing_state_and_its_own_overlay() {
    for version in [3837, 3839] {
        let bogged = resolve("bogged", version, &[]);
        assert_catalog_match(&bogged, "bogged", version);
        assert!(
            part(&bogged, "head")
                .boxes
                .iter()
                .any(|cube| cube.texture == 1)
        );
        assert!(!bogged.pose.hidden_parts.contains("mushrooms"));
        let sheared = resolve("bogged", version, &[("sheared", 1)]);
        assert!(sheared.pose.hidden_parts.contains("mushrooms"));
        assert!(!sheared.pose.hidden_parts.contains("head"));
    }
}

#[test]
fn parched_uses_only_the_main_layer_in_1_21_11() {
    let parched = resolve("parched", 4671, &[]);
    assert_catalog_match(&parched, "parched", 4671);
    let VariantModel::Parts(parts) = &parched.variant.model else {
        panic!("parts required");
    };
    assert_eq!(parts.textures, ["entity/skeleton/parched"]);
    assert_eq!(part(&parched, "head").boxes[1].uv, [0.0, 32.0]);
    assert_eq!(part(&parched, "right_arm").boxes[1].uv, [42.0, 33.0]);
}
