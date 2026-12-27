use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
use blockscope_entity_mesh::{
    EntityMeshInputs, PartsInput, SpecialEntityRegistry, Transform, build_attachments,
    build_entity_mesh, build_parts, collect_item_stacks,
};
use blockscope_item::ItemRenderer;
use blockscope_material::{
    AssetSource, EntityMaterialKind, EntityMaterialSet, ResolvedEntityMaterial, TextureSet,
};
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use serde_json::json;
use std::fs;
use std::path::Path;

fn compound<const N: usize>(entries: [(&str, NbtValue); N]) -> NbtCompound {
    NbtCompound {
        entries: entries.into_iter().map(|(k, v)| (k.into(), v)).collect(),
    }
}

fn list(values: Vec<NbtValue>) -> NbtValue {
    NbtValue::List(NbtList::new(NbtTagType::Compound, values))
}

fn scene(
    version: i32,
    offhand: bool,
    left_handed: bool,
    charge: Option<&str>,
    count: i32,
) -> Scene {
    let modern = version >= 4671;
    let mut stack = compound([
        ("id", NbtValue::String("minecraft:crossbow".into())),
        (if modern { "count" } else { "Count" }, NbtValue::Int(count)),
    ]);
    if let Some(projectile) = charge {
        let projectiles = list(vec![NbtValue::Compound(compound([
            ("id", NbtValue::String(projectile.into())),
            ("count", NbtValue::Int(1)),
        ]))]);
        stack.insert(
            if modern { "components" } else { "tag" }.into(),
            NbtValue::Compound(if modern {
                compound([("minecraft:charged_projectiles", projectiles)])
            } else {
                compound([
                    ("Charged", NbtValue::Byte(1)),
                    ("ChargedProjectiles", projectiles),
                ])
            }),
        );
    }
    let empty = NbtValue::Compound(NbtCompound::default());
    let held = NbtValue::Compound(stack);
    let hands = if offhand {
        [empty, held]
    } else {
        [held, empty]
    };
    let mut data = compound([("LeftHanded", NbtValue::Byte(i8::from(left_handed)))]);
    if modern {
        data.insert(
            "equipment".into(),
            NbtValue::Compound(compound([
                ("mainhand", hands[0].clone()),
                ("offhand", hands[1].clone()),
            ])),
        );
    } else {
        data.insert("HandItems".into(), list(hands.into()));
    }
    Scene::new(
        SceneMetadata {
            minecraft_data_version: version,
            ..Default::default()
        },
        vec![Region {
            name: "main".into(),
            origin: [32, 16, -32],
            size: [1; 3],
            data_version: version,
            palette: vec![BlockStateKey::simple("minecraft:air")],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            block_entities: vec![],
            entities: vec![Entity {
                id: "minecraft:pillager".into(),
                local_pos: [0.5, 0.0, 0.5],
                rotation: [37.0, -12.7958],
                motion: None,
                data,
            }],
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        vec![],
    )
    .unwrap()
}

fn write(path: &Path, value: serde_json::Value) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, value.to_string()).unwrap();
}

fn pack(root: &Path) {
    for (name, color) in [
        ("crossbow", [255, 0, 0, 255]),
        ("arrow", [0, 255, 0, 255]),
        ("rocket", [0, 0, 255, 255]),
    ] {
        let model = if name == "crossbow" {
            json!({
                "textures":{"all":format!("item/{name}")},
                "display":{
                    "thirdperson_righthand":{"rotation":[90,0,90],"translation":[2,3,4],"scale":[0.5,0.75,1]},
                    "thirdperson_lefthand":{"rotation":[90,0,90],"translation":[2,3,4],"scale":[0.5,0.75,1]},
                    "fixed":{"translation":[128,128,128]}
                },
                "elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{"north":{"texture":"#all","uv":[0,0,16,16]}}}],
                "overrides": [
                    {"predicate":{"charged":1},"model":"item/arrow"},
                    {"predicate":{"charged":1,"firework":1},"model":"item/rocket"}
                ]
            })
        } else {
            // Vanilla's charged models inherit the crossbow's geometry and display transforms.
            json!({"parent":"item/crossbow","textures":{"all":format!("item/{name}")}})
        };
        write(
            &root.join(format!("assets/minecraft/models/item/{name}.json")),
            model,
        );
        let path = root.join(format!("assets/minecraft/textures/item/{name}.png"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&color)
            .unwrap();
    }
    write(
        &root.join("assets/minecraft/items/crossbow.json"),
        json!({"model":{
            "type":"minecraft:select","property":"minecraft:charge_type",
            "cases":[{"when":"arrow","model":{"type":"minecraft:model","model":"minecraft:item/arrow"}},
                     {"when":"rocket","model":{"type":"minecraft:model","model":"minecraft:item/rocket"}}],
            "fallback":{"type":"minecraft:model","model":"minecraft:item/crossbow"}
        }}),
    );
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

fn attachments(
    scene: &Scene,
    items: Option<&blockscope_item::ItemSnapshot>,
) -> blockscope_entity_mesh::AttachmentOutput {
    let entity = &scene.regions[0].entities[0];
    let resolved = EntityCatalog::builtin()
        .unwrap()
        .resolve(entity, scene.metadata.minecraft_data_version);
    let ResolvedModel::Parts { family } = resolved.model else {
        panic!("parts required")
    };
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts required")
    };
    let renderer_scale = if matches!(entity.id.as_str(), "minecraft:allay" | "minecraft:vex") {
        1.0
    } else {
        0.9375
    };
    let root = Transform::scale([renderer_scale / 16.0; 3])
        .then(Transform::rotation_y(180.0 - f64::from(entity.rotation[0])))
        .then(Transform::translation([32.5, 16.0, -31.5]));
    let material = ResolvedEntityMaterial {
        entity_id: entity.id.clone(),
        variant_id: "default".into(),
        kind: EntityMaterialKind::Parts,
        textures: vec![],
        fallback_color: Rgba::WHITE,
        known: true,
    };
    let output = build_parts(&PartsInput {
        entity,
        state: &resolved.state,
        family: &family,
        parts,
        material: &material,
        pose: &resolved.pose,
        textures: &TextureSet::new(),
        texture_offset: 0,
        root,
    });
    build_attachments(
        entity,
        &resolved.state,
        parts,
        &output.part_transforms,
        None,
        items,
        None,
        root,
        7,
        0,
        scene.metadata.minecraft_data_version,
    )
}

fn source_item_and_hand(raw: [f64; 3], left: bool) -> [f64; 3] {
    let [x, y, z] = [
        raw[0] / 16.0 - 0.5,
        raw[1] / 16.0 - 0.5,
        raw[2] / 16.0 - 0.5,
    ];
    let sign = if left { -1.0 } else { 1.0 };
    // Independent ItemTransform T * RX(90) * RZ(+/-90) * S * T(-0.5).
    let item = [
        -sign * y * 0.75 + sign * 2.0 / 16.0,
        -z + 3.0 / 16.0,
        sign * x * 0.5 + 4.0 / 16.0,
    ];
    // ItemInHandLayer: raw RX(-90) * RY(180) * T(+/-1,2,-10), then arm.
    [
        -16.0 * item[0] - sign,
        -16.0 * item[2] + 10.0,
        -16.0 * item[1] - 2.0,
    ]
}

fn expected_vertex(raw: [f64; 3], left: bool, pitch: f32) -> [f64; 3] {
    let local = source_item_and_hand(raw, left);
    let ax = if left {
        -1.5
    } else {
        -std::f64::consts::FRAC_PI_2 + 0.1
    } + f64::from(pitch).to_radians();
    let ay: f64 = if left { 0.6 } else { -0.3 };
    let (sx, cx) = ax.sin_cos();
    let (sy, cy) = ay.sin_cos();
    let yz = sx * local[1] + cx * local[2];
    let p = [
        if left { 5.0 } else { -5.0 } + cy * local[0] + sy * yz,
        24.0 - (2.0 + cx * local[1] - sx * local[2]),
        -sy * local[0] + cy * yz,
    ];
    let (sin, cos) = (180.0f64 - 37.0).to_radians().sin_cos();
    [
        32.5 + (cos * p[0] + sin * p[2]) * 0.9375 / 16.0,
        16.0 + p[1] * 0.9375 / 16.0,
        -31.5 + (-sin * p[0] + cos * p[2]) * 0.9375 / 16.0,
    ]
}

#[test]
fn crossbow_vertices_uvs_and_collection_follow_saved_hand_and_original_matrices() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut renderer = ItemRenderer::open(source(dir.path())).unwrap();
    for version in [3465, 4671, 4903, 5023] {
        for offhand in [false, true] {
            for left_handed in [false, true] {
                let scene = scene(version, offhand, left_handed, None, 1);
                let stacks = collect_item_stacks(&scene, EntityCatalog::builtin().unwrap());
                assert_eq!(
                    stacks.len(),
                    1,
                    "{version} offhand={offhand} left={left_handed}"
                );
                renderer.prepare(&stacks[0].0, version);
                let output = attachments(&scene, Some(&renderer.snapshot()));
                assert_eq!(output.attachments, 1);
                assert_eq!(output.quads.len(), 1);
                assert!(!output.invalid && !output.missing_item && !output.missing_special_handler);
                let q = &output.quads[0];
                assert!(q.texture >= 7);
                for (raw, uv) in [
                    ([16.0, 0.0, 0.0], [0.0, 1.0]),
                    ([16.0, 16.0, 0.0], [0.0, 0.0]),
                    ([0.0, 16.0, 0.0], [1.0, 0.0]),
                    ([0.0, 0.0, 0.0], [1.0, 1.0]),
                ] {
                    let expected = expected_vertex(raw, offhand != left_handed, -12.7958);
                    assert!(
                        q.positions.iter().zip(q.uv).any(|(p, t)| (0..3)
                            .all(|a| (p[a] - expected[a]).abs() < 0.00001)
                            && t == uv),
                        "{version} missing {expected:?} {uv:?}: {:?}",
                        q.positions
                    );
                }
            }
        }
    }
}

fn flying_vertex(raw: [f64; 3], left: bool, allay: bool, charging: bool) -> [f64; 3] {
    let mut local = source_item_and_hand(raw, left);
    let sign = if left { -1.0 } else { 1.0 };
    let point = if allay {
        // Vanilla model-space body at Y=19.5 plus tick-zero bob=0.25.
        [
            local[0] * 0.7 + 0.7,
            24.0 - (19.75 + 1.0 + local[1] * 0.7),
            3.0 + local[2] * 0.7,
        ]
    } else {
        for (value, offset) in local.iter_mut().zip([sign * 0.75, -2.5, 1.25]) {
            *value = (*value + offset) * 0.55;
        }
        let [ax, ay, az]: [f64; 3] = if charging {
            [3.6651914, sign * 0.2617994, -sign * (0.47123888 + 0.1)]
        } else {
            [0.0, 0.0, sign * (0.62831855 + 0.1)]
        };
        let (sx, cx) = ax.sin_cos();
        let (sy, cy) = ay.sin_cos();
        let (sz, cz) = az.sin_cos();
        let x = cy * local[0] + sy * (sx * local[1] + cx * local[2]);
        let y = cx * local[1] - sx * local[2];
        let z = -sy * local[0] + cy * (sx * local[1] + cx * local[2]);
        let arm = [cz * x - sz * y - sign * 1.75, sz * x + cz * y + 0.25, z];
        let (s, c) = if charging {
            (0.0, 1.0)
        } else {
            0.15707964_f64.sin_cos()
        };
        [
            arm[0],
            24.0 - (17.5 + c * arm[1] - s * arm[2]),
            s * arm[1] + c * arm[2],
        ]
    };
    let (sin, cos) = (180.0f64 - 37.0).to_radians().sin_cos();
    [
        32.5 + (cos * point[0] + sin * point[2]) / 16.0,
        16.0 + point[1] / 16.0,
        -31.5 + (-sin * point[0] + cos * point[2]) / 16.0,
    ]
}

#[test]
fn flying_mob_items_follow_original_body_and_arm_matrices_for_both_hands() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut renderer = ItemRenderer::open(source(dir.path())).unwrap();
    for version in [3465, 4556, 4671, 4903] {
        for id in ["minecraft:allay", "minecraft:vex"] {
            let charging_states: &[_] = if id == "minecraft:allay" {
                &[false]
            } else {
                &[false, true]
            };
            for &charging in charging_states {
                for offhand in [false, true] {
                    for left_handed in [false, true] {
                        let mut scene = scene(version, offhand, left_handed, None, 1);
                        let entity = &mut scene.regions[0].entities[0];
                        entity.id = id.into();
                        entity.data.insert("Invisible".into(), NbtValue::Byte(1));
                        if charging && id == "minecraft:vex" {
                            entity.data.insert("VexFlags".into(), NbtValue::Byte(1));
                        }
                        let stacks = collect_item_stacks(&scene, EntityCatalog::builtin().unwrap());
                        assert_eq!(stacks.len(), 1);
                        renderer.prepare(&stacks[0].0, version);
                        let output = attachments(&scene, Some(&renderer.snapshot()));
                        assert_eq!(output.attachments, 1);
                        assert_eq!(output.quads.len(), 1);
                        assert!(
                            !output.invalid
                                && !output.missing_item
                                && !output.missing_special_handler
                        );
                        for (raw, uv) in [
                            ([16.0, 0.0, 0.0], [0.0, 1.0]),
                            ([16.0, 16.0, 0.0], [0.0, 0.0]),
                            ([0.0, 16.0, 0.0], [1.0, 0.0]),
                            ([0.0, 0.0, 0.0], [1.0, 1.0]),
                        ] {
                            let expected = flying_vertex(
                                raw,
                                offhand != left_handed,
                                id == "minecraft:allay",
                                charging,
                            );
                            let q = &output.quads[0];
                            assert!(
                                q.positions
                                    .iter()
                                    .zip(q.uv)
                                    .any(|(p, t)| (0..3)
                                        .all(|axis| (p[axis] - expected[axis]).abs() < 0.00001)
                                        && t == uv),
                                "{version} {id} left={left_handed} off={offhand} charging={charging}: {expected:?}; {:?}",
                                q.positions
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn flying_mob_empty_equipment_never_collects_or_renders_phantom_items() {
    for version in [3465, 4903] {
        for id in ["minecraft:allay", "minecraft:vex"] {
            let mut scene = scene(version, false, false, None, 0);
            scene.regions[0].entities[0].id = id.into();
            assert!(collect_item_stacks(&scene, EntityCatalog::builtin().unwrap()).is_empty());
            let output = attachments(&scene, None);
            assert!(output.quads.is_empty());
            assert!(!output.missing_item && !output.invalid);
        }
    }
}

#[test]
fn saved_arrow_and_firework_charge_select_the_correct_item_model() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut renderer = ItemRenderer::open(source(dir.path())).unwrap();
    for version in [3465, 5023] {
        for (charge, color) in [
            (None, [255, 0, 0, 255]),
            (Some("minecraft:arrow"), [0, 255, 0, 255]),
            (Some("minecraft:firework_rocket"), [0, 0, 255, 255]),
        ] {
            let scene = scene(version, false, false, charge, 1);
            let stacks = collect_item_stacks(&scene, EntityCatalog::builtin().unwrap());
            assert_eq!(stacks.len(), 1);
            let context = blockscope_item::ItemRenderContext::for_stack(
                &stacks[0].0,
                blockscope_item::ItemDisplayContext::ThirdPersonRightHand,
            );
            assert_eq!(context.charged, charge.is_some());
            assert_eq!(
                context.charged_firework,
                charge == Some("minecraft:firework_rocket")
            );
            renderer.prepare(&stacks[0].0, version);
            let snapshot = renderer.snapshot();
            let output = attachments(&scene, Some(&snapshot));
            assert_eq!(output.quads.len(), 1);
            let texture = snapshot
                .textures()
                .get(output.quads[0].texture - 7)
                .unwrap();
            assert_eq!(texture.rgba, color, "{version} {charge:?}");
        }
    }
}

#[test]
fn empty_equipment_is_skipped_and_missing_item_snapshot_is_reported() {
    for version in [3465, 5023] {
        let empty = scene(version, false, false, None, 0);
        assert!(collect_item_stacks(&empty, EntityCatalog::builtin().unwrap()).is_empty());
        assert_eq!(attachments(&empty, None).attachments, 0);
        let equipped = scene(version, false, false, None, 1);
        let output = attachments(&equipped, None);
        assert_eq!(output.attachments, 1);
        assert!(output.quads.is_empty());
        assert!(output.missing_item);
    }
}

#[test]
fn missing_crossbow_model_is_reported_instead_of_counted_as_rendered() {
    let dir = tempfile::tempdir().unwrap();
    let scene = scene(3465, false, false, None, 1);
    let mut renderer = ItemRenderer::open(source(dir.path())).unwrap();
    let stacks = collect_item_stacks(&scene, EntityCatalog::builtin().unwrap());
    renderer.prepare(&stacks[0].0, 3465);
    let output = attachments(&scene, Some(&renderer.snapshot()));
    assert!(output.missing_item);
    assert!(output.quads.is_empty());
}

#[test]
fn full_mesh_preserves_item_atlas_offset_world_vertices_and_attachment_count() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let path = dir
        .path()
        .join("assets/minecraft/textures/entity/illager/pillager.png");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), 64, 64);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&vec![255; 64 * 64 * 4])
        .unwrap();
    let scene = scene(3465, false, false, None, 1);
    let materials = EntityMaterialSet::open(source(dir.path()))
        .unwrap()
        .snapshot(&scene);
    let mut renderer = ItemRenderer::open(source(dir.path())).unwrap();
    for (stack, version) in collect_item_stacks(&scene, EntityCatalog::builtin().unwrap()) {
        renderer.prepare(&stack, version);
    }
    let items = renderer.snapshot();
    let mesh = build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: None,
            entities: &materials,
            items: Some(&items),
            text: None,
            specials: &SpecialEntityRegistry::default(),
            limits: Default::default(),
        },
    )
    .unwrap();
    assert_eq!(mesh.statistics.attachments, 1);
    assert_eq!(mesh.statistics.missing_models, 0);
    assert_eq!(mesh.statistics.missing_textures, 0);
    assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    let mut positions = Vec::new();
    let mut item_quads = 0;
    for page in &mesh.pages {
        for quad in &page.quads {
            if mesh
                .textures
                .get(quad.texture)
                .is_some_and(|t| t.rgba == [255, 0, 0, 255])
            {
                assert!(quad.texture >= materials.textures().len() as u16);
                item_quads += 1;
                positions.extend(page.quad_positions(quad).map(|p| {
                    std::array::from_fn::<_, 3, _>(|i| f64::from(p[i]) + f64::from(page.origin[i]))
                }));
            }
        }
    }
    assert_eq!(item_quads, 1);
    for raw in [
        [0.0, 0.0, 0.0],
        [0.0, 16.0, 0.0],
        [16.0, 0.0, 0.0],
        [16.0, 16.0, 0.0],
    ] {
        let expected = expected_vertex(raw, false, -12.7958);
        assert!(
            positions
                .iter()
                .any(|p| (0..3).all(|i| (p[i] - expected[i]).abs() < 0.00001))
        );
    }
}

#[test]
fn explicit_vex_charging_flag_selects_the_body_texture_in_the_full_mesh() {
    let dir = tempfile::tempdir().unwrap();
    for (name, color) in [
        ("vex", [255, 0, 0, 255]),
        ("vex_charging", [0, 255, 0, 255]),
    ] {
        let path = dir.path().join(format!(
            "assets/minecraft/textures/entity/illager/{name}.png"
        ));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&color)
            .unwrap();
    }
    let materials = EntityMaterialSet::open(source(dir.path())).unwrap();
    for charging in [false, true] {
        let mut scene = scene(4903, false, false, None, 0);
        let entity = &mut scene.regions[0].entities[0];
        entity.id = "minecraft:vex".into();
        entity
            .data
            .insert("VexFlags".into(), NbtValue::Byte(i8::from(charging)));
        let snapshot = materials.snapshot(&scene);
        let mesh = build_entity_mesh(
            &scene,
            &EntityMeshInputs {
                materials: None,
                entities: &snapshot,
                items: None,
                text: None,
                specials: &SpecialEntityRegistry::default(),
                limits: Default::default(),
            },
        )
        .unwrap();
        assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
        assert!(mesh.pages.iter().any(|page| !page.quads.is_empty()));
        let expected = if charging {
            [0, 255, 0, 255]
        } else {
            [255, 0, 0, 255]
        };
        for page in &mesh.pages {
            for quad in &page.quads {
                assert_eq!(mesh.textures.get(quad.texture).unwrap().rgba, expected);
            }
        }
    }
}

#[test]
fn attachment_context_defaults_to_fixed_and_rejects_unknown_contexts() {
    use blockscope_entity::{Attachment, AttachmentItemContext};
    let value = json!({"kind":"item", "source":"Item"});
    let attachment: Attachment = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(attachment.item_context, AttachmentItemContext::Fixed);
    for (name, expected) in [
        (
            "third_person_right_hand",
            AttachmentItemContext::ThirdPersonRightHand,
        ),
        (
            "third_person_left_hand",
            AttachmentItemContext::ThirdPersonLeftHand,
        ),
    ] {
        let mut value = value.clone();
        value["itemContext"] = json!(name);
        let attachment: Attachment = serde_json::from_value(value).unwrap();
        assert_eq!(attachment.item_context, expected);
    }
    let mut invalid = value;
    invalid["itemContext"] = json!("guess_hand");
    assert!(serde_json::from_value::<Attachment>(invalid).is_err());
}
