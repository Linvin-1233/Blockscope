use blockscope_entity::{EntityCatalog, ModelFamily, ModelPart, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::path::Path;

const ARROW_RELEASES: [i32; 24] = [
    3463, 3465, 3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438, 4440,
    4554, 4556, 4671, 4786, 4788, 4790, 4903, 5023,
];
const UNVERIFIED_ARROW_VERSIONS: [i32; 4] = [3464, 4081, 4785, 5024];

fn catalog() -> EntityCatalog {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let models = std::fs::read_to_string(root.join("data/models/misc/projectiles.json"))
        .expect("projectile geometry file");
    let entities = std::fs::read_to_string(root.join("data/entities/projectiles.json"))
        .expect("projectile registry file");
    EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[&entities],
        &[&models],
    )
    .unwrap()
}

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn part<'a>(parts: &'a [ModelPart], name: &str) -> &'a ModelPart {
    fn find<'a>(parts: &'a [ModelPart], name: &str) -> Option<&'a ModelPart> {
        parts.iter().find_map(|part| {
            (part.name == name)
                .then_some(part)
                .or_else(|| find(&part.children, name))
        })
    }
    find(parts, name).unwrap_or_else(|| panic!("missing {name}"))
}

fn family(catalog: &EntityCatalog, id: &str) -> ModelFamily {
    catalog
        .families()
        .find(|family| family.id == id)
        .unwrap()
        .clone()
}

#[test]
fn arrow_planes_preserve_baked_geometry_and_fractional_atlas_without_rounding() {
    let catalog = catalog();
    let family = family(&catalog, "arrow");
    assert!(!family.reviewed);
    assert_eq!(family.source_version, "26.2");
    assert_eq!(family.texture_size, [32, 32]);
    assert_eq!(part(&family.parts, "root").scale, [0.9; 3]);
    let cross = part(&family.parts, "cross_1");
    // Five UV pixels / 32 equals four source pixels / (32 * 0.8).
    // Local Y scale restores the original four-pixel geometry before rotation.
    assert_eq!(cross.boxes[0].from, [-12.0, -2.5, 0.0]);
    assert_eq!(cross.boxes[0].to, [4.0, 2.5, 0.0]);
    assert_eq!(cross.scale, [1.0, 0.8, 1.0]);
    assert!((cross.rotation[0] - 45.0).abs() < 0.0001);
    let back = part(&family.parts, "back");
    assert_eq!(back.pivot, [-11.0, 0.0, 0.0]);
    assert_eq!(back.boxes[0].from, [-11.0, -2.5, -2.5]);
    assert_eq!(back.boxes[0].to, [-11.0, 2.5, 2.5]);
    assert_eq!(back.scale, [0.8; 3]);
    for id in ["arrow", "spectral_arrow"] {
        let resolved = catalog.resolve(&entity(id, NbtCompound::default()), 4903);
        assert!(matches!(resolved.model, ResolvedModel::Parts { .. }));
        assert_eq!(resolved.pose.scale, 1.0);
        let VariantModel::Parts(parts) = &resolved.variant.model else {
            panic!("parts")
        };
        assert_eq!(parts.textures.len(), 1);
    }
}

#[test]
fn saved_shake_rotates_both_arrow_types_at_the_saved_tick_only_on_inspected_versions() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in ["arrow", "spectral_arrow"] {
        for version in ARROW_RELEASES {
            let mut arrow = entity(id, NbtCompound::default());
            arrow.rotation = [42.0, 12.0];
            // At 37 ticks the float and double sine table indices differ by one.
            let offset = if version <= 4556 {
                31.988409
            } else {
                31.986626
            };
            for (byte, degrees) in [(7, -5.856937), (0, 0.0), (-1, 254.93747), (37, offset)] {
                arrow.data.insert("shake".into(), NbtValue::Byte(byte));
                let saved = catalog.resolve(&arrow, version);
                let expected = 12.0 + degrees;
                assert!(
                    (saved.pose.pitch - expected).abs() < 0.0001,
                    "{id}/{version}/{byte}: {}",
                    saved.pose.pitch
                );
                assert_eq!(saved.pose.yaw, 42.0);
                assert!(saved.code_paths.contains("shake"), "{id}/{version}");
                assert!(!saved.version_fallback, "{id}/{version}");
                assert_eq!(
                    matches!(saved.model, ResolvedModel::Parts { ref family } if family.id == "arrow"),
                    version >= 4080,
                    "{id}/{version}"
                );
            }
        }
    }
}

#[test]
fn numeric_arrow_shake_matches_vanillas_unsigned_byte_conversion() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in ["arrow", "spectral_arrow"] {
        for version in ARROW_RELEASES {
            let mut arrow = entity(id, NbtCompound::default());
            arrow.rotation = [42.0, 12.0];
            for (value, byte) in [
                (NbtValue::Int(7), 7),
                (NbtValue::Short(263), 7),
                (NbtValue::Int(-249), 7),
                (NbtValue::Long(0x1_0000_0007), 7),
                (NbtValue::Float(-0.5), -1),
                (NbtValue::Double(-0.5), -1),
                (
                    NbtValue::Double(f64::NEG_INFINITY),
                    if version >= 4786 { 0 } else { -1 },
                ),
                (NbtValue::Float(f32::NAN), 0),
            ] {
                arrow.data.insert("shake".into(), NbtValue::Byte(byte));
                let expected = catalog.resolve(&arrow, version).pose.pitch;
                arrow.data.insert("shake".into(), value.clone());
                let saved = catalog.resolve(&arrow, version);
                assert_eq!(saved.pose.pitch, expected, "{id}/{version}/{value:?}");
                assert!(saved.code_paths.contains("shake"), "{id}/{version}");
            }
        }
    }
}

#[test]
fn malformed_arrow_shake_is_unhandled_but_missing_shake_preserves_capability() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in ["arrow", "spectral_arrow"] {
        for version in ARROW_RELEASES.into_iter().chain(UNVERIFIED_ARROW_VERSIONS) {
            let mut arrow = entity(id, NbtCompound::default());
            arrow.rotation = [42.0, 12.0];
            let missing = catalog.resolve(&arrow, version);
            assert_eq!(missing.pose.pitch, 12.0);
            let verified = ARROW_RELEASES.contains(&version);
            assert_eq!(
                missing.code_paths.contains("shake"),
                verified,
                "{id}/{version}"
            );
            assert_eq!(missing.version_fallback, !verified, "{id}/{version}");

            arrow
                .data
                .insert("shake".into(), NbtValue::String("7".into()));
            let malformed = catalog.resolve(&arrow, version);
            assert_eq!(malformed.pose.pitch, 12.0);
            let mut expected_paths = missing.code_paths;
            expected_paths.remove("shake");
            assert_eq!(malformed.code_paths, expected_paths, "{id}/{version}");

            if !verified {
                arrow.data.insert("shake".into(), NbtValue::Byte(37));
                let unverified = catalog.resolve(&arrow, version);
                assert_eq!(unverified.pose.pitch, 12.0, "{id}/{version}");
                assert_eq!(unverified.code_paths, expected_paths, "{id}/{version}");
            }
        }
    }
}

#[test]
fn trident_keeps_all_five_cubes_and_mirrored_right_spike() {
    let catalog = catalog();
    let family = family(&catalog, "trident");
    assert_eq!(family.texture_size, [32, 32]);
    let pole = part(&family.parts, "pole");
    assert_eq!(pole.boxes[0].from, [-0.5, 2.0, -0.5]);
    assert_eq!(pole.boxes[0].to, [0.5, 27.0, 0.5]);
    assert_eq!(pole.boxes[0].uv, [0.0, 6.0]);
    assert!(part(&family.parts, "right_spike").boxes[0].mirror);
    assert!(!part(&family.parts, "left_spike").boxes[0].mirror);
    assert_eq!(part(&family.parts, "middle_spike").boxes[0].from[1], -4.0);
    assert_eq!(part(&family.parts, "base").boxes[0].to, [1.5, 2.0, 0.5]);
}

#[test]
fn wither_skull_uses_the_projectile_layer_and_saved_dangerous_flag() {
    let catalog = catalog();
    let family = family(&catalog, "wither_skull");
    let head = part(&family.parts, "head");
    assert_eq!(head.boxes[0].from, [-4.0, 0.0, -4.0]);
    assert_eq!(head.boxes[0].to, [4.0, 8.0, 4.0]);
    assert_eq!(head.boxes[0].uv, [0.0, 35.0]);
    let mut data = NbtCompound::default();
    data.insert("dangerous".into(), NbtValue::Byte(1));
    let resolved = catalog.resolve(&entity("wither_skull", data), 4903);
    assert_eq!(resolved.variant.id, "dangerous");
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts")
    };
    assert_eq!(parts.textures, ["entity/wither/wither_invulnerable"]);
}

#[test]
fn fangs_keep_baked_jaw_hierarchy_and_neutral_angles() {
    let catalog = catalog();
    let family = family(&catalog, "evoker_fangs");
    assert_eq!(family.texture_size, [64, 32]);
    let base = part(&family.parts, "base");
    assert_eq!(base.boxes[0].from, [-5.0, -12.0, -5.0]);
    assert_eq!(base.boxes[0].to, [5.0, 0.0, 5.0]);
    assert_eq!(base.children.len(), 2);
    let lower = part(&family.parts, "lower_jaw");
    assert_eq!(lower.pivot, [-1.5, 0.0, 4.0]);
    assert!((lower.rotation[2] + 243.0).abs() < 0.0001);
    assert_eq!(lower.boxes[0].uv, [40.0, 0.0]);
}

#[test]
fn thrown_items_read_real_saved_stacks_and_do_not_invent_missing_defaults() {
    let catalog = catalog();
    for (id, key, scale) in [
        ("snowball", "Item", 1.0),
        ("egg", "Item", 1.0),
        ("ender_pearl", "Item", 1.0),
        ("eye_of_ender", "Item", 1.0),
        ("experience_bottle", "Item", 1.0),
        ("splash_potion", "Item", 1.0),
        ("lingering_potion", "Item", 1.0),
        ("fireball", "Item", 3.0),
        ("small_fireball", "Item", 0.75),
        ("firework_rocket", "FireworksItem", 1.0),
    ] {
        let resolved = catalog.resolve(&entity(id, NbtCompound::default()), 4903);
        assert!(resolved.known, "{id}");
        assert!(!resolved.variant.reviewed);
        assert_eq!(resolved.variant.source_version, "26.2");
        let VariantModel::Item(item) = &resolved.variant.model else {
            panic!("{id}")
        };
        assert!(item.stack.get(&NbtCompound::default()).is_none());
        assert_eq!(item.transform.scale, [scale; 3]);
        let mut data = NbtCompound::default();
        let mut stack = NbtCompound::default();
        stack.insert("id".into(), NbtValue::String("minecraft:stick".into()));
        data.insert(key.into(), NbtValue::Compound(stack.clone()));
        assert_eq!(item.stack.get(&data), Some(&NbtValue::Compound(stack)));
    }
}

#[test]
fn dragon_fireball_is_a_verified_quad_and_versions_do_not_claim_unchecked_releases() {
    let catalog = catalog();
    let resolved = catalog.resolve(&entity("dragon_fireball", NbtCompound::default()), 4903);
    let VariantModel::Billboard(billboard) = &resolved.variant.model else {
        panic!("dragon fireball billboard")
    };
    assert_eq!(billboard.texture, "entity/enderdragon/dragon_fireball");
    assert_eq!(billboard.size, [2.0, 2.0]);
    for id in [
        "arrow",
        "trident",
        "wither_skull",
        "evoker_fangs",
        "splash_potion",
    ] {
        let entity = entity(id, NbtCompound::default());
        assert!(!catalog.resolve(&entity, 4903).version_fallback, "{id}");
        assert!(catalog.resolve(&entity, 4785).version_fallback, "{id}");
        assert!(catalog.resolve(&entity, 5024).version_fallback, "{id}");
    }
}
