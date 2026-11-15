use blockscope_entity::{EntityCatalog, EntityState, ShulkerAttachFace, ShulkerState};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity};

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn resolve(id: &str, data: NbtCompound, data_version: i32) -> EntityState {
    EntityCatalog::builtin()
        .unwrap()
        .resolve(&entity(id, data), data_version)
        .state
}

#[test]
fn experience_orb_extracts_value_age_and_sprite_index() {
    let mut data = NbtCompound::default();
    data.insert("Value".to_string(), NbtValue::Short(7));
    data.insert("Age".to_string(), NbtValue::Short(42));

    let EntityState::ExperienceOrb(state) = resolve("minecraft:experience_orb", data, 3465) else {
        panic!("expected experience orb state");
    };
    assert_eq!(state.value, 7);
    assert_eq!(state.age, 42);
    assert_eq!(state.icon(), 2);
}

#[test]
fn experience_orb_sprite_thresholds_match_vanilla() {
    let cases = [
        (0, 0),
        (2, 0),
        (3, 1),
        (7, 2),
        (17, 3),
        (37, 4),
        (73, 5),
        (149, 6),
        (307, 7),
        (617, 8),
        (1237, 9),
        (2477, 10),
    ];
    for (value, icon) in cases {
        let mut data = NbtCompound::default();
        data.insert("Value".to_string(), NbtValue::Short(value));
        let EntityState::ExperienceOrb(state) = resolve("minecraft:experience_orb", data, 4903)
        else {
            panic!("expected experience orb state");
        };
        assert_eq!(state.icon(), icon, "value {value}");
    }
}

#[test]
fn interaction_saved_size_overrides_the_registry_hitbox() {
    let mut data = NbtCompound::default();
    data.insert("width".to_string(), NbtValue::Float(1.5));
    data.insert("height".to_string(), NbtValue::Float(2.5));
    data.insert("response".to_string(), NbtValue::Byte(1));

    let resolved = EntityCatalog::builtin()
        .unwrap()
        .resolve(&entity("minecraft:interaction", data), 3465);
    let EntityState::Interaction(state) = &resolved.state else {
        panic!("expected interaction state");
    };
    assert_eq!(state.width, 1.5);
    assert_eq!(state.height, 2.5);
    assert!(state.response);
    assert_eq!(resolved.dimensions.width, 1.5);
    assert_eq!(resolved.dimensions.height, 2.5);
}

#[test]
fn interaction_defaults_to_one_block_when_fields_are_absent() {
    let resolved = EntityCatalog::builtin().unwrap().resolve(
        &entity("minecraft:interaction", NbtCompound::default()),
        4903,
    );
    let EntityState::Interaction(state) = &resolved.state else {
        panic!("expected interaction state");
    };
    assert_eq!(state.width, 1.0);
    assert_eq!(state.height, 1.0);
    assert!(!state.response);
    assert_eq!(resolved.dimensions.width, 1.0);
    assert_eq!(resolved.dimensions.height, 1.0);
}

#[test]
fn furnace_minecart_fuel_controls_the_lit_display_state() {
    let mut data = NbtCompound::default();
    data.insert("Fuel".to_string(), NbtValue::Short(1));
    let state = resolve("minecraft:furnace_minecart", data, 3465);
    let EntityState::FurnaceMinecart(furnace) = &state else {
        panic!("expected furnace minecart state");
    };
    assert_eq!(furnace.fuel, 1);
    assert!(furnace.lit());
    let mut block = BlockStateKey::simple("minecraft:furnace");
    state.apply_block_state(&mut block);
    assert_eq!(
        block.properties.get("lit").map(String::as_str),
        Some("true")
    );

    let mut empty = NbtCompound::default();
    empty.insert("Fuel".to_string(), NbtValue::Short(0));
    let EntityState::FurnaceMinecart(state) = resolve("minecraft:furnace_minecart", empty, 4903)
    else {
        panic!("expected furnace minecart state");
    };
    assert!(!state.lit());
}

#[test]
fn shulker_state_extracts_attachment_and_peek_animation() {
    let mut data = NbtCompound::default();
    data.insert("AttachFace".to_string(), NbtValue::Byte(2));
    data.insert("Peek".to_string(), NbtValue::Byte(50));
    let state = resolve("minecraft:shulker", data, 3465);
    let EntityState::Shulker(shulker) = &state else {
        panic!("expected shulker state");
    };
    assert_eq!(shulker.attach_face, ShulkerAttachFace::North);
    assert!((shulker.peek - 0.5).abs() < 1.0e-6);
    assert!((shulker.lid_translation() - 8.0).abs() < 1.0e-5);
    assert!((shulker.lid_yaw() - 22.5).abs() < 1.0e-3);

    let mut closed = NbtCompound::default();
    closed.insert("Peek".to_string(), NbtValue::Byte(0));
    let EntityState::Shulker(shulker) = resolve("minecraft:shulker", closed, 4903) else {
        panic!("expected shulker state");
    };
    assert_eq!(shulker.attach_face, ShulkerAttachFace::Down);
    assert_eq!(shulker.lid_translation(), 0.0);
    assert_eq!(shulker.lid_yaw(), 0.0);
}

#[test]
fn shulker_orientation_points_the_opening_away_from_the_attachment() {
    fn rotate(quaternion: [f64; 4], vector: [f64; 3]) -> [f64; 3] {
        let [x, y, z, w] = quaternion;
        [
            (1.0 - 2.0 * (y * y + z * z)) * vector[0]
                + 2.0 * (x * y - z * w) * vector[1]
                + 2.0 * (x * z + y * w) * vector[2],
            2.0 * (x * y + z * w) * vector[0]
                + (1.0 - 2.0 * (x * x + z * z)) * vector[1]
                + 2.0 * (y * z - x * w) * vector[2],
            2.0 * (x * z - y * w) * vector[0]
                + 2.0 * (y * z + x * w) * vector[1]
                + (1.0 - 2.0 * (x * x + y * y)) * vector[2],
        ]
    }

    let cases = [
        (ShulkerAttachFace::Down, [0.0, 1.0, 0.0]),
        (ShulkerAttachFace::Up, [0.0, -1.0, 0.0]),
        (ShulkerAttachFace::North, [0.0, 0.0, 1.0]),
        (ShulkerAttachFace::South, [0.0, 0.0, -1.0]),
        (ShulkerAttachFace::West, [1.0, 0.0, 0.0]),
        (ShulkerAttachFace::East, [-1.0, 0.0, 0.0]),
    ];
    for (attach_face, opening) in cases {
        let state = ShulkerState {
            attach_face,
            peek: 0.0,
        };
        let up = rotate(state.orientation_quaternion(), [0.0, 1.0, 0.0]);
        for axis in 0..3 {
            assert!(
                (up[axis] - opening[axis]).abs() < 1.0e-6,
                "{attach_face:?}: {up:?}"
            );
        }
    }
}

#[test]
fn dynamic_and_particle_states_keep_their_saved_values() {
    let mut cloud = NbtCompound::default();
    cloud.insert("Color".to_string(), NbtValue::Int(0x66CCFF));
    cloud.insert("Duration".to_string(), NbtValue::Int(6000));
    cloud.insert(
        "Particle".to_string(),
        NbtValue::String("minecraft:entity_effect".to_string()),
    );
    cloud.insert("Radius".to_string(), NbtValue::Float(2.0));
    let EntityState::AreaEffectCloud(state) = resolve("minecraft:area_effect_cloud", cloud, 3465)
    else {
        panic!("expected area effect cloud state");
    };
    assert_eq!(state.color, 0x66CCFF);
    assert_eq!(state.duration, 6000);
    assert_eq!(state.particle, "minecraft:entity_effect");
    assert_eq!(state.radius, 2.0);

    let mut fangs = NbtCompound::default();
    fangs.insert("Warmup".to_string(), NbtValue::Int(3));
    let EntityState::EvokerFangs(state) = resolve("minecraft:evoker_fangs", fangs, 3465) else {
        panic!("expected evoker fangs state");
    };
    assert_eq!(state.warmup, 3);

    let mut firework = NbtCompound::default();
    firework.insert("ShotAtAngle".to_string(), NbtValue::Byte(1));
    let EntityState::FireworkRocket(state) = resolve("minecraft:firework_rocket", firework, 3465)
    else {
        panic!("expected firework state");
    };
    assert!(state.shot_at_angle);

    let mut item = NbtCompound::default();
    item.insert("Age".to_string(), NbtValue::Short(-32768));
    let EntityState::Item(state) = resolve("minecraft:item", item, 3465) else {
        panic!("expected item state");
    };
    assert_eq!(state.age, -32768);
}

#[test]
fn unrelated_entities_keep_the_default_state() {
    assert_eq!(
        resolve("minecraft:cow", NbtCompound::default(), 4903),
        EntityState::Default
    );
}
