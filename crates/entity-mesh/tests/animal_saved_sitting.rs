use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
use blockscope_entity_mesh::{PartsInput, Transform, build_parts};
use blockscope_material::{EntityMaterialKind, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::collections::BTreeMap;

fn transforms(species: &str, sitting: bool, version: i32) -> BTreeMap<String, Transform> {
    let mut data = NbtCompound::default();
    data.insert("Age".into(), NbtValue::Int(-24000));
    data.insert("Sitting".into(), NbtValue::Byte(i8::from(sitting)));
    data.insert("Owner".into(), NbtValue::IntArray(vec![1, 2, 3, 4]));
    let entity = Entity {
        id: format!("minecraft:{species}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    };
    let resolved = EntityCatalog::builtin().unwrap().resolve(&entity, version);
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("expected historical animal parts");
    };
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("expected historical animal variant");
    };
    build_parts(&PartsInput {
        entity: &entity,
        state: &resolved.state,
        family,
        parts,
        material: &ResolvedEntityMaterial {
            entity_id: entity.id.clone(),
            variant_id: resolved.variant.id.clone(),
            kind: EntityMaterialKind::Parts,
            textures: vec![],
            fallback_color: Rgba::new(255, 255, 255, 255),
            known: true,
        },
        pose: &resolved.pose,
        textures: &TextureSet::default(),
        texture_offset: 0,
        root: Transform::IDENTITY,
    })
    .part_transforms
}

fn check_parts(transforms: &BTreeMap<String, Transform>, expected: &[(&str, [f64; 3], [f64; 3])]) {
    for &(name, origin, up) in expected {
        let transform = transforms[name];
        for (actual, expected) in [
            (transform.apply_point([0.0; 3]), origin),
            (transform.apply_vector([0.0, 1.0, 0.0]), up),
        ] {
            assert!(
                actual
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| (a - b).abs() < 0.000_02),
                "{name}: {actual:?} != {expected:?}"
            );
        }
    }
}

// Part origins and local up vectors from the official 1.21.10 and 1.21.11 baby models
// submitted by CatRenderer and WolfRenderer, in Y-up model pixels.
#[test]
fn historical_kitten_sitting_moves_the_body_head_tails_and_all_four_legs() {
    for version in [4556, 4671] {
        check_kitten(version);
    }
}

fn check_kitten(version: i32) {
    let standing = transforms("cat", false, version);
    check_parts(
        &standing,
        &[
            ("body", [0.0, 4.7968, -4.0], [0.0, 0.0, -0.4]),
            ("left_front_leg", [0.48, 3.9568, -2.0], [0.0, 0.4, 0.0]),
            ("right_front_leg", [-0.48, 3.9568, -2.0], [0.0, 0.4, 0.0]),
            ("left_hind_leg", [0.44, 2.3968, 2.0], [0.0, 0.4, 0.0]),
            ("right_hind_leg", [-0.44, 2.3968, 2.0], [0.0, 0.4, 0.0]),
        ],
    );
    if version == 4556 {
        check_parts(
            &standing,
            &[("tail2", [0.0, 1.5968, 5.6], [0.0, -0.062574, -0.395075])],
        );
    }
    check_parts(
        &transforms("cat", true, version),
        &[
            ("body", [0.0, 6.3968, -2.0], [0.0, 0.282843, -0.282843]),
            ("head", [0.0, 5.5168, -2.6], [0.0, 0.6, 0.0]),
            (
                "left_front_leg",
                [0.48, 3.1568, -2.8],
                [0.0, 0.395075, 0.062574],
            ),
            (
                "right_front_leg",
                [-0.48, 3.1568, -2.8],
                [0.0, 0.395075, 0.062574],
            ),
            ("left_hind_leg", [0.44, 1.1968, 0.4], [0.0, 0.0, 0.4]),
            ("right_hind_leg", [-0.44, 1.1968, 0.4], [0.0, 0.0, 0.4]),
            ("tail1", [0.0, 0.3968, 2.4], [0.0, -0.062574, -0.395075]),
            ("tail2", [0.0, 0.7968, 5.28], [0.0, -0.356403, -0.181596]),
        ],
    );
}

#[test]
fn historical_wolf_pup_sitting_moves_the_torso_tail_and_all_four_legs() {
    for version in [4556, 4671] {
        check_wolf_pup(version);
    }
}

fn check_wolf_pup(version: i32) {
    let standing = transforms("wolf", false, version);
    check_parts(
        &standing,
        &[
            ("body", [0.0, 5.0, 1.0], [0.0, 0.0, -0.5]),
            ("left_front_leg", [0.25, 4.0, -2.0], [0.0, 0.5, 0.0]),
            ("right_front_leg", [-1.25, 4.0, -2.0], [0.0, 0.5, 0.0]),
            ("left_hind_leg", [0.25, 4.0, 3.5], [0.0, 0.5, 0.0]),
            ("right_hind_leg", [-1.25, 4.0, 3.5], [0.0, 0.5, 0.0]),
        ],
    );
    if version == 4556 {
        check_parts(
            &standing,
            &[("tail", [-0.5, 6.0, 4.0], [0.0, -0.078217, -0.493844])],
        );
    }
    check_parts(
        &transforms("wolf", true, version),
        &[
            ("body", [0.0, 3.0, 0.0], [0.0, 0.353553, -0.353553]),
            ("upper_body", [-0.5, 4.0, -1.5], [0.0, 0.154508, -0.475528]),
            (
                "left_front_leg",
                [0.245, 3.5, -2.0],
                [0.0, 0.445503, 0.226995],
            ),
            (
                "right_front_leg",
                [-1.245, 3.5, -2.0],
                [0.0, 0.445503, 0.226995],
            ),
            ("left_hind_leg", [0.25, 0.65, 1.0], [0.0, 0.0, 0.5]),
            ("right_hind_leg", [-1.25, 0.65, 1.0], [0.0, 0.0, 0.5]),
            ("tail", [-0.5, 1.5, 3.0], [0.0, -0.078217, -0.493844]),
        ],
    );
}
