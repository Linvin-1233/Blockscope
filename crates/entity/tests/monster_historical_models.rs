use blockscope_entity::{EntityCatalog, ModelPart, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

const VERSIONS: [i32; 16] = [
    3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554, 4556,
];

fn entity(id: &str, tags: &[(&str, NbtValue)]) -> Entity {
    let mut data = NbtCompound::default();
    for (key, value) in tags {
        data.insert((*key).into(), value.clone());
    }
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [37.0, 15.0],
        motion: None,
        data,
    }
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

#[test]
fn historical_hoglins_and_zoglins_use_saved_age_and_the_adult_atlas() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in VERSIONS {
        for (id, baby_tag, ignored_tag) in [
            (
                "hoglin",
                ("Age", NbtValue::Int(-24000)),
                ("IsBaby", NbtValue::Byte(1)),
            ),
            (
                "zoglin",
                ("IsBaby", NbtValue::Byte(1)),
                ("Age", NbtValue::Int(-24000)),
            ),
        ] {
            let baby = catalog.resolve(&entity(id, &[baby_tag]), version);
            assert!(!baby.version_fallback, "{id} {version}");
            assert_eq!(baby.variant.id, "baby", "{id} {version}");
            let (ResolvedModel::Parts { family }, VariantModel::Parts(draw)) =
                (&baby.model, &baby.variant.model)
            else {
                panic!("{id} {version}: expected textured baby parts");
            };
            assert_eq!(draw.textures, [format!("entity/hoglin/{id}")]);
            assert_eq!(family.texture_size, [128, 64]);
            let head = part(&family.parts, "head").unwrap();
            assert_eq!(head.boxes[0].uv, [61.0, 1.0]);
            assert_eq!(head.boxes[0].to[0] - head.boxes[0].from[0], 14.0);
            assert!((head.scale[0] - 1.5 / 1.9).abs() < 1e-6);
            assert_eq!(
                part(&family.parts, "left_front_leg").unwrap().scale,
                [0.5; 3]
            );
            assert_eq!(part(&family.parts, "mane").unwrap().boxes[0].inflate, 0.001);

            let adult = catalog.resolve(&entity(id, &[ignored_tag]), version);
            assert!(!adult.version_fallback, "{id} {version}");
            assert_eq!(adult.variant.id, "default");
            let ResolvedModel::Parts { family } = adult.model else {
                panic!("{id} {version}: expected adult parts");
            };
            assert_eq!(part(&family.parts, "mane").unwrap().pivot[2], -7.0);
        }
    }
}

#[test]
fn historical_magma_cube_uses_saved_size_and_the_1_21_4_uv_change() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in VERSIONS {
        let magma = catalog.resolve(
            &entity("magma_cube", &[("Size", NbtValue::Int(3))]),
            version,
        );
        assert!(!magma.version_fallback, "{version}");
        assert_eq!(magma.pose.scale, 4.0);
        let ResolvedModel::Parts { family } = magma.model else {
            panic!("{version}: expected magma cube parts");
        };
        let core = &part(&family.parts, "inside_cube").unwrap().boxes[0];
        let (height, core_uv) = if version < 4189 {
            (32, [0.0, 16.0])
        } else {
            (64, [24.0, 40.0])
        };
        assert_eq!(family.texture_size, [64, height]);
        assert_eq!(core.uv, core_uv);
    }
}

#[test]
fn historical_dragon_draws_all_neck_and_tail_segments_and_an_eye_pass() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in VERSIONS {
        let dragon = catalog.resolve(&entity("ender_dragon", &[]), version);
        assert!(!dragon.version_fallback, "{version}");
        let (ResolvedModel::Parts { family }, VariantModel::Parts(draw)) =
            (&dragon.model, &dragon.variant.model)
        else {
            panic!("{version}: expected textured dragon parts");
        };
        assert_eq!(draw.textures[1], "entity/enderdragon/dragon_eyes");
        assert_eq!(part(&family.parts, "head").unwrap().pivot[2], -62.0);
        assert_eq!(part(&family.parts, "tail11").unwrap().pivot[2], 170.0);
        let wing = part(&family.parts, "left_wing").unwrap();
        assert!(wing.boxes.iter().any(|cube| {
            cube.texture == 1 && cube.uv[0] == -56.0 && cube.from[1] == cube.to[1]
        }));
    }
}

#[test]
fn historical_dragon_rest_uses_the_renderer_origin_instead_of_generic_head_pitch() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3578, 4080] {
        let dragon = catalog.resolve(&entity("ender_dragon", &[]), version);
        assert_eq!(dragon.pose.head_part, None);
        let ResolvedModel::Parts { family } = dragon.model else {
            panic!("{version}: expected dragon parts");
        };
        let origin = &family.parts[0];
        assert_eq!(origin.scale, [1.0, 1.0, -1.0]);
        let offset = dragon.pose.part_translations[&origin.name];
        assert_eq!(offset, [0.0, 32.016, 32.0]);
    }
}

#[test]
fn historical_magma_size_wraps_before_vanilla_clamps_the_saved_integer() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (size, expected) in [(-2, 1.0), (126, 127.0), (127, 127.0), (i32::MAX, 1.0)] {
        let magma = catalog.resolve(
            &entity("magma_cube", &[("Size", NbtValue::Int(size))]),
            4556,
        );
        assert_eq!(magma.pose.scale, expected, "Size={size}");
    }
}
