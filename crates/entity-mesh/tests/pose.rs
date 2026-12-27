use blockscope_entity::{ModelBox, ModelFamily, ModelPart, PartsVariant, ResolvedPose};
use blockscope_entity_mesh::{PartsInput, Transform, build_parts};
use blockscope_material::{EntityTexture, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::Rgba;
use blockscope_scene::Entity;
use std::collections::{BTreeMap, BTreeSet};

fn model_box(from: [f32; 3], to: [f32; 3]) -> ModelBox {
    ModelBox {
        from,
        to,
        uv: [0.0, 0.0],
        uv_scale: [1.0; 2],
        visible_faces: [true; 6],
        texture: 0,
        inflate: 0.0,
        mirror: false,
        layer: None,
        visible_when: None,
    }
}

fn family(parts: Vec<ModelPart>) -> ModelFamily {
    ModelFamily {
        id: "test".to_string(),
        texture_size: [64, 64],
        texture_sizes: BTreeMap::new(),
        translation: [0.0; 3],
        parts,
        pose: Default::default(),
        reviewed: false,
        source_version: "1.20".to_string(),
        notes: None,
    }
}

fn material() -> ResolvedEntityMaterial {
    ResolvedEntityMaterial {
        entity_id: "minecraft:test".to_string(),
        variant_id: "default".to_string(),
        kind: blockscope_material::EntityMaterialKind::Parts,
        textures: vec![EntityTexture {
            path: "entity/test".to_string(),
            texture: Some(0),
            tint: Rgba::WHITE,
            transparent: false,
            missing: false,
            optional: false,
        }],
        fallback_color: Rgba::rgb(0x9E, 0x9E, 0x9E),
        known: true,
    }
}

fn input<'a>(
    family: &'a ModelFamily,
    material: &'a ResolvedEntityMaterial,
    textures: &'a TextureSet,
    pose: &'a ResolvedPose,
) -> PartsInput<'a> {
    PartsInput {
        entity: Box::leak(Box::new(Entity {
            id: "minecraft:test".to_string(),
            local_pos: [0.0; 3],
            rotation: [0.0, 0.0],
            motion: None,
            data: Default::default(),
        })),
        state: Box::leak(Box::new(blockscope_entity::EntityState::Default)),
        family,
        parts: Box::leak(Box::new(PartsVariant {
            family: "test".to_string(),
            textures: vec!["entity/test".to_string()],
            texture_selectors: Vec::new(),
            texture_overlays: Vec::new(),
            texture_tints: Vec::new(),
            tint: None,
            scale: 1.0,
            pose: None,
            attachments: Vec::new(),
        })),
        material,
        pose,
        textures,
        texture_offset: 0,
        root: Transform::scale([1.0 / 16.0; 3]),
    }
}

fn pose(part_rotations: BTreeMap<String, [f32; 3]>) -> ResolvedPose {
    ResolvedPose {
        yaw: 0.0,
        pitch: 0.0,
        head_part: None,
        part_rotations,
        part_translations: Default::default(),
        hidden_parts: BTreeSet::new(),
        body_hidden: false,
        scale: 1.0,
    }
}

fn textures() -> TextureSet {
    let mut textures = TextureSet::new();
    textures.insert_rgba(1, 1, vec![255; 4]).unwrap();
    textures
}

#[test]
fn saved_translation_moves_box_vertices_and_attachment_basis_after_rotation() {
    let family = family(vec![ModelPart {
        name: "body".into(),
        pivot: [8.0, 8.0, 8.0],
        rotation: [0.0, 0.0, 90.0],
        scale: [1.0; 3],
        children: Vec::new(),
        boxes: vec![model_box([8.0, 8.0, 8.0], [16.0, 16.0, 16.0])],
        visible_when: None,
    }]);
    let material = material();
    let textures = textures();
    let mut pose = pose(BTreeMap::new());
    pose.part_translations
        .insert("body".into(), [16.0, -8.0, 4.0]);
    let output = build_parts(&input(&family, &material, &textures, &pose));
    let basis = output.part_transforms["body"].apply_point([0.0; 3]);
    assert_eq!(basis, [1.5, 0.0, 0.75]);
    assert!(
        output
            .quads
            .iter()
            .flat_map(|quad| quad.positions)
            .any(|p| {
                (p[0] - 1.5).abs() < 1e-6 && (p[1] - 0.5).abs() < 1e-6 && (p[2] - 0.75).abs() < 1e-6
            })
    );
}

#[test]
fn part_rotation_uses_the_part_pivot() {
    let family = family(vec![ModelPart {
        name: "body".to_string(),
        pivot: [8.0, 8.0, 8.0],
        rotation: [0.0, 0.0, 90.0],
        scale: [1.0; 3],
        children: Vec::new(),
        boxes: vec![model_box([8.0, 8.0, 8.0], [16.0, 16.0, 16.0])],
        visible_when: None,
    }]);
    let material = material();
    let textures = textures();
    let pose = pose(BTreeMap::new());
    let output = build_parts(&input(&family, &material, &textures, &pose));
    let positions = output
        .quads
        .iter()
        .flat_map(|quad| quad.positions)
        .collect::<Vec<_>>();
    assert!(positions.iter().any(|position| {
        (position[0] - 0.5).abs() < 1e-6
            && (position[1] - 1.0).abs() < 1e-6
            && (position[2] - 0.5).abs() < 1e-6
    }));
}

#[test]
fn pose_binding_overrides_the_static_rotation() {
    let family = family(vec![ModelPart {
        name: "body".to_string(),
        pivot: [8.0, 8.0, 8.0],
        rotation: [0.0, 0.0, 0.0],
        scale: [1.0; 3],
        children: Vec::new(),
        boxes: vec![model_box([8.0, 8.0, 8.0], [16.0, 16.0, 16.0])],
        visible_when: None,
    }]);
    let material = material();
    let textures = textures();
    let mut rotations = BTreeMap::new();
    rotations.insert("body".to_string(), [0.0, 0.0, 90.0]);
    let pose = pose(rotations);
    let output = build_parts(&input(&family, &material, &textures, &pose));
    let positions = output
        .quads
        .iter()
        .flat_map(|quad| quad.positions)
        .collect::<Vec<_>>();
    assert!(positions.iter().any(|position| {
        (position[0] - 0.5).abs() < 1e-6
            && (position[1] - 1.0).abs() < 1e-6
            && (position[2] - 0.5).abs() < 1e-6
    }));
}

#[test]
fn hidden_parts_skip_their_children() {
    let child = ModelPart {
        name: "child".to_string(),
        pivot: [0.0; 3],
        rotation: [0.0; 3],
        scale: [1.0; 3],
        children: Vec::new(),
        boxes: vec![model_box([0.0; 3], [8.0; 3])],
        visible_when: None,
    };
    let family = family(vec![
        ModelPart {
            name: "hidden".to_string(),
            pivot: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
            children: vec![child],
            boxes: vec![model_box([0.0; 3], [8.0; 3])],
            visible_when: None,
        },
        ModelPart {
            name: "visible".to_string(),
            pivot: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
            children: Vec::new(),
            boxes: vec![model_box([0.0; 3], [8.0; 3])],
            visible_when: None,
        },
    ]);
    let material = material();
    let textures = textures();
    let mut pose = pose(BTreeMap::new());
    pose.hidden_parts.insert("hidden".to_string());
    let output = build_parts(&input(&family, &material, &textures, &pose));
    assert_eq!(output.boxes, 1);
}

#[test]
fn optional_absent_texture_skips_the_box_without_a_missing_diagnostic() {
    let family = family(vec![ModelPart {
        name: "body".to_string(),
        pivot: [0.0; 3],
        rotation: [0.0; 3],
        scale: [1.0; 3],
        children: Vec::new(),
        boxes: vec![model_box([0.0; 3], [8.0; 3])],
        visible_when: None,
    }]);
    let mut material = material();
    material.textures[0].path = String::new();
    material.textures[0].texture = None;
    material.textures[0].missing = false;
    material.textures[0].optional = true;
    let textures = TextureSet::new();
    let pose = pose(BTreeMap::new());
    let output = build_parts(&input(&family, &material, &textures, &pose));
    assert_eq!(output.boxes, 0);
    assert_eq!(output.missing_textures, 0);
    assert!(output.quads.is_empty());
}
