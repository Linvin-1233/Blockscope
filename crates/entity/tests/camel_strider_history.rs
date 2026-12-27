use blockscope_entity::{EntityCatalog, ModelPart, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

const RELEASES: [i32; 16] = [
    3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554, 4556,
];

fn sample(species: &str, age: i32) -> Entity {
    let mut data = NbtCompound::default();
    data.insert("Age".into(), NbtValue::Int(age));
    Entity {
        id: format!("minecraft:{species}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn saddle(entity: &mut Entity, version: i32) {
    let mut stack = NbtCompound::default();
    stack.insert("id".into(), NbtValue::String("minecraft:saddle".into()));
    if version >= 4325 {
        let mut equipment = NbtCompound::default();
        equipment.insert("saddle".into(), NbtValue::Compound(stack));
        entity
            .data
            .insert("equipment".into(), NbtValue::Compound(equipment));
    } else if entity.id == "minecraft:camel" {
        if version < 3837 {
            stack.insert("Count".into(), NbtValue::Byte(1));
        }
        entity
            .data
            .insert("SaddleItem".into(), NbtValue::Compound(stack));
    } else {
        entity.data.insert("Saddle".into(), NbtValue::Byte(1));
    }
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
    find(parts, name).unwrap_or_else(|| panic!("missing {name}"))
}

#[test]
fn camel_and_strider_use_native_body_atlases_in_each_audited_release() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in RELEASES {
        for (species, atlas) in [("camel", [128, 128]), ("strider", [64, 128])] {
            for age in [0, -24000] {
                let resolved = catalog.resolve(&sample(species, age), version);
                assert!(!resolved.version_fallback, "{species} {version}");
                assert!(!resolved.variant_fallback, "{species} {version}");
                let ResolvedModel::Parts { family } = resolved.model else {
                    panic!("{species} must resolve a part model");
                };
                let VariantModel::Parts(model) = &resolved.variant.model else {
                    panic!("{species} must resolve a part variant");
                };
                assert_eq!(family.texture_size, atlas);
                assert_eq!(model.textures[0], format!("entity/{species}/{species}"));
                if age < 0 {
                    let (scale, pivot_y) = match species {
                        "camel" if version < 4080 => (0.45, 10.7925),
                        "camel" => (0.45, 10.7912),
                        "strider" if version < 4189 => (0.5, 12.0),
                        _ => (0.5, 11.992),
                    };
                    let root = part(&family.parts, "__jar_root__");
                    assert_eq!(root.scale, [scale; 3], "{species} {version}");
                    assert_eq!(root.pivot[1], pivot_y, "{species} {version}");
                }
            }
        }
    }
}

#[test]
fn camel_reloads_the_settled_sit_pose_and_shows_reins_only_when_ridden() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3578, 4080, 4325, 4556] {
        let mut camel = sample("camel", -24000);
        camel.data.insert("LastPoseTick".into(), NbtValue::Long(-1));
        saddle(&mut camel, version);
        let resolved = catalog.resolve(&camel, version);
        let ResolvedModel::Parts { family } = resolved.model else {
            panic!("camel parts");
        };
        let standing = catalog.resolve(&sample("camel", -24000), version);
        let ResolvedModel::Parts {
            family: standing_family,
        } = standing.model
        else {
            panic!("standing camel parts");
        };
        let body_drop =
            part(&standing_family.parts, "body").pivot[1] - part(&family.parts, "body").pivot[1];
        assert!((body_drop - 19.9).abs() < 1e-5);
        assert_eq!(part(&family.parts, "tail").rotation[0], -50.0);
        assert_eq!(part(&family.parts, "left_front_leg").rotation[0], 90.0);
        let name = if version < 4325 {
            "reins"
        } else {
            "animal_saddle_reins"
        };
        let reins = part(&family.parts, name);
        let visibility = reins.visible_when.as_ref().unwrap();
        assert!(!visibility.evaluate(&camel));
        camel.data.insert(
            "Passengers".into(),
            NbtValue::List(NbtList::new(
                NbtTagType::Compound,
                vec![NbtValue::Compound(NbtCompound::default())],
            )),
        );
        assert!(visibility.evaluate(&camel));
    }
}

#[test]
fn camel_clamps_static_head_pitch_in_each_audited_release() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in RELEASES {
        for (age, sitting) in [(0, false), (-24000, true)] {
            let mut camel = sample("camel", age);
            if sitting {
                camel.data.insert("LastPoseTick".into(), NbtValue::Long(-1));
            }
            let pitches = [-70.0, 12.0, 70.0].map(|pitch| {
                camel.rotation = [37.0, pitch];
                let resolved = catalog.resolve(&camel, version);
                assert!(!resolved.version_fallback);
                assert_eq!(resolved.pose.head_part.as_deref(), Some("head"));
                assert_eq!(resolved.pose.yaw, 37.0);
                resolved.pose.pitch
            });
            assert_eq!(pitches, [-25.0, 12.0, 45.0], "{version}, age {age}");
        }
    }
}

#[test]
fn strider_baby_saddle_uses_the_equipment_slot_after_the_sprite_moves() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, texture) in [
        (4189, "entity/strider/strider_saddle"),
        (4325, "entity/equipment/strider_saddle/saddle"),
    ] {
        let mut strider = sample("strider", -24000);
        strider.data.insert("Saddle".into(), NbtValue::Byte(1));
        let resolved = catalog.resolve(&strider, version);
        let ResolvedModel::Parts { family } = resolved.model else {
            panic!("strider parts");
        };
        let VariantModel::Parts(model) = &resolved.variant.model else {
            panic!("strider variant");
        };
        assert_eq!(model.textures.get(1).map(String::as_str), Some(texture));
        let layer = part(&family.parts, "animal_saddle_body");
        let visibility = layer.visible_when.as_ref().unwrap();
        assert_eq!(visibility.evaluate(&strider), version < 4325);
        saddle(&mut strider, version);
        assert!(visibility.evaluate(&strider));
        assert_eq!(layer.boxes[0].texture, 1);
    }
}
