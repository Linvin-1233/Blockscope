//! Independent saved-NBT -> final vertex/material regressions. Renderer facts
//! are from supplied 1.20.1, 1.21.10/11 and 26.2 clients. The 1.21.9 (4554)
//! introduction boundary is official release evidence, not a 1.21.9 jar audit.
use blockscope_entity::EntityCatalog;
use blockscope_entity_mesh::{
    EntityMesh, EntityMeshInputs, INVALID_ATTACHMENT, SpecialEntityRegistry, build_entity_mesh,
    collect_item_stacks,
};
use blockscope_item::ItemRenderer;
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_mesh::decode_uv;
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::fs;
use std::path::Path;

fn compound(entries: impl IntoIterator<Item = (&'static str, NbtValue)>) -> NbtCompound {
    NbtCompound {
        entries: entries
            .into_iter()
            .map(|(key, value)| (key.into(), value))
            .collect(),
    }
}
fn stack(id: &str) -> NbtValue {
    NbtValue::Compound(compound([
        ("id", NbtValue::String(format!("minecraft:{id}"))),
        ("Count", NbtValue::Byte(1)),
        ("count", NbtValue::Int(1)),
    ]))
}
fn saved_equipment(version: i32, head: Option<&str>, main: Option<&str>) -> NbtCompound {
    if version >= 4671 {
        let mut slots = NbtCompound::default();
        if let Some(head) = head {
            slots.insert("head".into(), stack(head));
        }
        if let Some(main) = main {
            slots.insert("mainhand".into(), stack(main));
        }
        compound([("equipment", NbtValue::Compound(slots))])
    } else {
        let empty = || NbtValue::Compound(NbtCompound::default());
        let mut data = NbtCompound::default();
        if let Some(head) = head {
            data.insert(
                "ArmorItems".into(),
                NbtValue::List(NbtList::new(
                    NbtTagType::Compound,
                    vec![empty(), empty(), empty(), stack(head)],
                )),
            );
        }
        if let Some(main) = main {
            data.insert(
                "HandItems".into(),
                NbtValue::List(NbtList::new(
                    NbtTagType::Compound,
                    vec![stack(main), empty()],
                )),
            );
        }
        data
    }
}
fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [8.0, 4.0, 8.0],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}
fn write_texture(root: &Path, namespace: &str, path: &str, red: u8, size: [u32; 2]) {
    let path = root.join(format!("assets/{namespace}/textures/{path}.png"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), size[0], size[1]);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let rgba: Vec<u8> = (0..size[0] * size[1])
        .flat_map(|_| [red, 0, 0, 255])
        .collect();
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgba)
        .unwrap();
}
fn assets() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, red, size) in [
        ("entity/skeleton/skeleton", 40, [64, 32]),
        ("entity/piglin/piglin", 50, [64, 64]),
        ("entity/armorstand/wood", 60, [64, 64]),
        ("entity/player/slim/alex", 80, [64, 64]),
        ("entity/player/wide/steve", 100, [64, 64]),
        ("entity/player/wide/efe", 130, [64, 64]),
        ("entity/player/slim/makena", 140, [64, 64]),
        ("entity/equipment/humanoid/iron", 160, [64, 32]),
        ("models/armor/iron_layer_1", 160, [64, 32]),
        ("item/probe", 240, [16, 16]),
    ] {
        write_texture(dir.path(), "minecraft", path, red, size);
    }
    write_texture(dir.path(), "example", "entity/local_skin", 120, [64, 64]);
    let path = dir.path().join("assets/minecraft/models/item/probe.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, r##"{"textures":{"all":"item/probe"},"elements":[{"from":[2,3,4],"to":[7,11,13],"faces":{"north":{"texture":"#all","uv":[1,2,7,9]}}}]}"##).unwrap();
    let crossbow = dir
        .path()
        .join("assets/minecraft/models/item/crossbow.json");
    fs::copy(
        dir.path().join("assets/minecraft/models/item/probe.json"),
        crossbow,
    )
    .unwrap();
    let path = dir.path().join("assets/minecraft/items/crossbow.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        r#"{"model":{"type":"minecraft:model","model":"minecraft:item/crossbow"}}"#,
    )
    .unwrap();
    let path = dir.path().join("assets/minecraft/items/probe.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        r#"{"model":{"type":"minecraft:model","model":"minecraft:item/probe"}}"#,
    )
    .unwrap();
    dir
}
fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}
fn build(root: &Path, entity: Entity, version: i32) -> EntityMesh {
    let scene = Scene::new(
        SceneMetadata {
            litematic_version: 7,
            minecraft_data_version: version,
            ..Default::default()
        },
        vec![Region {
            name: "humanoid".into(),
            origin: [0; 3],
            size: [1; 3],
            data_version: version,
            palette: vec![BlockStateKey::simple("minecraft:air")],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            block_entities: Vec::new(),
            entities: vec![entity],
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        Vec::new(),
    )
    .unwrap();
    let materials = EntityMaterialSet::open(source(root)).unwrap();
    let entities = materials.snapshot(&scene);
    let mut renderer = ItemRenderer::open(source(root)).unwrap();
    for (stack, version) in collect_item_stacks(&scene, EntityCatalog::builtin().unwrap()) {
        renderer.prepare(&stack, version);
    }
    let items = renderer.snapshot();
    build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: None,
            entities: &entities,
            items: Some(&items),
            text: None,
            specials: &SpecialEntityRegistry::default(),
            limits: Default::default(),
        },
    )
    .unwrap()
}
fn positions(mesh: &EntityMesh, red: u8) -> Vec<[f64; 3]> {
    mesh.pages
        .iter()
        .flat_map(|page| {
            page.quads
                .iter()
                .filter(|quad| {
                    mesh.textures
                        .get(quad.texture)
                        .is_some_and(|texture| texture.rgba[0] == red)
                })
                .flat_map(|quad| page.quad_positions(quad))
        })
        .map(|point| point.map(f64::from))
        .collect()
}
fn near(actual: [f64; 3], expected: [f64; 3]) -> bool {
    actual
        .into_iter()
        .zip(expected)
        .all(|(a, b)| (a - b).abs() < 1e-5)
}
fn rotation(point: [f64; 3], degrees: [f64; 3]) -> [f64; 3] {
    let [mut x, mut y, mut z] = point;
    let (s, c) = degrees[0].to_radians().sin_cos();
    (y, z) = (y * c - z * s, y * s + z * c);
    let (s, c) = degrees[1].to_radians().sin_cos();
    (x, z) = (x * c + z * s, -x * s + z * c);
    let (s, c) = degrees[2].to_radians().sin_cos();
    [x * c - y * s, x * s + y * c, z]
}
fn world(point: [f64; 3], scale: f64) -> [f64; 3] {
    [
        8.0 - point[0] * scale / 16.0,
        4.0 + point[1] * scale / 16.0,
        8.0 - point[2] * scale / 16.0,
    ]
}

#[test]
fn skeleton_grip_shifts_inward_at_all_three_client_boundaries() {
    let assets = assets();
    for version in [3465, 4671, 4903] {
        let mesh = build(
            assets.path(),
            entity("skeleton", saved_equipment(version, None, Some("probe"))),
            version,
        );
        let actual = positions(&mesh, 240);
        assert_eq!(actual.len(), 4, "{version}: item must render");
        // Item geometry is centered at (8,8,8); vanilla hand transforms give
        // (-16*x - 1, 16*z - 10, -16*y - 2), then the skeleton's
        // inward-shifted right-arm joint (-4,22,0).
        for (x, y) in [(2.0, 3.0), (7.0, 3.0), (7.0, 11.0), (2.0, 11.0)] {
            let expected = world([-x + 3.0, 8.0, 6.0 - y], 1.0);
            assert!(
                actual.iter().any(|point| near(*point, expected)),
                "{version}: missing {expected:?}; {actual:?}"
            );
        }
        let item = mesh
            .pages
            .iter()
            .flat_map(|page| &page.quads)
            .find(|quad| {
                mesh.textures
                    .get(quad.texture)
                    .is_some_and(|texture| texture.rgba[0] == 240)
            })
            .unwrap();
        for expected in [
            [1.0 / 16.0, 2.0 / 16.0],
            [7.0 / 16.0, 2.0 / 16.0],
            [7.0 / 16.0, 9.0 / 16.0],
            [1.0 / 16.0, 9.0 / 16.0],
        ] {
            assert!(item.uvs.into_iter().map(decode_uv).any(|uv| uv == expected));
        }
    }
}

#[test]
fn skeleton_grip_moves_the_joint_before_arm_roll_and_inherits_wither_scale() {
    let assets = assets();
    for (id, version, pivot, roll, scale) in [
        ("bogged", 3837, [4.0, 22.0, 0.0], 0.1f64.to_degrees(), 1.0),
        ("parched", 4671, [4.5, 22.0, 0.0], 0.1f64.to_degrees(), 1.0),
        ("stray", 4903, [4.0, 22.0, 0.0], 0.0, 1.0),
        ("wither_skeleton", 3465, [4.8, 26.4, 0.0], 0.0, 1.2),
        ("wither_skeleton", 4080, [4.8, 26.4, 0.0], 0.0, 1.2),
    ] {
        let mut data = saved_equipment(version, None, Some("probe"));
        data.insert("LeftHanded".into(), NbtValue::Byte(1));
        let mesh = build(assets.path(), entity(id, data), version);
        let actual = positions(&mesh, 240);
        assert_eq!(actual.len(), 4, "{id} {version}");
        let rotated = rotation([7.0, -14.0, 3.0], [0.0, 0.0, roll]);
        let expected = world(
            std::array::from_fn(|axis| pivot[axis] + rotated[axis] * scale),
            1.0,
        );
        assert!(
            actual.iter().any(|point| near(*point, expected)),
            "{id} {version}: missing {expected:?}; {actual:?}"
        );
    }
}

#[test]
fn piglin_saved_charge_version_and_idle_roll_reach_the_final_item_vertices() {
    let assets = assets();
    for version in [3465, 3955, 4080, 4671, 4903] {
        let NbtValue::Compound(mut crossbow) = stack("crossbow") else {
            unreachable!()
        };
        if version < 3837 {
            crossbow.insert(
                "tag".into(),
                NbtValue::Compound(compound([("Charged", NbtValue::Byte(1))])),
            );
        } else {
            crossbow.insert(
                "components".into(),
                NbtValue::Compound(compound([(
                    "minecraft:charged_projectiles",
                    NbtValue::List(NbtList::new(NbtTagType::Compound, vec![stack("arrow")])),
                )])),
            );
        }
        let data = if version < 4671 {
            compound([(
                "HandItems",
                NbtValue::List(NbtList::new(
                    NbtTagType::Compound,
                    vec![
                        NbtValue::Compound(crossbow),
                        NbtValue::Compound(NbtCompound::default()),
                    ],
                )),
            )])
        } else {
            compound([(
                "equipment",
                NbtValue::Compound(compound([("mainhand", NbtValue::Compound(crossbow))])),
            )])
        };
        let mesh = build(assets.path(), entity("piglin", data), version);
        let hand = positions(&mesh, 240);
        assert_eq!(hand.len(), 4, "{version}");
        let roll = -0.1f64.to_degrees();
        let lead = if version < 4080 {
            [0.0, 0.0, roll]
        } else {
            [90.0 - 0.1f64.to_degrees(), -0.3f64.to_degrees(), roll]
        };
        let rotated = rotation([5.0, -14.0, 3.0], lead);
        let expected = world([rotated[0] - 5.0, rotated[1] + 22.0, rotated[2]], 1.0);
        assert!(
            hand.iter().any(|point| near(*point, expected)),
            "{version}: {expected:?}; {hand:?}"
        );
    }
}

#[test]
fn invisible_living_bodies_keep_armor_and_items_even_with_hidden_wooden_arms() {
    let assets = assets();
    for version in [3465, 4671, 4903] {
        for id in ["skeleton", "armor_stand"] {
            // ShowArms is intentionally absent: the default stand's wooden
            // arms are hidden but ItemInHandLayer still needs their matrices.
            let mut data = saved_equipment(version, Some("iron_helmet"), Some("probe"));
            data.insert("Invisible".into(), NbtValue::Byte(1));
            let mesh = build(assets.path(), entity(id, data), version);
            assert!(
                positions(&mesh, if id == "skeleton" { 40 } else { 60 }).is_empty(),
                "{id} {version}"
            );
            assert!(!positions(&mesh, 160).is_empty(), "armor {id} {version}");
            assert_eq!(positions(&mesh, 240).len(), 4, "hand {id} {version}");
            assert!(
                mesh.diagnostics
                    .iter()
                    .all(|diagnostic| diagnostic.code != INVALID_ATTACHMENT),
                "{id} {version}: {:?}",
                mesh.diagnostics
            );
        }
    }
}

#[test]
fn armor_stand_saved_x_z_rotation_matches_y_down_oracle_in_final_vertices() {
    let assets = assets();
    let angles = [30.0, -20.0, 40.0];
    for version in [3465, 4671, 4903] {
        let mesh = build(
            assets.path(),
            entity(
                "armor_stand",
                compound([
                    (
                        "Pose",
                        NbtValue::Compound(compound([(
                            "Head",
                            NbtValue::List(NbtList::new(
                                NbtTagType::Float,
                                angles
                                    .into_iter()
                                    .map(|v| NbtValue::Float(v as f32))
                                    .collect(),
                            )),
                        )])),
                    ),
                    ("ShowArms", NbtValue::Byte(1)),
                ]),
            ),
            version,
        );
        let page = &mesh.pages[0];
        // Head is the first six faces, with its independent pivot at y=23.
        let actual: Vec<_> = page.quads[..6]
            .iter()
            .flat_map(|quad| page.quad_positions(quad))
            .collect();
        for x in [-1.0, 1.0] {
            for y in [23.0, 30.0] {
                for z in [-1.0, 1.0] {
                    let down = rotation([x, -(y - 23.0), z], angles);
                    let expected = world([down[0], 23.0 - down[1], down[2]], 1.0);
                    assert!(
                        actual
                            .iter()
                            .any(|point| near(point.map(f64::from), expected)),
                        "{version}: {expected:?}"
                    );
                }
            }
        }
        let uv: Vec<_> = page.quads[..6]
            .iter()
            .flat_map(|quad| quad.uvs.map(decode_uv))
            .collect();
        assert!(uv.contains(&[2.0 / 64.0, 2.0 / 64.0]));
    }
}

#[test]
fn mannequin_offline_profile_selects_skin_uv_width_scale_and_shifted_hand() {
    let assets = assets();
    for version in [4554, 4556, 4671, 4786, 4903] {
        for (slim, model, expected_x) in [(true, "slim", -7.0), (false, "wide", -8.0)] {
            let mesh = build(
                assets.path(),
                entity(
                    "mannequin",
                    compound([
                        (
                            "profile",
                            NbtValue::Compound(compound([
                                (
                                    "texture",
                                    NbtValue::String("example:entity/local_skin".into()),
                                ),
                                ("model", NbtValue::String(model.into())),
                            ])),
                        ),
                        (
                            "equipment",
                            NbtValue::Compound(compound([("mainhand", stack("probe"))])),
                        ),
                    ]),
                ),
                version,
            );
            let body = positions(&mesh, 120);
            assert!(!body.is_empty(), "local profile texture {version} {model}");
            // Right arm has ITEM's 18-degree pitch; its atlas width is 3/4,
            // while its visible pivot stays at -5 for both model types.
            let relative = [expected_x + 5.0, 24.0 - 22.0, -2.0];
            let rotated = rotation(relative, [18.0, 0.0, 0.0]);
            let expected = world([rotated[0] - 5.0, rotated[1] + 22.0, rotated[2]], 0.9375);
            assert!(
                body.iter().any(|point| near(*point, expected)),
                "{version} {model}: {expected:?}"
            );
            let highest = body
                .iter()
                .map(|point| point[1])
                .fold(f64::NEG_INFINITY, f64::max);
            assert!((highest - (4.0 + 32.5 * 0.9375 / 16.0)).abs() < 1e-5);
            let hand = positions(&mesh, 240);
            assert_eq!(hand.len(), 4);
            let pivot_x = if slim { -4.5 } else { -5.0 };
            // Model's north-west lower vertex (2,3,4), centered at 8.
            let rotated = rotation([5.0, -14.0, 3.0], [18.0, 0.0, 0.0]);
            let expected = world(
                [rotated[0] + pivot_x, rotated[1] + 22.0, rotated[2]],
                0.9375,
            );
            assert!(
                hand.iter().any(|point| near(*point, expected)),
                "{version} {model}: {expected:?}; {hand:?}"
            );
            // Pixel-width UVs must not inherit the 0.9375 renderer scale.
            let u = if slim { 47.0 / 64.0 } else { 48.0 / 64.0 };
            assert!(
                mesh.pages
                    .iter()
                    .flat_map(|page| &page.quads)
                    .filter(|quad| {
                        mesh.textures
                            .get(quad.texture)
                            .is_some_and(|texture| texture.rgba[0] == 120)
                    })
                    .flat_map(|quad| quad.uvs.map(decode_uv))
                    .any(|uv| uv[0] == u)
            );
        }
    }
}

#[test]
fn name_only_profile_defaults_reach_exact_final_material_geometry_and_uvs() {
    let assets = assets();
    for version in [4554, 4556, 4671, 4786, 4903] {
        for (name, red, arm_x, arm_u) in [
            ("Steve", 130, -8.0, 48.0 / 64.0),
            ("Alex", 140, -7.0, 47.0 / 64.0),
            ("Notch", 140, -7.0, 47.0 / 64.0),
        ] {
            let mesh = build(
                assets.path(),
                entity(
                    "mannequin",
                    compound([("profile", NbtValue::String(name.into()))]),
                ),
                version,
            );
            let body = positions(&mesh, red);
            let expected = world([arm_x, 24.0, -2.0], 0.9375);
            assert!(
                body.iter().any(|point| near(*point, expected)),
                "{name} {version}: {expected:?}"
            );
            assert!(
                mesh.pages
                    .iter()
                    .flat_map(|page| &page.quads)
                    .filter(|quad| {
                        mesh.textures
                            .get(quad.texture)
                            .is_some_and(|texture| texture.rgba[0] == red)
                    })
                    .flat_map(|quad| quad.uvs.map(decode_uv))
                    .any(|uv| uv[0] == arm_u)
            );
        }
    }
}

#[test]
fn mannequin_saved_pose_keeps_unpersisted_transitions_zero_and_crouches_immediately() {
    let assets = assets();
    for version in [4554, 4556, 4671, 4786, 4903] {
        let standing = build(
            assets.path(),
            entity("mannequin", NbtCompound::default()),
            version,
        );
        let standing_positions = positions(&standing, 80);
        for name in ["standing", "swimming", "fall_flying", "invalid"] {
            let saved = build(
                assets.path(),
                entity(
                    "mannequin",
                    compound([("pose", NbtValue::String(name.into()))]),
                ),
                version,
            );
            assert_eq!(
                positions(&saved, 80),
                standing_positions,
                "{version} {name}: no unsaved swim/flying ticks"
            );
        }
        let crouched = build(
            assets.path(),
            entity(
                "mannequin",
                compound([("pose", NbtValue::String("crouching".into()))]),
            ),
            version,
        );
        let head_top = 4.0 - 0.125 + (32.5 - 4.2) * 0.9375 / 16.0;
        let highest = positions(&crouched, 80)
            .iter()
            .map(|point| point[1])
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            (highest - head_top).abs() < 1e-5,
            "{version}: {highest} != {head_top}"
        );
        let asleep = build(
            assets.path(),
            entity(
                "mannequin",
                compound([("pose", NbtValue::String("sleeping".into()))]),
            ),
            version,
        );
        // With no bed orientation the renderer uses saved yaw, then Z90,Y270.
        // At yaw 0 the head's height lies horizontally, not along world Y.
        let sleep = positions(&asleep, 80);
        let y_extent = sleep.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max)
            - sleep.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        assert!(
            (y_extent - 9.0 * 0.9375 / 16.0).abs() < 1e-5,
            "{version}: {y_extent}"
        );
    }
}
