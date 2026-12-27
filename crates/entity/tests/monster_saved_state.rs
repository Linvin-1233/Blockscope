use blockscope_entity::{EntityCatalog, ResolvedEntity, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn resolve(id: &str, data: NbtCompound) -> ResolvedEntity {
    EntityCatalog::builtin()
        .unwrap()
        .resolve(&entity(id, data), 4903)
}

fn parts(resolved: &ResolvedEntity) -> &blockscope_entity::PartsVariant {
    match &resolved.variant.model {
        VariantModel::Parts(parts) => parts,
        _ => panic!("expected a parts variant"),
    }
}

fn data(entries: &[(&str, NbtValue)]) -> NbtCompound {
    let mut compound = NbtCompound::default();
    for (key, value) in entries {
        compound.insert((*key).to_string(), value.clone());
    }
    compound
}

#[test]
fn carried_enderman_blocks_select_carrying_arms_and_do_not_create_air_attachments() {
    let path = blockscope_entity::NbtPath::parse("carriedBlockState").unwrap();
    for version in [3465, 4671, 4903] {
        let saved = data(&[(
            "carriedBlockState",
            NbtValue::Compound(data(&[(
                "Name",
                NbtValue::String("minecraft:stone".into()),
            )])),
        )]);
        let carried = EntityCatalog::builtin()
            .unwrap()
            .resolve(&entity("minecraft:enderman", saved), version);
        assert!(carried.code_paths.contains("carriedBlockState"));
        assert!(
            parts(&carried)
                .attachments
                .iter()
                .any(
                    |attachment| attachment.kind == blockscope_entity::AttachmentKind::Block
                        && attachment.source == path
                )
        );
        assert!((carried.pose.part_rotations["right_arm"][0] - 0.5f32.to_degrees()).abs() < 1e-5);
        assert!((carried.pose.part_rotations["left_arm"][2] - 0.05f32.to_degrees()).abs() < 1e-5);
        for name in ["minecraft:air", "minecraft:cave_air", "minecraft:void_air"] {
            let empty = data(&[(
                "carriedBlockState",
                NbtValue::Compound(data(&[("Name", NbtValue::String(name.into()))])),
            )]);
            let resolved = EntityCatalog::builtin()
                .unwrap()
                .resolve(&entity("minecraft:enderman", empty), version);
            assert!(
                !parts(&resolved)
                    .attachments
                    .iter()
                    .any(|attachment| attachment.source == path)
            );
        }
    }
}

#[test]
fn snow_golem_pumpkin_uses_the_vanilla_default_block_state() {
    let resolved = resolve(
        "minecraft:snow_golem",
        data(&[("Pumpkin", NbtValue::Byte(1))]),
    );
    let attachment = &parts(&resolved).attachments[0];
    assert_eq!(
        attachment.default_state.as_deref(),
        Some("minecraft:carved_pumpkin[facing=north]"),
        "Blocks.CARVED_PUMPKIN.defaultBlockState() registers FACING=NORTH and the vanilla \
         blockstate file only defines facing= variants"
    );
}

#[test]
fn wither_invulnerability_shrinks_the_boss_and_swaps_the_texture() {
    let base = resolve("minecraft:wither", NbtCompound::default());
    assert_eq!(base.pose.scale, 2.0);
    assert_eq!(parts(&base).textures[0], "entity/wither/wither");

    // `WitherBossRenderer.scale`: 2 - t / 220 * 0.5.
    let spawned = resolve("minecraft:wither", data(&[("Invul", NbtValue::Int(220))]));
    assert!(
        (spawned.pose.scale - 1.5).abs() < 1.0e-6,
        "{}",
        spawned.pose.scale
    );
    assert_eq!(
        parts(&spawned).textures[0],
        "entity/wither/wither_invulnerable"
    );

    let half = resolve("minecraft:wither", data(&[("Invul", NbtValue::Int(110))]));
    assert!(
        (half.pose.scale - 1.75).abs() < 1.0e-6,
        "{}",
        half.pose.scale
    );
    assert_eq!(
        parts(&half).textures[0],
        "entity/wither/wither_invulnerable"
    );

    // `getTextureLocation` returns the normal texture for every odd 5-tick band
    // inside 1..=80 and for the invulnerable texture everywhere else.
    for (ticks, invulnerable) in [
        (1, true),
        (4, true),
        (5, false),
        (9, false),
        (10, true),
        (14, true),
        (15, false),
        (20, true),
        (80, true),
        (81, true),
        (220, true),
    ] {
        let resolved = resolve("minecraft:wither", data(&[("Invul", NbtValue::Int(ticks))]));
        let expected = if invulnerable {
            "entity/wither/wither_invulnerable"
        } else {
            "entity/wither/wither"
        };
        assert_eq!(parts(&resolved).textures[0], expected, "Invul {ticks}");
    }
}

#[test]
fn wither_ignores_a_non_positive_invulnerability_counter() {
    for value in [NbtValue::Int(0), NbtValue::Int(-5)] {
        let resolved = resolve("minecraft:wither", data(&[("Invul", value)]));
        assert_eq!(resolved.pose.scale, 2.0);
        assert_eq!(parts(&resolved).textures[0], "entity/wither/wither");
    }
}

#[test]
fn wither_reports_the_saved_invulnerability_key_as_consumed() {
    let resolved = resolve("minecraft:wither", data(&[("Invul", NbtValue::Int(220))]));
    assert!(
        resolved.code_paths.contains("Invul"),
        "{:?}",
        resolved.code_paths
    );
}

#[test]
fn iron_golem_crackiness_follows_the_saved_health_fraction() {
    // Crackiness.GOLEM.byFraction(health / 100) with 0.25/0.5/0.75 thresholds.
    for (health, variant, overlay) in [
        (100.0f32, "default", None),
        (75.0, "default", None),
        (
            74.9,
            "crackiness_low",
            Some("entity/iron_golem/iron_golem_crackiness_low"),
        ),
        (
            50.0,
            "crackiness_low",
            Some("entity/iron_golem/iron_golem_crackiness_low"),
        ),
        (
            49.9,
            "crackiness_medium",
            Some("entity/iron_golem/iron_golem_crackiness_medium"),
        ),
        (
            25.0,
            "crackiness_medium",
            Some("entity/iron_golem/iron_golem_crackiness_medium"),
        ),
        (
            24.9,
            "crackiness_high",
            Some("entity/iron_golem/iron_golem_crackiness_high"),
        ),
        (
            1.0,
            "crackiness_high",
            Some("entity/iron_golem/iron_golem_crackiness_high"),
        ),
    ] {
        let resolved = resolve(
            "minecraft:iron_golem",
            data(&[("Health", NbtValue::Float(health))]),
        );
        assert_eq!(resolved.variant.id, variant, "Health {health}");
        assert!(!resolved.variant_fallback, "Health {health}");
        let model = parts(&resolved);
        match overlay {
            Some(texture) => {
                assert_eq!(model.textures.len(), 2, "Health {health}");
                assert_eq!(model.textures[1], texture, "Health {health}");
                assert_eq!(model.texture_overlays.len(), 1, "Health {health}");
                assert_eq!(model.texture_overlays[0].texture, 1, "Health {health}");
            }
            None => {
                assert_eq!(model.textures.len(), 1, "Health {health}");
                assert!(model.texture_overlays.is_empty(), "Health {health}");
            }
        }
    }

    let absent = resolve("minecraft:iron_golem", NbtCompound::default());
    assert_eq!(absent.variant.id, "default");
}

#[test]
fn ravager_rest_pose_matches_the_vanilla_mouth_and_neck_setup() {
    let resolved = resolve("minecraft:ravager", NbtCompound::default());
    assert_eq!(resolved.pose.part_translations.get("neck"), Some(&[0.0; 3]));
    assert_eq!(resolved.pose.part_rotations.get("neck"), Some(&[0.0; 3]));
    // `mouth.xRot = PI * 0.01` when neither stunned nor roaring.
    let mouth = resolved.pose.part_rotations.get("mouth").copied().unwrap();
    assert!((mouth[0] + 1.8).abs() < 1.0e-5, "{mouth:?}");
    assert_eq!(mouth[1], 0.0);
    assert_eq!(mouth[2], 0.0);
}

#[test]
fn ravager_stun_tick_tilts_the_neck_and_shakes_it_sideways() {
    let resolved = resolve(
        "minecraft:ravager",
        data(&[("StunTick", NbtValue::Int(20))]),
    );
    // neck.xRot = 0.21991149 rad, mouth.xRot = PI * 0.05, neck.x = sin(20/40*10) * 3.
    let neck_rotation = resolved.pose.part_rotations.get("neck").copied().unwrap();
    assert!(
        (neck_rotation[0] + 12.6).abs() < 1.0e-4,
        "{neck_rotation:?}"
    );
    let mouth = resolved.pose.part_rotations.get("mouth").copied().unwrap();
    assert!((mouth[0] + 9.0).abs() < 1.0e-4, "{mouth:?}");
    let neck = resolved
        .pose
        .part_translations
        .get("neck")
        .copied()
        .unwrap();
    let expected = (20.0f64 / 40.0 * 10.0).sin() as f32 * 3.0;
    assert!(
        (neck[0] - expected).abs() < 1.0e-6,
        "{neck:?} vs {expected}"
    );
    assert_eq!(neck[1], 0.0);
    assert_eq!(neck[2], 0.0);
}

#[test]
fn ravager_attack_tick_lifts_the_neck_and_opens_the_mouth() {
    let resolved = resolve(
        "minecraft:ravager",
        data(&[("AttackTick", NbtValue::Int(10))]),
    );
    // triangleWave(10, 10) = 1 -> eased = 1 -> lift = 12 -> neck.z = -6.5 + 12.
    let neck = resolved
        .pose
        .part_translations
        .get("neck")
        .copied()
        .unwrap();
    assert!((neck[2] - 0.0).abs() < 1.0e-6, "{neck:?}");
    assert_eq!(resolved.pose.part_rotations.get("neck"), Some(&[0.0; 3]));
    // attack > 5: sin((10 - 4) / 4) * PI * 0.4 = sin(1.5) * PI * 0.4.
    let mouth = resolved.pose.part_rotations.get("mouth").copied().unwrap();
    let expected = -((1.5f32).sin() * std::f32::consts::PI * 0.4).to_degrees();
    assert!(
        (mouth[0] - expected).abs() < 1.0e-4,
        "{mouth:?} vs {expected}"
    );

    let early = resolve(
        "minecraft:ravager",
        data(&[("AttackTick", NbtValue::Int(5))]),
    );
    // triangleWave(5, 10) = -1 -> eased = 0 -> lift = 0 -> neck.z = -6.5.
    let neck = early.pose.part_translations.get("neck").copied().unwrap();
    assert!((neck[2] + 12.0).abs() < 1.0e-6, "{neck:?}");
    // attack <= 5: 0.15707964 * sin(PI * 5 / 10).
    let mouth = early.pose.part_rotations.get("mouth").copied().unwrap();
    let expected = -(0.157_079_64f32 * (std::f32::consts::PI * 0.5).sin()).to_degrees();
    assert!(
        (mouth[0] - expected).abs() < 1.0e-4,
        "{mouth:?} vs {expected}"
    );
}

#[test]
fn ravager_roar_tick_opens_the_mouth_without_moving_the_neck() {
    let resolved = resolve(
        "minecraft:ravager",
        data(&[("RoarTick", NbtValue::Int(10))]),
    );
    assert_eq!(resolved.pose.part_translations.get("neck"), Some(&[0.0; 3]));
    assert_eq!(resolved.pose.part_rotations.get("neck"), Some(&[0.0; 3]));
    // roarAnimation = (20 - 10) / 20 = 0.5 -> mouth.xRot = PI/2 * sin(0.5 * PI * 0.25).
    let expected =
        -(std::f32::consts::FRAC_PI_2 * (0.5 * std::f32::consts::PI * 0.25).sin()).to_degrees();
    let mouth = resolved.pose.part_rotations.get("mouth").copied().unwrap();
    assert!(
        (mouth[0] - expected).abs() < 1.0e-4,
        "{mouth:?} vs {expected}"
    );
}

#[test]
fn ravager_attack_tick_takes_precedence_over_stun_and_roar() {
    let resolved = resolve(
        "minecraft:ravager",
        data(&[
            ("AttackTick", NbtValue::Int(10)),
            ("StunTick", NbtValue::Int(20)),
            ("RoarTick", NbtValue::Int(10)),
        ]),
    );
    assert_eq!(resolved.pose.part_rotations.get("neck"), Some(&[0.0; 3]));
    let neck = resolved
        .pose
        .part_translations
        .get("neck")
        .copied()
        .unwrap();
    assert_eq!(neck[0], 0.0);
}

#[test]
fn ravager_reports_its_three_animation_counters_as_consumed() {
    let resolved = resolve("minecraft:ravager", data(&[("StunTick", NbtValue::Int(1))]));
    for key in ["AttackTick", "RoarTick", "StunTick"] {
        assert!(
            resolved.code_paths.contains(key),
            "{key}: {:?}",
            resolved.code_paths
        );
    }
}

#[test]
fn monsters_without_special_state_still_apply_saved_invisibility() {
    for id in ["minecraft:creeper", "minecraft:enderman", "minecraft:blaze"] {
        let visible = resolve(id, NbtCompound::default());
        let invisible = resolve(id, data(&[("Invisible", NbtValue::Byte(1))]));
        assert!(!visible.pose.body_hidden, "{id}");
        assert!(invisible.pose.body_hidden, "{id}");
        assert!(invisible.code_paths.contains("Invisible"), "{id}");
    }
}

#[test]
fn ender_dragon_renders_its_body_despite_saved_invisibility() {
    let catalog = EntityCatalog::builtin().unwrap();
    let dragon = entity(
        "minecraft:ender_dragon",
        data(&[("Invisible", NbtValue::Byte(1))]),
    );
    let releases = [
        3463, 3465, 3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438,
        4440, 4554, 4556, 4671, 4786, 4788, 4790, 4903, 5023,
    ];
    let rendered: Vec<_> = releases
        .into_iter()
        .map(|version| {
            let resolved = catalog.resolve(&dragon, version);
            assert!(resolved.known && !resolved.version_fallback, "{version}");
            (version, resolved)
        })
        .collect();
    let hidden: Vec<_> = rendered
        .iter()
        .filter_map(|(version, resolved)| resolved.pose.body_hidden.then_some(*version))
        .collect();
    assert!(
        hidden.is_empty(),
        "dragon body incorrectly hidden in {hidden:?}"
    );
    for (version, resolved) in rendered {
        assert!(
            !resolved.code_paths.contains("Invisible"),
            "{version}: the dragon renderer does not read Invisible"
        );
    }
}
