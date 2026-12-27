use blockscope_entity::{
    AttachmentKind, EntityCatalog, ModelFamily, ModelPart, NbtPath, ResolvedEntity, ResolvedModel,
    VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

fn entity(id: &str, data: NbtCompound, rotation: [f32; 2]) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [0.0, 0.0, 0.0],
        rotation,
        motion: None,
        data,
    }
}

fn empty() -> NbtCompound {
    NbtCompound::default()
}

fn byte(data: &mut NbtCompound, key: &str, value: i8) {
    data.insert(key.to_string(), NbtValue::Byte(value));
}

fn family(resolved: &ResolvedEntity) -> std::sync::Arc<ModelFamily> {
    match &resolved.model {
        ResolvedModel::Parts { family } => family.clone(),
        _ => panic!("expected parts model for {}", resolved.entity_type.id),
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

#[test]
fn armor_stand_uses_the_exact_26_2_geometry() {
    let catalog = EntityCatalog::builtin().unwrap();
    let resolved = catalog.resolve(&entity("minecraft:armor_stand", empty(), [0.0, 0.0]), 4903);
    let family = family(&resolved);

    assert_eq!(family.id, "armor_stand_exact");
    assert_eq!(family.texture_size, [64, 64]);
    assert_eq!(parts(&resolved).textures, ["entity/armorstand/armorstand"]);

    let head = part(&family, "head");
    assert_close(head.pivot, [0.0, 23.0, 0.0], "head pivot");
    assert_eq!(head.boxes[0].from, [-1.0, 23.0, -1.0]);
    assert_eq!(head.boxes[0].to, [1.0, 30.0, 1.0]);

    let body = part(&family, "body");
    assert_close(body.pivot, [0.0, 24.0, 0.0], "body pivot");
    assert_eq!(body.boxes[0].from, [-6.0, 21.0, -1.5]);
    assert_eq!(body.boxes[0].to, [6.0, 24.0, 1.5]);

    let base = part(&family, "base");
    assert_eq!(base.boxes[0].from, [-6.0, 0.0, -6.0]);
    assert_eq!(base.boxes[0].to, [6.0, 1.0, 6.0]);

    let right_arm = part(&family, "right_arm");
    assert_close(right_arm.pivot, [-5.0, 22.0, 0.0], "right arm pivot");
    assert_eq!(right_arm.boxes[0].from, [-7.0, 12.0, -1.0]);
    assert_eq!(right_arm.boxes[0].to, [-5.0, 24.0, 1.0]);

    assert!(part(&family, "right_body_stick").boxes[0].to[1] == 21.0);
    assert!(part(&family, "shoulder_stick").boxes[0].to[1] == 14.0);
}

#[test]
fn small_armor_stand_bakes_its_per_part_scale() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut data = NbtCompound::default();
    byte(&mut data, "Small", 1);
    let resolved = catalog.resolve(&entity("minecraft:armor_stand", data, [0.0, 0.0]), 4903);
    let family = family(&resolved);

    assert_eq!(resolved.variant.id, "small");
    assert_eq!(family.id, "armor_stand_small_exact");
    assert_eq!(resolved.pose.scale, 1.0);

    let head = part(&family, "head");
    assert_close(head.pivot, [0.0, 11.25, 0.0], "small head pivot");
    assert_eq!(head.scale, [0.75; 3]);
    // Cuboids retain original unwrap dimensions; local scale supplies geometry.
    assert_eq!(head.boxes[0].to[1] - head.boxes[0].from[1], 7.0);
    let transformed_top = head.pivot[1] + (head.boxes[0].to[1] - head.pivot[1]) * head.scale[1];
    assert!((transformed_top - 16.5).abs() < 1e-4);

    let base = part(&family, "base");
    assert_eq!(base.scale, [0.5; 3]);
    assert_eq!(base.boxes[0].to[0] - base.boxes[0].from[0], 12.0);
    assert!(family.all_part_names().iter().all(|name| *name != "hat"));
}

#[test]
fn armor_stand_body_pose_drives_the_decorative_sticks() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut pose = NbtCompound::default();
    pose.insert(
        "Body".to_string(),
        NbtValue::List(blockscope_nbt::NbtList::new(
            blockscope_nbt::NbtTagType::Float,
            vec![
                NbtValue::Float(1.0),
                NbtValue::Float(2.0),
                NbtValue::Float(3.0),
            ],
        )),
    );
    let mut data = NbtCompound::default();
    data.insert("Pose".to_string(), NbtValue::Compound(pose));
    let resolved = catalog.resolve(&entity("minecraft:armor_stand", data, [0.0, 0.0]), 4903);

    assert_eq!(
        resolved.pose.part_rotations.get("right_body_stick"),
        Some(&[-1.0, 2.0, -3.0])
    );
    assert_eq!(
        resolved.pose.part_rotations.get("left_body_stick"),
        Some(&[-1.0, 2.0, -3.0])
    );
    assert_eq!(
        resolved.pose.part_rotations.get("shoulder_stick"),
        Some(&[-1.0, 2.0, -3.0])
    );
}

#[test]
fn boats_share_the_26_2_hull_and_wood_textures() {
    let catalog = EntityCatalog::builtin().unwrap();
    let boats = [
        ("acacia_boat", "acacia"),
        ("birch_boat", "birch"),
        ("cherry_boat", "cherry"),
        ("dark_oak_boat", "dark_oak"),
        ("jungle_boat", "jungle"),
        ("mangrove_boat", "mangrove"),
        ("oak_boat", "oak"),
        ("pale_oak_boat", "pale_oak"),
        ("spruce_boat", "spruce"),
        ("bamboo_raft", "bamboo"),
    ];
    for (entity_id, texture) in boats {
        let resolved = catalog.resolve(
            &entity(&format!("minecraft:{entity_id}"), empty(), [0.0, 0.0]),
            4903,
        );
        assert!(resolved.known, "{entity_id}");
        // Bamboo has a distinct baked raft floor, not the wooden boat hull.
        let expected = if texture == "bamboo" { "raft" } else { "boat" };
        assert_eq!(family(&resolved).id, expected, "{entity_id}");
        assert_eq!(
            parts(&resolved).textures,
            [format!("entity/boat/{texture}")],
            "{entity_id}"
        );
        assert_eq!(resolved.dimensions.width, 1.375, "{entity_id}");
        assert_eq!(resolved.dimensions.height, 0.5625, "{entity_id}");
    }

    let resolved = catalog.resolve(&entity("minecraft:oak_boat", empty(), [0.0, 0.0]), 4903);
    let family = family(&resolved);
    let root = part(&family, "root");
    assert_close(root.rotation, [0.0, -90.0, 0.0], "boat root rotation");
    let left = part(&family, "left");
    assert_close(left.pivot, [0.0, 2.0, 9.0], "boat left pivot");
    assert_eq!(left.boxes[0].from, [-14.0, 3.0, 8.0]);
    assert_eq!(left.boxes[0].to, [14.0, 9.0, 10.0]);
}

#[test]
fn chest_boats_share_the_26_2_chest_hull() {
    let catalog = EntityCatalog::builtin().unwrap();
    let boats = [
        ("acacia_chest_boat", "acacia"),
        ("birch_chest_boat", "birch"),
        ("cherry_chest_boat", "cherry"),
        ("dark_oak_chest_boat", "dark_oak"),
        ("jungle_chest_boat", "jungle"),
        ("mangrove_chest_boat", "mangrove"),
        ("oak_chest_boat", "oak"),
        ("pale_oak_chest_boat", "pale_oak"),
        ("spruce_chest_boat", "spruce"),
        ("bamboo_chest_raft", "bamboo"),
    ];
    for (entity_id, texture) in boats {
        let resolved = catalog.resolve(
            &entity(&format!("minecraft:{entity_id}"), empty(), [0.0, 0.0]),
            4903,
        );
        assert!(resolved.known, "{entity_id}");
        let expected = if texture == "bamboo" {
            "chest_raft"
        } else {
            "chest_boat"
        };
        assert_eq!(family(&resolved).id, expected, "{entity_id}");
        assert_eq!(
            parts(&resolved).textures,
            [format!("entity/chest_boat/{texture}")],
            "{entity_id}"
        );
    }

    let resolved = catalog.resolve(
        &entity("minecraft:oak_chest_boat", empty(), [0.0, 0.0]),
        4903,
    );
    let family = family(&resolved);
    assert!(family.all_part_names().contains(&"chest_bottom"));
    assert!(family.all_part_names().contains(&"chest_lid"));
    assert!(family.all_part_names().contains(&"chest_lock"));
}

#[test]
fn poplar_boats_select_their_vanilla_models_only_at_26_3() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (id, model, texture_size) in [
        ("minecraft:poplar_boat", "boat", [128, 64]),
        ("minecraft:poplar_chest_boat", "chest_boat", [128, 128]),
    ] {
        let boat = entity(id, empty(), [0.0, 0.0]);
        let resolved = catalog.resolve(&boat, 5023);
        assert!(resolved.known, "{id} at 26.3");
        assert!(!resolved.version_fallback, "{id} at 26.3");
        assert!(!resolved.variant_fallback, "{id} at 26.3");
        assert!(!resolved.variant.reviewed, "{id}");

        let family = family(&resolved);
        assert_eq!(family.id, model, "{id}");
        assert_eq!(family.texture_size, texture_size, "{id}");
        assert_eq!(
            parts(&resolved).textures,
            [format!("entity/{model}/poplar")]
        );
        assert_eq!(resolved.dimensions.width, 1.375, "{id}");
        assert_eq!(resolved.dimensions.height, 0.5625, "{id}");

        for version in [4903, 5022, 5024] {
            assert!(
                catalog.resolve(&boat, version).version_fallback,
                "{id} at {version}"
            );
        }
    }
}

#[test]
fn minecarts_share_the_26_2_frame() {
    let catalog = EntityCatalog::builtin().unwrap();
    for entity_id in [
        "minecart",
        "chest_minecart",
        "furnace_minecart",
        "tnt_minecart",
        "hopper_minecart",
        "spawner_minecart",
        "command_block_minecart",
    ] {
        let resolved = catalog.resolve(
            &entity(&format!("minecraft:{entity_id}"), empty(), [0.0, 0.0]),
            4903,
        );
        assert!(resolved.known, "{entity_id}");
        assert_eq!(family(&resolved).id, "minecart", "{entity_id}");
        assert_eq!(
            parts(&resolved).textures,
            ["entity/minecart/minecart"],
            "{entity_id}"
        );
        assert_eq!(resolved.dimensions.width, 0.98, "{entity_id}");
        assert_eq!(resolved.dimensions.height, 0.7, "{entity_id}");
    }

    let resolved = catalog.resolve(&entity("minecraft:minecart", empty(), [0.0, 0.0]), 4903);
    let family = family(&resolved);
    assert_close(
        part(&family, "root").rotation,
        [0.0, 0.0, 0.0],
        "minecart root rotation",
    );
    let left = part(&family, "left");
    assert_close(left.pivot, [0.0, 2.0, -7.0], "minecart left pivot");
    assert_eq!(left.boxes[0].from, [-8.0, 3.0, -8.0]);
    assert_eq!(left.boxes[0].to, [8.0, 11.0, -6.0]);
}

#[test]
fn arrows_and_trident_keep_projectile_geometry_centered() {
    let catalog = EntityCatalog::builtin().unwrap();

    let arrow = catalog.resolve(&entity("minecraft:arrow", empty(), [0.0, 0.0]), 4903);
    assert_eq!(family(&arrow).id, "arrow");
    assert_eq!(parts(&arrow).textures, ["entity/projectiles/arrow"]);
    let arrow_family = family(&arrow);
    let cross = part(&arrow_family, "cross_1");
    assert!((cross.rotation[0] - 45.0).abs() < 1e-4);
    assert_eq!(part(&arrow_family, "root").scale, [0.9; 3]);
    assert_eq!(cross.scale, [1.0, 0.8, 1.0]);
    assert_eq!(cross.boxes[0].from, [-12.0, -2.5, 0.0]);
    assert_eq!(cross.boxes[0].to, [4.0, 2.5, 0.0]);
    // Keep five unwrapped UV pixels while reproducing four geometric pixels.
    assert!((cross.boxes[0].from[0] * 0.9 + 10.8).abs() < 1e-4);
    assert!((cross.boxes[0].to[1] * cross.scale[1] * 0.9 - 1.8).abs() < 1e-4);
    assert!(cross.boxes[0].from[1] < 0.0 && cross.boxes[0].to[1] > 0.0);

    let spectral = catalog.resolve(
        &entity("minecraft:spectral_arrow", empty(), [0.0, 0.0]),
        4903,
    );
    assert_eq!(family(&spectral).id, "arrow");
    assert_eq!(
        parts(&spectral).textures,
        ["entity/projectiles/arrow_spectral"]
    );

    let trident = catalog.resolve(&entity("minecraft:trident", empty(), [0.0, 0.0]), 4903);
    assert_eq!(family(&trident).id, "trident");
    assert_eq!(parts(&trident).textures, ["entity/trident/trident"]);
    let trident_family = family(&trident);
    let pole = part(&trident_family, "pole");
    assert_eq!(pole.boxes[0].from, [-0.5, 2.0, -0.5]);
    assert_eq!(pole.boxes[0].to, [0.5, 27.0, 0.5]);
}

#[test]
fn thrown_projectiles_resolve_item_variants() {
    let catalog = EntityCatalog::builtin().unwrap();
    for entity_id in [
        "snowball",
        "egg",
        "ender_pearl",
        "eye_of_ender",
        "experience_bottle",
        "splash_potion",
        "lingering_potion",
        "fireball",
        "small_fireball",
    ] {
        let resolved = catalog.resolve(
            &entity(&format!("minecraft:{entity_id}"), empty(), [0.0, 0.0]),
            4903,
        );
        assert!(resolved.known, "{entity_id}");
        assert_eq!(resolved.variant.model_kind(), "item", "{entity_id}");
        match &resolved.variant.model {
            VariantModel::Item(item) => {
                assert!(
                    item.stack.get(&empty()).is_none(),
                    "{entity_id} should read its saved item"
                );
                let mut data = NbtCompound::default();
                let mut stack = NbtCompound::default();
                stack.insert(
                    "id".to_string(),
                    NbtValue::String("minecraft:stick".to_string()),
                );
                data.insert("Item".to_string(), NbtValue::Compound(stack));
                assert!(item.stack.get(&data).is_some(), "{entity_id}");
            }
            _ => panic!("expected item variant for {entity_id}"),
        }
    }

    let fireball = catalog.resolve(&entity("minecraft:fireball", empty(), [0.0, 0.0]), 4903);
    match &fireball.variant.model {
        VariantModel::Item(item) => assert_eq!(item.transform.scale, [3.0, 3.0, 3.0]),
        _ => panic!("expected item variant"),
    }
    let small_fireball = catalog.resolve(
        &entity("minecraft:small_fireball", empty(), [0.0, 0.0]),
        4903,
    );
    match &small_fireball.variant.model {
        VariantModel::Item(item) => assert_eq!(item.transform.scale, [0.75, 0.75, 0.75]),
        _ => panic!("expected item variant"),
    }

    let firework = catalog.resolve(
        &entity("minecraft:firework_rocket", empty(), [0.0, 0.0]),
        4903,
    );
    assert_eq!(firework.variant.model_kind(), "item");
    match &firework.variant.model {
        VariantModel::Item(item) => {
            let mut data = NbtCompound::default();
            let mut stack = NbtCompound::default();
            stack.insert(
                "id".to_string(),
                NbtValue::String("minecraft:firework_rocket".to_string()),
            );
            data.insert("FireworksItem".to_string(), NbtValue::Compound(stack));
            assert!(item.stack.get(&data).is_some());
        }
        _ => panic!("expected item variant"),
    }
}

#[test]
fn tnt_uses_the_saved_block_state_and_vanilla_default() {
    let catalog = EntityCatalog::builtin().unwrap();
    let resolved = catalog.resolve(&entity("minecraft:tnt", empty(), [0.0, 0.0]), 4903);
    assert_eq!(resolved.variant.model_kind(), "block");
    match &resolved.variant.model {
        VariantModel::Block(block) => {
            assert_eq!(block.default_state.as_deref(), Some("minecraft:tnt"));
            assert!(
                block.state.get(&empty()).is_none(),
                "the saved path must stay distinct from the vanilla fallback"
            );

            let mut data = NbtCompound::default();
            let mut state = NbtCompound::default();
            state.insert(
                "Name".to_string(),
                NbtValue::String("minecraft:chest".to_string()),
            );
            state.insert(
                "Properties".to_string(),
                NbtValue::Compound({
                    let mut properties = NbtCompound::default();
                    properties.insert("facing".to_string(), NbtValue::String("south".to_string()));
                    properties
                }),
            );
            data.insert("block_state".to_string(), NbtValue::Compound(state));
            assert!(block.state.get(&data).is_some());
        }
        _ => panic!("expected block variant"),
    }
}

#[test]
fn payload_minecarts_carry_the_26_2_display_block_contract() {
    let catalog = EntityCatalog::builtin().unwrap();
    let cases = [
        (
            "chest_minecart",
            "minecraft:chest[facing=north,type=single,waterlogged=false]",
            8,
        ),
        (
            "furnace_minecart",
            "minecraft:furnace[facing=north,lit=false]",
            6,
        ),
        (
            "hopper_minecart",
            "minecraft:hopper[enabled=true,facing=down]",
            1,
        ),
        ("tnt_minecart", "minecraft:tnt[unstable=false]", 6),
        ("spawner_minecart", "minecraft:spawner", 6),
        (
            "command_block_minecart",
            "minecraft:command_block[conditional=false,facing=north]",
            6,
        ),
    ];

    for (entity_id, default_state, default_offset) in cases {
        let id = format!("minecraft:{entity_id}");
        let resolved = catalog.resolve(&entity(&id, empty(), [0.0, 0.0]), 4903);
        assert!(resolved.known, "{entity_id}");
        assert_eq!(family(&resolved).id, "minecart", "{entity_id}");
        let parts = parts(&resolved);
        assert_eq!(parts.attachments.len(), 1, "{entity_id}");

        let attachment = &parts.attachments[0];
        assert_eq!(attachment.kind, AttachmentKind::Block, "{entity_id}");
        assert_eq!(
            attachment.source,
            NbtPath::parse("DisplayState").unwrap(),
            "{entity_id}"
        );
        assert_eq!(
            attachment.default_state.as_deref(),
            Some(default_state),
            "{entity_id}"
        );
        let offset = attachment
            .display_offset
            .as_ref()
            .unwrap_or_else(|| panic!("{entity_id} needs a DisplayOffset source"));
        assert_eq!(offset.source, NbtPath::parse("DisplayOffset").unwrap());
        assert_eq!(offset.default, default_offset, "{entity_id}");
        assert!(!attachment.centered, "{entity_id} payload is not centered");
        assert_eq!(
            attachment.transform.translation,
            [-8.0, -8.0, 8.0],
            "{entity_id} translation is in sixteenths"
        );
        assert_eq!(attachment.transform.rotation, [0.0, 90.0, 0.0]);
        assert_eq!(attachment.transform.scale, [0.75; 3]);

        let mut data = NbtCompound::default();
        data.insert(
            "DisplayState".to_string(),
            NbtValue::String("minecraft:chest[facing=south]".to_string()),
        );
        data.insert("DisplayOffset".to_string(), NbtValue::Int(12));
        assert!(attachment.source.get(&data).is_some(), "{entity_id}");
        assert_eq!(
            offset.source.get(&data),
            Some(&NbtValue::Int(12)),
            "{entity_id}"
        );
    }

    let empty_cart = entity("minecraft:minecart", empty(), [0.0, 0.0]);
    let plain = catalog.resolve(&empty_cart, 4903);
    let [attachment] = parts(&plain).attachments.as_slice() else {
        panic!("ordinary minecarts need a saved display block attachment");
    };
    assert!(attachment.default_state.is_none());
    assert!(!attachment.when.as_ref().unwrap().evaluate(&empty_cart));
}

#[test]
fn glow_item_frame_keeps_the_item_frame_variant_and_saved_stack() {
    let catalog = EntityCatalog::builtin().unwrap();
    let resolved = catalog.resolve(
        &entity("minecraft:glow_item_frame", empty(), [0.0, 0.0]),
        4903,
    );
    assert_eq!(resolved.variant.model_kind(), "item");
    assert_eq!(resolved.dimensions.width, 0.5);
    assert_eq!(resolved.dimensions.height, 0.5);

    match &resolved.variant.model {
        VariantModel::Item(item) => {
            assert_eq!(item.stack, NbtPath::parse("Item").unwrap());
            let mut stack = NbtCompound::default();
            stack.insert(
                "id".to_string(),
                NbtValue::String("minecraft:diamond".to_string()),
            );
            let mut data = NbtCompound::default();
            data.insert("Item".to_string(), NbtValue::Compound(stack));
            assert!(item.stack.get(&data).is_some());
        }
        _ => panic!("expected item variant"),
    }
}

#[test]
fn billboard_misc_entities_keep_their_textures_and_sizes() {
    let catalog = EntityCatalog::builtin().unwrap();

    let dragon = catalog.resolve(
        &entity("minecraft:dragon_fireball", empty(), [0.0, 0.0]),
        4903,
    );
    assert_eq!(dragon.variant.model_kind(), "billboard");
    match &dragon.variant.model {
        VariantModel::Billboard(billboard) => {
            assert_eq!(billboard.texture, "entity/enderdragon/dragon_fireball");
            assert_eq!(billboard.size, [2.0, 2.0]);
        }
        _ => panic!("expected billboard variant"),
    }

    let hook = catalog.resolve(
        &entity("minecraft:fishing_bobber", empty(), [0.0, 0.0]),
        4903,
    );
    assert_eq!(hook.variant.model_kind(), "billboard");
    match &hook.variant.model {
        VariantModel::Billboard(billboard) => {
            assert_eq!(billboard.texture, "entity/fishing/fishing_hook");
            assert_eq!(billboard.size, [0.5, 0.5]);
        }
        _ => panic!("expected billboard variant"),
    }
}

#[test]
fn wither_skull_selects_the_dangerous_texture() {
    let catalog = EntityCatalog::builtin().unwrap();

    let normal = catalog.resolve(&entity("minecraft:wither_skull", empty(), [0.0, 0.0]), 4903);
    assert_eq!(normal.variant.id, "default");
    assert_eq!(family(&normal).id, "wither_skull");
    assert_eq!(parts(&normal).textures, ["entity/wither/wither"]);
    assert_eq!(normal.dimensions.width, 0.3125);

    let mut data = NbtCompound::default();
    byte(&mut data, "dangerous", 1);
    let dangerous = catalog.resolve(&entity("minecraft:wither_skull", data, [0.0, 0.0]), 4903);
    assert_eq!(dangerous.variant.id, "dangerous");
    assert_eq!(
        parts(&dangerous).textures,
        ["entity/wither/wither_invulnerable"]
    );
}

#[test]
fn evoker_fangs_use_the_26_2_model() {
    let catalog = EntityCatalog::builtin().unwrap();
    let resolved = catalog.resolve(&entity("minecraft:evoker_fangs", empty(), [0.0, 0.0]), 4903);
    let family = family(&resolved);
    assert_eq!(family.id, "evoker_fangs");
    assert_eq!(parts(&resolved).textures, ["entity/illager/evoker_fangs"]);
    let base = part(&family, "base");
    assert_eq!(base.boxes[0].from, [-5.0, -12.0, -5.0]);
    assert_eq!(base.boxes[0].to, [5.0, 0.0, 5.0]);
    assert!((part(&family, "lower_jaw").rotation[2] + 243.0).abs() < 1e-4);
}

#[test]
fn invisible_misc_entities_use_the_empty_parts_family() {
    let catalog = EntityCatalog::builtin().unwrap();
    let cases = [
        ("minecraft:lightning_bolt", 0.0, 0.0),
        ("minecraft:area_effect_cloud", 6.0, 0.5),
        ("minecraft:marker", 0.0, 0.0),
        ("minecraft:interaction", 1.0, 1.0),
    ];
    for (entity_id, width, height) in cases {
        let resolved = catalog.resolve(&entity(entity_id, empty(), [0.0, 0.0]), 4903);
        assert!(resolved.known, "{entity_id}");
        assert_eq!(resolved.variant.model_kind(), "parts", "{entity_id}");
        assert_eq!(family(&resolved).id, "invisible", "{entity_id}");
        assert_eq!(resolved.dimensions.width, width, "{entity_id}");
        assert_eq!(resolved.dimensions.height, height, "{entity_id}");
        assert!(
            family(&resolved)
                .parts
                .iter()
                .all(|part| part.boxes.is_empty()),
            "{entity_id} must not render static geometry"
        );
    }
}

#[test]
fn existing_misc_entries_keep_their_model_kinds() {
    let catalog = EntityCatalog::builtin().unwrap();
    let cases = [
        ("minecraft:item_frame", "item"),
        ("minecraft:glow_item_frame", "item"),
        ("minecraft:item", "item"),
        ("minecraft:falling_block", "block"),
        ("minecraft:experience_orb", "billboard"),
        ("minecraft:painting", "painting"),
        ("minecraft:item_display", "display"),
        ("minecraft:block_display", "display"),
        ("minecraft:text_display", "display"),
        ("minecraft:leash_knot", "parts"),
        ("minecraft:armor_stand", "parts"),
        ("minecraft:giant", "parts"),
        ("minecraft:mannequin", "parts"),
    ];
    for (entity_id, expected) in cases {
        let resolved = catalog.resolve(&entity(entity_id, empty(), [0.0, 0.0]), 4903);
        assert!(resolved.known, "{entity_id}");
        assert_eq!(
            resolved.variant.model_kind(),
            expected,
            "{entity_id} model kind"
        );
    }
}

#[test]
fn boat_and_pale_oak_versions_start_at_the_right_data_version() {
    let catalog = EntityCatalog::builtin().unwrap();
    let pale_oak = catalog.resolve(
        &entity("minecraft:pale_oak_boat", empty(), [0.0, 0.0]),
        4189,
    );
    assert!(!pale_oak.version_fallback);

    let older = catalog.resolve(
        &entity("minecraft:pale_oak_boat", empty(), [0.0, 0.0]),
        3953,
    );
    assert!(older.version_fallback);
}
