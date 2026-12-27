use blockscope_entity::{
    EntityCatalog, ModelFamily, ModelPart, ResolvedEntity, ResolvedModel, VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

const RELEASES: [i32; 16] = [
    3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554, 4556,
];

fn entity(species: &str, fields: &[(&str, NbtValue)]) -> Entity {
    let mut data = NbtCompound::default();
    for (key, value) in fields {
        data.insert((*key).into(), value.clone());
    }
    Entity {
        id: format!("minecraft:{species}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn family(resolved: &ResolvedEntity) -> &ModelFamily {
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("missing parts for {}", resolved.entity_type.id);
    };
    family
}

fn find_part<'a>(parts: &'a [ModelPart], name: &str) -> Option<&'a ModelPart> {
    parts.iter().find_map(|part| {
        if part.name == name {
            Some(part)
        } else {
            find_part(&part.children, name)
        }
    })
}

fn part<'a>(resolved: &'a ResolvedEntity, name: &str) -> &'a ModelPart {
    find_part(&family(resolved).parts, name).unwrap_or_else(|| panic!("missing part {name}"))
}

fn close(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.0001, "{actual} != {expected}");
}

#[test]
fn historical_animals_resolve_both_ages_without_using_another_release() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in RELEASES {
        for (species, atlas, texture) in [
            ("rabbit", [64, 32], "entity/rabbit/brown"),
            ("polar_bear", [128, 64], "entity/bear/polarbear"),
            ("sniffer", [192, 192], "entity/sniffer/sniffer"),
        ] {
            for age in [-24000, 0] {
                let animal = entity(species, &[("Age", NbtValue::Int(age))]);
                let result = catalog.resolve(&animal, version);
                assert!(
                    result.known && !result.version_fallback && !result.variant_fallback,
                    "{species} at {version} with Age={age}"
                );
                assert_eq!(result.variant.id, if age < 0 { "baby" } else { "default" });
                assert_eq!(
                    family(&result).texture_size,
                    atlas,
                    "{species} at {version}"
                );
                let VariantModel::Parts(parts) = &result.variant.model else {
                    panic!("missing material for {species}");
                };
                assert_eq!(parts.textures[0], texture, "{species} at {version}");
            }
        }
    }
}

#[test]
fn rabbit_switches_baby_proportions_then_attaches_ears_and_feet_to_parents() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut bunny = entity("rabbit", &[("Age", NbtValue::Int(-1))]);
    bunny.rotation[1] = 25.0;
    let rendered_in_1_20 = catalog.resolve(&bunny, 3955);
    let flat_baby = catalog.resolve(&bunny, 4080);
    let nested_baby = catalog.resolve(&bunny, 4189);

    close(part(&rendered_in_1_20, "head").scale[0], 0.56666666);
    close(part(&flat_baby, "head").scale[0], 0.5660377);
    close(part(&flat_baby, "right_haunch").rotation[0], 21.0);
    close(part(&flat_baby, "right_hind_foot").rotation[0], 0.0);
    assert!(part(&flat_baby, "head").children.is_empty());
    assert_eq!(
        flat_baby.pose.part_rotations["right_ear"],
        [-25.0, -15.0, 0.0]
    );
    assert_eq!(flat_baby.pose.part_rotations["nose"], [-25.0, 0.0, 0.0]);

    let nested_head = part(&nested_baby, "head");
    assert!(find_part(&nested_head.children, "right_ear").is_some());
    let haunch = part(&nested_baby, "right_haunch");
    assert_eq!(haunch.children[0].name, "right_hind_foot");
    close(haunch.children[0].rotation[0], -21.0);
    assert!(!nested_baby.pose.part_rotations.contains_key("right_ear"));

    let head_cube = &nested_head.boxes[0];
    close(head_cube.to[0] - head_cube.from[0], 5.0);
    assert_eq!(head_cube.uv, [32.0, 0.0]);
}

#[test]
fn polar_bear_baby_preserves_cuboid_uvs_through_the_renderer_scale_changes() {
    let catalog = EntityCatalog::builtin().unwrap();
    let cub = entity("polar_bear", &[("Age", NbtValue::Int(-1))]);
    for (release, scale) in [(3955, 1.2), (4080, 1.0), (4189, 1.0), (4325, 1.2)] {
        let resolved = catalog.resolve(&cub, release);
        close(resolved.pose.scale, scale);
        let head = part(&resolved, "head");
        close(head.scale[0], 2.0 / 3.0);
        close(head.boxes[0].to[0] - head.boxes[0].from[0], 7.0);
        assert_eq!(head.boxes[1].uv, [0.0, 44.0]);
        assert!(head.boxes[3].mirror);
        close(part(&resolved, "body").scale[0], 0.5);
    }
}

#[test]
fn snifflet_uses_the_adult_atlas_with_a_scaled_head_and_birth_pose() {
    let catalog = EntityCatalog::builtin().unwrap();
    let adult = catalog.resolve(&entity("sniffer", &[]), 3578);
    for release in [3955, 4080, 4556] {
        let baby = catalog.resolve(&entity("sniffer", &[("Age", NbtValue::Int(-1))]), release);
        close(baby.pose.scale, 0.5);
        let head = part(&baby, "head");
        let adult_head = part(&adult, "head");
        close(head.scale[0], 1.2);
        close(head.pivot[1], adult_head.pivot[1] + 1.0);
        close(head.pivot[2], adult_head.pivot[2] + 1.0);
        close(head.boxes[0].to[0] - head.boxes[0].from[0], 13.0);
        assert_eq!(head.boxes[0].uv, [8.0, 15.0]);
    }
}

#[test]
fn toast_name_overrides_the_saved_rabbit_coat_at_both_ages() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut modern_name = NbtCompound::default();
    modern_name.insert("text".into(), NbtValue::String("§cToast".into()));
    for (release, name) in [
        (
            3578,
            NbtValue::String(r#"{"text":"To","extra":[{"text":"ast"}]}"#.into()),
        ),
        (4556, NbtValue::Compound(modern_name)),
    ] {
        for age in [-1, 0] {
            let rabbit = entity(
                "rabbit",
                &[
                    ("Age", NbtValue::Int(age)),
                    ("RabbitType", NbtValue::Int(99)),
                    ("CustomName", name.clone()),
                ],
            );
            let resolved = catalog.resolve(&rabbit, release);
            let VariantModel::Parts(parts) = &resolved.variant.model else {
                panic!("missing rabbit material");
            };
            assert_eq!(parts.textures[0], "entity/rabbit/toast", "at {release}");
            assert!(parts.texture_selectors.is_empty());
        }
    }
}
