use blockscope_entity::{ModelFamily, PartsVariant, ResolvedPose};
use blockscope_entity_mesh::{PartsInput, PartsOutput, Transform, build_parts};
use blockscope_material::{EntityMaterialKind, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::Rgba;
use blockscope_scene::Entity;
use serde_json::json;

fn panel(file: &str, id: &str, name: &str) -> PartsOutput {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../entity/data/models/misc")
        .join(format!("{file}.json"));
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut family: ModelFamily = serde_json::from_value(
        raw["families"]
            .as_array()
            .unwrap()
            .iter()
            .find(|family| family["id"] == id)
            .unwrap()
            .clone(),
    )
    .unwrap();
    family.parts[0].children.retain(|part| part.name == name);
    let entity = Entity {
        id: "minecraft:test_vehicle".into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: Default::default(),
    };
    let parts: PartsVariant = serde_json::from_value(json!({
        "family": id, "textures": ["entity/test"]
    }))
    .unwrap();
    let material = ResolvedEntityMaterial {
        entity_id: entity.id.clone(),
        variant_id: "default".into(),
        kind: EntityMaterialKind::Parts,
        textures: Vec::new(),
        fallback_color: Rgba::WHITE,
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
        parts: &parts,
        material: &material,
        pose: &pose,
        textures: &TextureSet::default(),
        texture_offset: 0,
        // Same yaw-zero basis as snapshot::root_transform, in model pixels.
        root: Transform::rotation_y(180.0),
    })
}

fn close(actual: [f64; 3], expected: [f64; 3]) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 1e-4,
            "{actual:?} != {expected:?}"
        );
    }
}

fn assert_vertex_uv(output: &PartsOutput, position: [f64; 3], uv: [f32; 2]) {
    assert!(
        output.quads.iter().any(|quad| {
            (0..4).any(|index| {
                (0..3).all(|axis| (quad.positions[index][axis] - position[axis]).abs() < 1e-4)
                    && (0..2).all(|axis| (quad.uv[index][axis] - uv[axis]).abs() < 1e-6)
            })
        }),
        "missing renderer vertex {position:?} with UV {uv:?}"
    );
}

fn assert_outward_winding(output: &PartsOutput) {
    assert_eq!(output.quads.len(), 6);
    for quad in &output.quads {
        let a = std::array::from_fn::<_, 3, _>(|i| quad.positions[1][i] - quad.positions[0][i]);
        let b = std::array::from_fn::<_, 3, _>(|i| quad.positions[2][i] - quad.positions[0][i]);
        let cross = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        assert!(
            (0..3).map(|i| cross[i] * quad.normal[i]).sum::<f64>() > 0.0,
            "winding disagrees with outward normal: {quad:?}"
        );
    }
}

#[test]
fn boat_front_matches_final_vanilla_renderer_basis_uvs_and_winding() {
    let output = panel("boats", "boat", "front");
    // Independent oracle: baked raw front pivot (15,4,0), then renderer
    // T(0,6,0) RY(180) S(-1,-1,1) RY(90), with no rowing/damage phase.
    close(
        output.part_transforms["front"].apply_point([0.0; 3]),
        [0.0, 2.0, 15.0],
    );
    // Actual baked ModelPart.Cube NORTH polygon vertices, transformed by
    // that renderer matrix. Values were read from the supplied 26.2 jar.
    for (position, uv) in [
        ([-8.0, 9.0, 14.0], [18.0 / 128.0, 29.0 / 64.0]),
        ([8.0, 9.0, 14.0], [2.0 / 128.0, 29.0 / 64.0]),
        ([8.0, 3.0, 14.0], [2.0 / 128.0, 35.0 / 64.0]),
        ([-8.0, 3.0, 14.0], [18.0 / 128.0, 35.0 / 64.0]),
    ] {
        assert_vertex_uv(&output, position, uv);
    }
    assert_outward_winding(&output);
}

#[test]
fn minecart_back_matches_final_vanilla_renderer_basis_uvs_and_winding() {
    let output = panel("minecarts", "minecart", "back");
    // Legacy neutral renderer: T(0,6,0) RY(180) S(-1,-1,1).
    // Unlike a boat there is NO renderer-local extra RY(90).
    close(
        output.part_transforms["back"].apply_point([0.0; 3]),
        [9.0, 2.0, 0.0],
    );
    for (position, uv) in [
        ([8.0, 11.0, 8.0], [18.0 / 64.0, 2.0 / 32.0]),
        ([8.0, 11.0, -8.0], [2.0 / 64.0, 2.0 / 32.0]),
        ([8.0, 3.0, -8.0], [2.0 / 64.0, 10.0 / 32.0]),
        ([8.0, 3.0, 8.0], [18.0 / 64.0, 10.0 / 32.0]),
    ] {
        assert_vertex_uv(&output, position, uv);
    }
    assert_outward_winding(&output);
}
