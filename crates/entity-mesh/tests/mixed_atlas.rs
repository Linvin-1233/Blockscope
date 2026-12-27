use blockscope_entity::{ModelFamily, PartsVariant, ResolvedPose};
use blockscope_entity_mesh::{PartsInput, Transform, build_parts};
use blockscope_material::{EntityMaterialKind, EntityTexture, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::Rgba;
use blockscope_scene::Entity;

fn family(overrides: &str) -> Result<ModelFamily, serde_json::Error> {
    serde_json::from_str(&format!(
        r#"{{"id":"mixed","textureSize":[32,32],{overrides}
        "parts":[{{"name":"body","boxes":[
            {{"from":[0,0,0],"to":[2,4,6],"uv":[4,8]}},
            {{"from":[0,0,0],"to":[2,4,6],"uv":[4,8],"texture":1}},
            {{"from":[0,0,0],"to":[2,4,6],"uv":[4,8],"texture":2}}
        ]}}],"reviewed":false,"sourceVersion":"test"}}"#
    ))
}

fn emitted(family: &ModelFamily) -> Vec<blockscope_entity_mesh::EntityQuad> {
    emitted_with_root(family, Transform::IDENTITY)
}

fn emitted_with_root(
    family: &ModelFamily,
    root: Transform,
) -> Vec<blockscope_entity_mesh::EntityQuad> {
    let entity = Entity {
        id: "minecraft:test".into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: Default::default(),
    };
    let parts: PartsVariant =
        serde_json::from_str(r#"{"family":"mixed","textures":["base","eyes","wind"]}"#).unwrap();
    let material = ResolvedEntityMaterial {
        entity_id: entity.id.clone(),
        variant_id: "default".into(),
        kind: EntityMaterialKind::Parts,
        textures: (0..3)
            .map(|index| EntityTexture {
                path: format!("test/{index}"),
                texture: Some(index),
                tint: Rgba::WHITE,
                transparent: false,
                missing: false,
                optional: false,
            })
            .collect(),
        fallback_color: Rgba::WHITE,
        known: true,
    };
    let mut textures = TextureSet::new();
    for _ in 0..3 {
        textures.insert_rgba(1, 1, vec![255; 4]).unwrap();
    }
    let pose = ResolvedPose {
        yaw: 0.0,
        pitch: 0.0,
        head_part: None,
        part_rotations: Default::default(),
        part_translations: Default::default(),
        hidden_parts: Default::default(),
        body_hidden: false,
        scale: 1.0,
    };
    build_parts(&PartsInput {
        entity: &entity,
        state: &blockscope_entity::EntityState::Default,
        family,
        parts: &parts,
        material: &material,
        pose: &pose,
        textures: &textures,
        texture_offset: 0,
        root,
    })
    .quads
}

#[test]
fn per_slot_atlas_override_changes_only_uv_normalization_not_geometry() {
    let family = family(r#""textureSizes":{"2":[128,64]},"#)
        .expect("per-slot texture sizes must deserialize");
    let quads = emitted(&family);
    assert_eq!(quads.len(), 18);
    for index in 0..6 {
        assert_eq!(quads[index].positions, quads[index + 12].positions);
        assert_eq!(quads[index].uv, quads[index + 6].uv);
        for vertex in 0..4 {
            assert_eq!(
                quads[index].uv[vertex][0] / 4.0,
                quads[index + 12].uv[vertex][0]
            );
            assert_eq!(
                quads[index].uv[vertex][1] / 2.0,
                quads[index + 12].uv[vertex][1]
            );
        }
    }
}

#[test]
fn absent_atlas_overrides_preserve_legacy_family_dimensions() {
    let quads = emitted(&family("").unwrap());
    for index in 0..6 {
        assert_eq!(quads[index].uv, quads[index + 12].uv);
    }
}

#[test]
fn breeze_wind_uses_128_pixel_atlas_without_resizing_its_cuboid() {
    let document: serde_json::Value =
        serde_json::from_str(include_str!("../../entity/data/models/monster/breeze.json")).unwrap();
    let mut family: ModelFamily = serde_json::from_value(document["families"][0].clone()).unwrap();
    let bottom = family.parts[1].children[0].clone();
    family.parts = vec![bottom];
    family.parts[0].children.clear();
    let quads = emitted(&family);
    assert_eq!(quads.len(), 6);
    let max_u = quads
        .iter()
        .flat_map(|q| q.uv)
        .map(|uv| uv[0])
        .fold(0.0_f32, f32::max);
    let max_v = quads
        .iter()
        .flat_map(|q| q.uv)
        .map(|uv| uv[1])
        .fold(0.0_f32, f32::max);
    assert_eq!(max_u, 21.0 / 128.0);
    assert_eq!(max_v, 95.0 / 128.0);
    let max_y = quads
        .iter()
        .flat_map(|q| q.positions)
        .map(|p| p[1])
        .fold(f64::NEG_INFINITY, f64::max);
    assert_eq!(max_y, 7.0);
}

#[test]
fn dragon_head_mirrored_horn_keeps_west_atlas_after_root_scale_and_rotation() {
    let document: serde_json::Value = serde_json::from_str(include_str!(
        "../../entity/data/models/monster/ender_dragon.json"
    ))
    .unwrap();
    let mut family: ModelFamily = serde_json::from_value(document["families"][0].clone()).unwrap();
    family.parts.retain(|part| part.name == "head");
    let horn = family.parts[0].boxes[2].clone();
    assert!(horn.mirror);
    family.parts[0].boxes = vec![horn];
    family.parts[0].children.clear();
    let root = Transform::scale([1.0 / 16.0; 3]).then(Transform::rotation_y(90.0));
    let quads = emitted_with_root(&family, root);
    assert_eq!(quads.len(), 6);
    let face = quads.iter().find(|q| q.normal[2] < -0.999).unwrap();
    // Original WEST atlas now lies at horn maxX (-3), facing -Z after yaw.
    let expected = [
        [-66.0 / 16.0, 12.0 / 16.0, 3.0 / 16.0],
        [-66.0 / 16.0, 16.0 / 16.0, 3.0 / 16.0],
        [-60.0 / 16.0, 16.0 / 16.0, 3.0 / 16.0],
        [-60.0 / 16.0, 12.0 / 16.0, 3.0 / 16.0],
    ];
    for (point, expected) in face.positions.iter().zip(expected) {
        for axis in 0..3 {
            assert!((point[axis] - expected[axis]).abs() < 1e-12);
        }
    }
    assert_eq!(
        face.uv,
        [[6., 10.], [6., 6.], [0., 6.], [0., 10.]].map(|uv| uv.map(|v| v / 256.0))
    );
}

#[test]
fn scaled_monster_vertices_reproduce_baked_root_translation_without_resizing_uvs() {
    let cases = [
        (
            include_str!("../../entity/data/models/monster/ghast.json"),
            "body",
            4.5,
            [-36.0, -7.144, -36.0],
            [36.0, 64.856, 36.0],
        ),
        (
            include_str!("../../entity/data/models/monster/elder_guardian.json"),
            "head",
            2.35,
            [-14.1, 4.7216, -18.8],
            [14.1, 32.9216, 18.8],
        ),
    ];
    for (json, name, scale, expected_min, expected_max) in cases {
        let document: serde_json::Value = serde_json::from_str(json).unwrap();
        let mut family: ModelFamily =
            serde_json::from_value(document["families"][0].clone()).unwrap();
        // Isolate the first cuboid so independent bounds do not include appendages.
        family.parts.retain(|part| part.name == name);
        family.parts[0].children.clear();
        family.parts[0].boxes.truncate(1);
        let unscaled = emitted(&family);
        let root = Transform::scale([1.0 / 16.0; 3])
            .then(Transform::scale([scale; 3]))
            .then(Transform::translation(family.translation.map(f64::from)));
        let scaled = emitted_with_root(&family, root);
        assert_eq!(scaled.len(), 6);
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for (quad, original) in scaled.iter().zip(&unscaled) {
            assert_eq!(quad.uv, original.uv);
            for point in quad.positions {
                for axis in 0..3 {
                    min[axis] = min[axis].min(point[axis]);
                    max[axis] = max[axis].max(point[axis]);
                }
            }
        }
        for axis in 0..3 {
            assert!(
                (min[axis] - expected_min[axis] / 16.0).abs() < 1e-6,
                "{name}"
            );
            assert!(
                (max[axis] - expected_max[axis] / 16.0).abs() < 1e-6,
                "{name}"
            );
        }
    }
}
