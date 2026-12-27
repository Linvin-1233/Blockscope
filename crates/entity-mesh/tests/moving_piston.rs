use blockscope_entity_mesh::{
    EntityContentOptions, PreparedSceneMesh, ScenePreparationOptions, prepare_scene_mesh,
};
use blockscope_material::{AssetSource, MaterialSet};
use blockscope_mesh::{MeshLimits, RenderLayer};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockEntity, BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
use serde_json::json;
use std::{fs, path::Path};

fn payload(
    block: &str,
    properties: &[(&str, &str)],
    facing: i32,
    progress: f32,
    extending: bool,
    source: bool,
) -> NbtCompound {
    let mut state = NbtCompound::default();
    state.insert(
        "Name".into(),
        NbtValue::String(format!("minecraft:{block}")),
    );
    let mut state_properties = NbtCompound::default();
    for &(name, value) in properties {
        state_properties.insert(name.into(), NbtValue::String(value.into()));
    }
    if !properties.is_empty() {
        state.insert("Properties".into(), NbtValue::Compound(state_properties));
    }
    let mut data = NbtCompound::default();
    data.insert("blockState".into(), NbtValue::Compound(state));
    data.insert("facing".into(), NbtValue::Int(facing));
    data.insert("progress".into(), NbtValue::Float(progress));
    data.insert("extending".into(), NbtValue::Byte(i8::from(extending)));
    data.insert("source".into(), NbtValue::Byte(i8::from(source)));
    data
}

fn scene(data_version: i32, data: Option<NbtCompound>) -> Scene {
    Scene::new(
        SceneMetadata {
            minecraft_data_version: data_version,
            litematic_version: 7,
            ..Default::default()
        },
        vec![Region {
            name: "piston".into(),
            origin: [-32, 1, 0],
            size: [1; 3],
            data_version,
            palette: vec![BlockStateKey::new(
                "minecraft:moving_piston",
                [
                    ("facing".into(), "east".into()),
                    ("type".into(), "sticky".into()),
                ]
                .into(),
            )],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            block_entities: data
                .map(|data| BlockEntity {
                    id: "minecraft:piston".into(),
                    local_pos: [0; 3],
                    data,
                })
                .into_iter()
                .collect(),
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        Vec::new(),
    )
    .unwrap()
}

// Distinct textures and local bounds expose selection, remapping and translation independently.
fn assets(root: &Path) -> MaterialSet {
    let root = root.join("assets/minecraft");
    for (block, variants) in [
        ("gold_block", json!({"": {"model": "minecraft:block/gold"}})),
        (
            "piston_head",
            json!({
                "facing=east,short=true,type=sticky": {"model": "minecraft:block/short"},
                "facing=east,short=false,type=sticky": {"model": "minecraft:block/long"}
            }),
        ),
        (
            "sticky_piston",
            json!({"extended=true,facing=east": {"model": "minecraft:block/base"}}),
        ),
    ] {
        fs::create_dir_all(root.join("blockstates")).unwrap();
        fs::write(
            root.join(format!("blockstates/{block}.json")),
            json!({"variants": variants}).to_string(),
        )
        .unwrap();
    }
    for (name, x_min, x_max, rgba) in [
        ("gold", 0, 16, [255, 192, 0, 255]),
        ("short", 8, 16, [0, 255, 0, 144]),
        ("long", 0, 16, [0, 128, 0, 255]),
        ("base", 0, 12, [80, 80, 80, 255]),
    ] {
        fs::create_dir_all(root.join("models/block")).unwrap();
        fs::write(
            root.join(format!("models/block/{name}.json")),
            json!({
                "textures": {"all": format!("minecraft:block/{name}")},
                "elements": [{
                    "from": [x_min, 0, 0], "to": [x_max, 16, 16],
                    "faces": {"up": {"uv": [2, 4, 8, 12], "texture": "#all", "cullface": "up"}}
                }]
            })
            .to_string(),
        )
        .unwrap();
        fs::create_dir_all(root.join("textures/block")).unwrap();
        let file = fs::File::create(root.join(format!("textures/block/{name}.png"))).unwrap();
        let mut encoder = png::Encoder::new(file, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgba)
            .unwrap();
    }
    let mut source = AssetSource::new();
    source
        .add_dir(root.parent().unwrap().parent().unwrap())
        .unwrap();
    MaterialSet::open(source).unwrap()
}

fn prepare(scene: &Scene, assets: Option<&MaterialSet>, details: bool) -> PreparedSceneMesh {
    prepare_scene_mesh(
        scene,
        assets,
        &MeshLimits::default(),
        ScenePreparationOptions {
            content: EntityContentOptions {
                include_entities: false,
                include_block_entity_details: details,
            },
            threads: 1,
            ..Default::default()
        },
        None,
    )
    .unwrap()
}

fn surfaces(mesh: &PreparedSceneMesh) -> Vec<([f32; 2], [u8; 4], RenderLayer)> {
    mesh.mesh
        .pages
        .iter()
        .flat_map(|page| {
            page.quads.iter().map(|quad| {
                let positions = page.quad_positions(quad);
                let xs = positions.map(|p| p[0] + page.origin[0] as f32);
                let texture = mesh.textures.get(quad.texture).unwrap();
                assert_eq!(
                    quad.uvs.map(|uv| uv[0]).into_iter().max().unwrap()
                        - quad.uvs.map(|uv| uv[0]).into_iter().min().unwrap(),
                    1536
                );
                (
                    [
                        xs.into_iter().reduce(f32::min).unwrap(),
                        xs.into_iter().reduce(f32::max).unwrap(),
                    ],
                    texture.rgba[..4].try_into().unwrap(),
                    quad.layer,
                )
            })
        })
        .collect()
}

#[test]
fn carried_block_moves_without_inventing_a_head_and_expands_bounds() {
    let root = tempfile::tempdir().unwrap();
    let assets = assets(root.path());
    let scene = scene(3463, Some(payload("gold_block", &[], 5, 0.5, true, false)));
    let result = prepare(&scene, Some(&assets), true);
    assert_eq!(
        surfaces(&result),
        vec![([-32.5, -31.5], [255, 192, 0, 255], RenderLayer::Opaque)]
    );
    assert_eq!(result.render_bounds.min, [-33, 1, 0]);
    assert!(result.report.diagnostics.is_empty());

    let disabled = prepare(&scene, Some(&assets), false);
    assert_eq!(disabled.mesh.statistics.quads, 0);
    assert_eq!(disabled.render_bounds, scene.bounds);

    let content = EntityContentOptions {
        include_entities: false,
        include_block_entity_details: true,
    };
    for (limits, max_texture_bytes, expected_code) in [
        (
            MeshLimits {
                max_quads: 0,
                ..Default::default()
            },
            u64::MAX,
            "ENTITY_MESH_LIMIT",
        ),
        (MeshLimits::default(), 3, "ASSET_LIMIT"),
    ] {
        let error = prepare_scene_mesh(
            &scene,
            Some(&assets),
            &limits,
            ScenePreparationOptions {
                content,
                threads: 1,
                max_texture_bytes,
                ..Default::default()
            },
            None,
        )
        .err()
        .expect("saved geometry and textures must count toward the existing budgets");
        assert_eq!(error.code, expected_code);
    }
}

#[test]
fn overlapping_piston_records_only_render_for_the_cell_owner() {
    let root = tempfile::tempdir().unwrap();
    let assets = assets(root.path());
    let old = scene(3463, Some(payload("gold_block", &[], 5, 0.5, true, false)));
    let new = scene(3463, Some(payload("gold_block", &[], 5, 0.25, true, false)));
    let overlapping = |mut last: Region| {
        last.name = "final".into();
        Scene::new(
            old.metadata.clone(),
            vec![old.regions[0].clone(), last],
            Vec::new(),
        )
        .unwrap()
    };

    let mut outcomes = Vec::new();
    for block in ["stone", "air"] {
        let mut last = new.regions[0].clone();
        last.palette[0] = BlockStateKey::simple(format!("minecraft:{block}"));
        last.block_entities.clear();
        let result = prepare(&overlapping(last), Some(&assets), true);
        outcomes.push((
            block,
            result.mesh.statistics.quads,
            result.report.entities.quads,
        ));
    }
    assert_eq!(outcomes, [("stone", 6, 0), ("air", 0, 0)]);

    let result = prepare(&overlapping(new.regions[0].clone()), Some(&assets), true);
    assert_eq!(
        surfaces(&result),
        vec![([-32.75, -31.75], [255, 192, 0, 255], RenderLayer::Opaque)]
    );
}

#[test]
fn hidden_piston_records_keep_validation_without_loading_carried_models() {
    let root = tempfile::tempdir().unwrap();
    let assets = assets(root.path());
    let mut valid = scene(3463, Some(payload("gold_block", &[], 5, 0.5, true, false)));
    let mut invalid = valid.regions[0].clone();
    invalid.name = "invalid".into();
    invalid.block_entities[0]
        .data
        .insert("facing".into(), NbtValue::Int(6));
    let mut air = invalid.clone();
    air.name = "air".into();
    air.palette[0] = BlockStateKey::simple("minecraft:air");
    air.block_entities.clear();
    valid.regions.extend([invalid, air]);
    let scene = Scene::new(valid.metadata, valid.regions, Vec::new()).unwrap();

    let result = prepare_scene_mesh(
        &scene,
        Some(&assets),
        &MeshLimits::default(),
        ScenePreparationOptions {
            content: EntityContentOptions {
                include_entities: false,
                include_block_entity_details: true,
            },
            max_texture_bytes: 3,
            threads: 1,
            ..Default::default()
        },
        None,
    )
    .unwrap();

    assert_eq!(result.mesh.statistics.quads, 0);
    assert_eq!(result.report.entities.block_entities, 2);
    assert_eq!(result.report.entities.rendered_block_entities, 0);
    assert_eq!(result.report.diagnostics.len(), 1);
    let diagnostic = &result.report.diagnostics[0];
    assert_eq!(diagnostic.region, "invalid");
    assert_eq!(diagnostic.code, "ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE");
    assert!(diagnostic.message.contains("facing:"));
}

#[test]
fn extension_and_retraction_select_different_head_phases() {
    let root = tempfile::tempdir().unwrap();
    let assets = assets(root.path());
    let head = [("facing", "east"), ("type", "sticky"), ("short", "false")];
    let extending = scene(
        5023,
        Some(payload("piston_head", &head, 5, 0.5, true, true)),
    );
    assert_eq!(
        surfaces(&prepare(&extending, Some(&assets), true)),
        vec![([-32.0, -31.5], [0, 255, 0, 144], RenderLayer::Cutout)]
    );

    let base = [("facing", "east"), ("extended", "false")];
    for (progress, expected) in [
        (
            0.25,
            ([-31.25, -30.25], [0, 128, 0, 255], RenderLayer::Opaque),
        ),
        (0.5, ([-31.0, -30.5], [0, 255, 0, 144], RenderLayer::Cutout)),
    ] {
        let retracting = scene(
            5023,
            Some(payload("sticky_piston", &base, 5, progress, false, true)),
        );
        let result = prepare(&retracting, Some(&assets), true);
        assert_eq!(
            surfaces(&result),
            vec![
                expected,
                ([-32.0, -31.25], [80, 80, 80, 255], RenderLayer::Opaque)
            ]
        );
        assert_eq!(result.render_bounds.max_exclusive, [-30, 2, 1]);
        assert!(result.report.diagnostics.is_empty());
    }
}

#[test]
fn absent_and_empty_records_stay_empty_and_invalid_fields_are_diagnosed() {
    for record in [None, Some(NbtCompound::default())] {
        let result = prepare(&scene(5023, record), None, true);
        assert_eq!(result.mesh.statistics.quads, 0);
        assert!(result.report.diagnostics.is_empty());
    }

    for (field, value) in [
        ("progress", NbtValue::Float(f32::NAN)),
        ("facing", NbtValue::Int(6)),
        ("source", NbtValue::Byte(2)),
        (
            "blockState",
            NbtValue::String("minecraft:gold_block".into()),
        ),
    ] {
        let mut data = payload("gold_block", &[], 5, 0.5, true, false);
        data.insert(field.into(), value);
        let invalid = scene(5023, Some(data));
        let result = prepare(&invalid, None, true);
        assert_eq!(result.mesh.statistics.quads, 0);
        assert_eq!(result.render_bounds, invalid.bounds);
        assert_eq!(result.report.diagnostics.len(), 1);
        let diagnostic = &result.report.diagnostics[0];
        assert_eq!(diagnostic.code, "ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE");
        assert!(diagnostic.message.contains(&format!("{field}:")));
    }

    let without_assets = scene(5023, Some(payload("piston_head", &[], 5, 0.5, true, true)));
    let result = prepare(&without_assets, None, true);
    assert_eq!(result.mesh.statistics.quads, 0);
    assert_eq!(result.report.diagnostics.len(), 1);
    assert_eq!(
        result.report.diagnostics[0].code,
        "ENTITY_MESH_MISSING_MODEL"
    );
}
