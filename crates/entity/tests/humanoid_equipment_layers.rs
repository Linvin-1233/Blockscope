use blockscope_entity::{
    AttachmentKind, EntityCatalog, ResolvedEntity, ResolvedModel, VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

fn compound(entries: impl IntoIterator<Item = (&'static str, NbtValue)>) -> NbtCompound {
    NbtCompound {
        entries: entries.into_iter().map(|(k, v)| (k.into(), v)).collect(),
    }
}

fn string(value: &str) -> NbtValue {
    NbtValue::String(value.into())
}

fn stack(id: &str, components: Option<NbtCompound>) -> NbtValue {
    let mut stack = compound([
        ("id", string(id)),
        ("Count", NbtValue::Byte(1)),
        ("count", NbtValue::Int(1)),
    ]);
    if let Some(components) = components {
        stack.insert("components".into(), NbtValue::Compound(components));
    }
    NbtValue::Compound(stack)
}

fn equippable(slot: &str, key: &'static str, asset: &str) -> NbtCompound {
    compound([(
        "minecraft:equippable",
        NbtValue::Compound(compound([("slot", string(slot)), (key, string(asset))])),
    )])
}

fn resolve(id: &str, version: i32, head: NbtValue, chest: NbtValue, small: bool) -> ResolvedEntity {
    resolve_with_age(id, version, head, chest, small, false)
}

fn resolve_with_age(
    id: &str,
    version: i32,
    head: NbtValue,
    chest: NbtValue,
    small: bool,
    baby: bool,
) -> ResolvedEntity {
    let equipped = if version >= 4325 {
        (
            "equipment",
            NbtValue::Compound(compound([("head", head), ("chest", chest)])),
        )
    } else {
        (
            "ArmorItems",
            NbtValue::List(NbtList::new(
                NbtTagType::Compound,
                vec![empty_stack(), empty_stack(), chest, head],
            )),
        )
    };
    let data = compound([
        equipped,
        ("Small", NbtValue::Byte(i8::from(small))),
        ("IsBaby", NbtValue::Byte(i8::from(baby))),
        ("Invisible", NbtValue::Byte(1)),
        (
            "Pose",
            NbtValue::Compound(compound([(
                "Head",
                NbtValue::List(NbtList::new(
                    NbtTagType::Float,
                    [30.0, 45.0, 15.0]
                        .into_iter()
                        .map(NbtValue::Float)
                        .collect(),
                )),
            )])),
        ),
    ]);
    let entity = Entity {
        id: format!("minecraft:{id}"),
        data,
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
    };
    EntityCatalog::builtin().unwrap().resolve(&entity, version)
}

fn empty_stack() -> NbtValue {
    NbtValue::Compound(NbtCompound::default())
}

fn model(resolved: &ResolvedEntity) -> &blockscope_entity::PartsVariant {
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts required");
    };
    parts
}

#[test]
fn saved_equippable_selects_diamond_helmet_with_the_release_field() {
    for (version, field) in [
        (4080, "model"),
        (4082, "model"),
        (4189, "asset_id"),
        (5023, "asset_id"),
    ] {
        let head = stack(
            "minecraft:iron_helmet",
            Some(equippable("head", field, "minecraft:diamond")),
        );
        let resolved = resolve("skeleton", version, head, empty_stack(), false);
        assert_eq!(
            model(&resolved).textures,
            [
                "entity/skeleton/skeleton",
                "entity/equipment/humanoid/diamond"
            ],
            "{version}"
        );
    }
}

#[test]
fn an_explicit_equippable_never_falls_back_to_the_item_default() {
    for patch in [
        equippable("chest", "asset_id", "minecraft:diamond"),
        equippable("head", "model", "minecraft:diamond"),
        equippable("head", "asset_id", "example:unverified"),
        compound([(
            "!minecraft:equippable",
            NbtValue::Compound(NbtCompound::default()),
        )]),
    ] {
        let head = stack("minecraft:iron_helmet", Some(patch));
        let resolved = resolve("skeleton", 4325, head, empty_stack(), false);
        assert_eq!(model(&resolved).textures, ["entity/skeleton/skeleton"]);
    }
    let head = stack("minecraft:iron_helmet", None);
    let resolved = resolve("skeleton", 4325, head, empty_stack(), false);
    assert_eq!(
        model(&resolved).textures,
        ["entity/skeleton/skeleton", "entity/equipment/humanoid/iron"]
    );
}

#[test]
fn an_invisible_armor_stand_keeps_the_pumpkin_on_its_posed_head() {
    for (version, small) in [
        (3465, false),
        (3955, true),
        (4080, true),
        (4325, false),
        (5023, true),
    ] {
        let pumpkin = stack("minecraft:carved_pumpkin", None);
        let resolved = resolve(
            "armor_stand",
            version,
            pumpkin.clone(),
            empty_stack(),
            small,
        );
        assert!(resolved.pose.body_hidden);
        let resolved_model = model(&resolved);
        let [head] = resolved_model.attachments.as_slice() else {
            panic!("one pumpkin attachment at {version}");
        };
        assert_eq!(head.kind, AttachmentKind::Block);
        assert_eq!(
            head.source.to_string(),
            if version >= 4325 {
                "equipment.head"
            } else {
                "ArmorItems[3]"
            }
        );
        assert_eq!(
            head.fixed_state.as_deref(),
            Some("minecraft:carved_pumpkin[facing=north]")
        );
        let ResolvedModel::Parts { family } = &resolved.model else {
            panic!("parts required");
        };
        let part = family
            .parts
            .iter()
            .find(|part| Some(part.name.as_str()) == head.part.as_deref())
            .unwrap();
        let rotation = resolved
            .pose
            .part_rotations
            .get(&part.name)
            .copied()
            .unwrap_or(part.rotation);
        assert_eq!(rotation, [-30.0, 45.0, -15.0]);
        if small && version < 4080 {
            assert!((part.pivot[1] - 11.6).abs() < 1e-4);
            assert_eq!(part.scale, [0.7; 3]);
        } else if small {
            assert_eq!(part.pivot, [0.0, 11.25, 0.0]);
            assert_eq!(part.scale, [0.75; 3]);
        } else {
            assert_eq!(part.pivot, [0.0, 23.0, 0.0]);
        }
        let wrong_slot = resolve("armor_stand", version, empty_stack(), pumpkin, small);
        assert!(model(&wrong_slot).attachments.is_empty());
    }
}

#[test]
fn armor_stand_wings_use_the_versioned_layer_including_when_small_and_invisible() {
    for (version, small, y, texture) in [
        (3465, false, 24.0, "entity/elytra"),
        (3955, true, 12.0, "entity/elytra"),
        (4080, true, 11.992, "entity/equipment/wings/elytra"),
        (5023, true, 11.992, "entity/equipment/wings/elytra"),
    ] {
        let elytra = stack("minecraft:elytra", None);
        let resolved = resolve("armor_stand", version, empty_stack(), elytra.clone(), small);
        assert!(resolved.pose.body_hidden);
        assert_eq!(model(&resolved).textures[1..], [texture]);
        let ResolvedModel::Parts { family } = &resolved.model else {
            panic!("parts required");
        };
        let wings: Vec<_> = family
            .parts
            .iter()
            .filter(|part| part.name.ends_with("_wing"))
            .collect();
        assert_eq!(wings.len(), 2);
        assert_eq!(family.texture_sizes[&1], [64, 32]);
        for part in wings {
            assert!(part.name.starts_with("armor_"));
            assert!((part.pivot[1] - y).abs() < 1e-4);
            assert_eq!(part.pivot[2], 2.0);
            assert_eq!(part.scale, [if small { 0.5 } else { 1.0 }; 3]);
            assert_eq!(part.boxes[0].uv, [22.0, 0.0]);
            assert_eq!(part.boxes[0].inflate, 1.0);
        }
        let wrong_slot = resolve("armor_stand", version, elytra, empty_stack(), small);
        assert_eq!(model(&wrong_slot).textures, model(&resolved).textures[..1]);
    }
}

const WINGS: &str = "entity/equipment/wings/elytra";

#[test]
fn humanoid_mob_renderers_use_wings_for_both_direct_and_overridden_elytra() {
    for (version, key) in [(4080, "model"), (4903, "asset_id")] {
        for id in ["skeleton", "zombie", "piglin", "armor_stand"] {
            let bare = resolve(id, version, empty_stack(), empty_stack(), false);
            let chest_overridden = |asset| {
                stack(
                    "minecraft:iron_chestplate",
                    Some(equippable("chest", key, asset)),
                )
            };
            for chest in [
                stack("minecraft:elytra", None),
                chest_overridden("minecraft:elytra"),
            ] {
                let rendered = resolve(id, version, empty_stack(), chest, false);
                let appended = &model(&rendered).textures[model(&bare).textures.len()..];
                assert_eq!(appended, [WINGS], "{id} at {version}");
                let ResolvedModel::Parts { family } = &rendered.model else {
                    panic!("parts required");
                };
                assert_eq!(
                    family
                        .parts
                        .iter()
                        .filter(|part| part.name.ends_with("_wing"))
                        .count(),
                    2
                );
            }
            let diamond = resolve(
                id,
                version,
                empty_stack(),
                chest_overridden("minecraft:diamond"),
                false,
            );
            assert_eq!(
                model(&diamond).textures[model(&bare).textures.len()..],
                ["entity/equipment/humanoid/diamond"]
            );
        }
    }
}

#[test]
fn baby_humanoids_use_the_baby_wings_instead_of_rescaling_the_adult_uvs() {
    for (version, y, texture) in [
        (3465, 12.0, "entity/elytra"),
        (4080, 11.992, WINGS),
        (4903, 11.992, WINGS),
    ] {
        for id in ["zombie", "piglin"] {
            let baby = resolve_with_age(
                id,
                version,
                empty_stack(),
                stack("minecraft:elytra", None),
                false,
                true,
            );
            assert_eq!(baby.variant.id, "baby");
            let textures = &model(&baby).textures;
            assert_eq!(
                textures.last().map(String::as_str),
                Some(texture),
                "{id} at {version}"
            );
            let ResolvedModel::Parts { family } = &baby.model else {
                panic!("parts required");
            };
            let slot = textures.len() - 1;
            assert_eq!(family.texture_sizes[&slot], [64, 32]);
            let wing = family
                .parts
                .iter()
                .find(|part| part.name == "armor_chest_elytra_left_wing")
                .unwrap();
            assert_eq!(wing.pivot, [2.5, y, 2.0]);
            assert_eq!(wing.scale, [0.5; 3]);
            assert_eq!(wing.boxes[0].uv, [22.0, 0.0]);
            assert_eq!(wing.boxes[0].to[1] - wing.boxes[0].from[1], 20.0);
        }
    }
}

#[test]
fn legacy_wings_require_elytra_and_renderers_without_a_wings_layer_never_add_it() {
    let elytra = stack("minecraft:elytra", None);
    let old = resolve("skeleton", 3955, empty_stack(), elytra.clone(), false);
    assert_eq!(model(&old).textures[1..], ["entity/elytra"]);
    let patched = stack(
        "minecraft:iron_chestplate",
        Some(equippable("chest", "model", "minecraft:elytra")),
    );
    let old = resolve("skeleton", 3955, empty_stack(), patched, false);
    assert_eq!(model(&old).textures[1..], ["models/armor/iron_layer_1"]);
    for id in ["villager", "pillager", "giant"] {
        for version in [3465, 4903] {
            let bare = resolve(id, version, empty_stack(), empty_stack(), false);
            let chest = resolve(id, version, empty_stack(), elytra.clone(), false);
            assert_eq!(
                model(&chest).textures,
                model(&bare).textures,
                "{id} at {version}"
            );
        }
    }
}
