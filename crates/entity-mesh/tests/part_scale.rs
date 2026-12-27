use blockscope_entity::{ModelFamily, PartsVariant, ResolvedPose};
use blockscope_entity_mesh::{EntityQuad, PartsInput, Transform, build_parts};
use blockscope_material::{EntityMaterialKind, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::Rgba;
use blockscope_nbt::NbtCompound;
use blockscope_scene::Entity;
use serde_json::{Value, json};

fn build(parts: Value) -> Vec<EntityQuad> {
    let family: ModelFamily = serde_json::from_value(json!({
        "id":"scaled", "textureSize":[64,64], "parts":parts,
        "reviewed":false, "sourceVersion":"26.2"
    }))
    .unwrap();
    let variant: PartsVariant = serde_json::from_value(json!({
        "family":"scaled", "textures":[]
    }))
    .unwrap();
    let entity = Entity {
        id: "minecraft:test".into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: NbtCompound::default(),
    };
    let material = ResolvedEntityMaterial {
        entity_id: entity.id.clone(),
        variant_id: "default".into(),
        kind: EntityMaterialKind::Parts,
        textures: vec![],
        fallback_color: Rgba::new(255, 255, 255, 255),
        known: true,
    };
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
        family: &family,
        parts: &variant,
        material: &material,
        pose: &pose,
        textures: &TextureSet::default(),
        texture_offset: 0,
        root: Transform::IDENTITY,
    })
    .quads
}

fn part(scale: [f64; 3]) -> Value {
    json!({"name":"body", "pivot":[2,3,4], "scale":scale,
        "boxes":[{"from":[2,3,4], "to":[4,6,8], "uv":[7,9]}]})
}

fn close(actual: [f64; 3], expected: [f64; 3]) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 1e-8,
            "{actual:?} != {expected:?}"
        );
    }
}

fn bounds(quads: &[EntityQuad]) -> ([f64; 3], [f64; 3]) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in quads.iter().flat_map(|q| q.positions) {
        for a in 0..3 {
            min[a] = min[a].min(p[a]);
            max[a] = max[a].max(p[a]);
        }
    }
    (min, max)
}

#[test]
fn local_scale_preserves_pivot_and_original_uv_unwrap() {
    let unit = build(json!([part([1.0; 3])]));
    let scaled = build(json!([part([2.0, 0.5, 3.0])]));
    let (min, max) = bounds(&scaled);
    close(min, [2.0, 3.0, 4.0]);
    close(max, [6.0, 4.5, 16.0]);
    for (original, scaled) in unit.iter().zip(scaled) {
        assert_eq!(original.uv, scaled.uv);
    }
}

#[test]
fn child_scale_is_local_then_rotated_and_inherits_parent_scale() {
    let quads = build(json!([{"name":"parent", "pivot":[2,3,4],
        "scale":[2,3,4], "children":[{"name":"child", "pivot":[4,3,4],
        "rotation":[0,0,90], "scale":[2,1,1],
        "boxes":[{"from":[4,3,4],"to":[5,4,5],"uv":[0,0]}]}]}]));
    let (min, max) = bounds(&quads);
    close(min, [4.0, 3.0, 4.0]);
    close(max, [6.0, 9.0, 8.0]);
}

#[test]
fn reflection_reverses_vertex_and_uv_order_and_keeps_outward_winding() {
    let unit = build(json!([part([1.0; 3])]));
    let reflected = build(json!([part([-1.0, 1.0, 1.0])]));
    for (original, reflected) in unit.iter().zip(reflected) {
        let mut expected_uv = original.uv;
        expected_uv.reverse();
        assert_eq!(reflected.uv, expected_uv);
        for (i, p) in reflected.positions.iter().enumerate() {
            let source = original.positions[3 - i];
            close(*p, [4.0 - source[0], source[1], source[2]]);
        }
        let a = reflected.positions[0];
        let b = reflected.positions[1];
        let c = reflected.positions[2];
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cross = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        assert!(
            cross
                .iter()
                .zip(reflected.normal)
                .map(|(a, b)| a * b)
                .sum::<f64>()
                > 0.0
        );
    }
}

#[test]
fn nonuniform_parent_scale_keeps_normals_perpendicular_to_rotated_faces() {
    let quads = build(json!([{"name":"parent","scale":[2,3,4],"children":[
        {"name":"child","rotation":[25,35,45],"boxes":[
            {"from":[0,0,0],"to":[2,3,4],"uv":[0,0]}]}]}]));
    for q in quads {
        for i in [1, 3] {
            let edge = [
                q.positions[i][0] - q.positions[0][0],
                q.positions[i][1] - q.positions[0][1],
                q.positions[i][2] - q.positions[0][2],
            ];
            assert!(
                edge.iter()
                    .zip(q.normal)
                    .map(|(a, b)| a * b)
                    .sum::<f64>()
                    .abs()
                    < 1e-8
            );
        }
    }
}

#[test]
fn two_nested_reflections_restore_original_vertex_and_uv_order() {
    let original = build(json!([part([1.0; 3])]));
    let mut child = part([-1.0, 1.0, 1.0]);
    child["pivot"] = json!([0, 0, 0]);
    let restored = build(json!([{
        "name":"parent", "scale":[-1,1,1], "children":[child]
    }]));
    assert_eq!(original, restored);
}

#[test]
fn scale_defaults_to_unit_and_rejects_zero_or_overflow() {
    let mut implicit = part([1.0; 3]);
    implicit.as_object_mut().unwrap().remove("scale");
    assert_eq!(build(json!([implicit])), build(json!([part([1.0; 3])])));
    for invalid in [
        json!([0, 1, 1]),
        json!([1, 0, 1]),
        json!([1, 1, 0]),
        json!([1e100, 1, 1]),
    ] {
        assert!(
            serde_json::from_value::<blockscope_entity::ModelPart>(
                json!({"name":"bad","scale":invalid})
            )
            .is_err()
        );
    }
}

#[test]
fn small_armor_stand_uses_baked_head_and_base_transforms_without_uv_resizing() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../entity/data/models/misc/armor_stand.json");
    let models: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let families = models["families"].as_array().unwrap();
    let small = families
        .iter()
        .find(|f| f["id"] == "armor_stand_small_exact")
        .expect("actual small armor stand family");
    let adult = families
        .iter()
        .find(|f| f["id"] == "armor_stand_exact")
        .unwrap();
    for (name, min, max) in [
        ("head", [-0.75, 11.25, -0.75], [0.75, 16.5, 0.75]),
        ("base", [-3.0, 0.0, -3.0], [3.0, 0.5, 3.0]),
    ] {
        let p = small["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap();
        let a = adult["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap();
        let quads = build(json!([p]));
        let (actual_min, actual_max) = bounds(&quads);
        close(actual_min, min);
        close(actual_max, max);
        for (small, adult) in quads.iter().zip(build(json!([a]))) {
            assert_eq!(small.uv, adult.uv);
        }
    }
}
