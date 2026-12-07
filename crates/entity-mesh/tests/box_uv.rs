use blockscope_entity::ModelBox;
use blockscope_entity_mesh::{BoxSurface, EntityQuad, box_quads};
use blockscope_mesh::{FaceDirection, RenderLayer, Rgba};

fn model_box() -> ModelBox {
    ModelBox {
        from: [1.0, 2.0, 3.0],
        to: [3.0, 6.0, 9.0],
        uv: [3.0, 5.0],
        texture: 0,
        inflate: 0.0,
        mirror: false,
        layer: None,
        visible_when: None,
    }
}

fn quads(model_box: &ModelBox) -> Vec<EntityQuad> {
    box_quads(
        model_box,
        [64, 32],
        BoxSurface {
            texture: 7,
            color: Rgba::WHITE,
            layer: RenderLayer::Cutout,
        },
    )
}

#[test]
fn all_six_uv_rectangles_use_undeformed_dimensions_for_either_inflate_sign() {
    // Pixel-space fixtures: origin (3, 5), width 2, height 4, depth 6.
    // ModelPart.Cube computes these unwrap offsets from size, not deformation.
    let expected = [
        (
            FaceDirection::Down,
            [[9., 5.], [9., 11.], [11., 11.], [11., 5.]],
        ),
        (
            FaceDirection::Up,
            // Vanilla's up polygon swaps its v parameters, so minZ samples the
            // bottom of the rect and maxZ the top.
            [[11., 11.], [11., 5.], [13., 5.], [13., 11.]],
        ),
        (
            FaceDirection::North,
            [[11., 15.], [11., 11.], [9., 11.], [9., 15.]],
        ),
        (
            FaceDirection::South,
            [[19., 15.], [19., 11.], [17., 11.], [17., 15.]],
        ),
        (
            FaceDirection::West,
            [[3., 15.], [3., 11.], [9., 11.], [9., 15.]],
        ),
        (
            FaceDirection::East,
            [[11., 15.], [11., 11.], [17., 11.], [17., 15.]],
        ),
    ];
    for inflate in [0.5, -0.5] {
        for mirror in [false, true] {
            let mut model_box = model_box();
            model_box.inflate = inflate;
            model_box.mirror = mirror;
            let quads = quads(&model_box);
            assert_eq!(quads.len(), 6);
            for (face, pixels) in expected {
                let quad = quads
                    .iter()
                    .find(|q| q.normal == face.normal().map(f64::from))
                    .unwrap();
                let u_sum = pixels.iter().map(|uv| uv[0]).fold(f32::INFINITY, f32::min)
                    + pixels
                        .iter()
                        .map(|uv| uv[0])
                        .fold(f32::NEG_INFINITY, f32::max);
                let expected_uv =
                    pixels.map(|[u, v]| [if mirror { u_sum - u } else { u } / 64.0, v / 32.0]);
                assert_eq!(
                    quad.uv, expected_uv,
                    "{face:?}, inflate={inflate}, mirror={mirror}"
                );
                assert_valid_winding(quad);
            }
            for axis in 0..3 {
                let min = quads
                    .iter()
                    .flat_map(|q| q.positions)
                    .map(|p| p[axis])
                    .fold(f64::INFINITY, f64::min);
                let max = quads
                    .iter()
                    .flat_map(|q| q.positions)
                    .map(|p| p[axis])
                    .fold(f64::NEG_INFINITY, f64::max);
                assert_eq!(min, f64::from(model_box.from[axis] - inflate));
                assert_eq!(max, f64::from(model_box.to[axis] + inflate));
            }
        }
    }
}

fn assert_valid_winding(quad: &EntityQuad) {
    assert!(quad.positions.iter().flatten().all(|v| v.is_finite()));
    assert!(quad.uv.iter().flatten().all(|v| v.is_finite()));
    for indices in [[0, 1, 2], [0, 2, 3]] {
        let [a, b, c] = indices.map(|index| quad.positions[index]);
        let ab: [f64; 3] = std::array::from_fn(|axis| b[axis] - a[axis]);
        let ac: [f64; 3] = std::array::from_fn(|axis| c[axis] - a[axis]);
        let cross = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        let outward: f64 = cross.iter().zip(quad.normal).map(|(a, b)| a * b).sum();
        assert!(outward > 0.0, "nondegenerate outward triangle: {quad:?}");
    }
}

#[test]
fn zero_thickness_planes_keep_only_the_two_oppositely_wound_faces_on_each_axis() {
    for axis in 0..3 {
        for mirror in [false, true] {
            let mut model_box = model_box();
            model_box.to[axis] = model_box.from[axis];
            model_box.mirror = mirror;
            let plane = quads(&model_box);
            assert_eq!(plane.len(), 2, "axis={axis}, mirror={mirror}");
            for sign in [-1.0, 1.0] {
                let normal = std::array::from_fn(|i| if i == axis { sign } else { 0.0 });
                let face = plane.iter().find(|q| q.normal == normal).unwrap();
                assert_valid_winding(face);
                for position in face.positions {
                    assert_eq!(position[axis], f64::from(model_box.from[axis]));
                }
                // The surviving face spans its two nonzero texture dimensions.
                for component in 0..2 {
                    let min = face
                        .uv
                        .iter()
                        .map(|uv| uv[component])
                        .fold(f32::INFINITY, f32::min);
                    let max = face
                        .uv
                        .iter()
                        .map(|uv| uv[component])
                        .fold(f32::NEG_INFINITY, f32::max);
                    assert!(max > min);
                }
            }
        }
    }
}

#[test]
fn boxes_collapsed_to_a_plane_by_negative_inflate_still_have_finite_uvs() {
    for axis in 0..3 {
        let mut model_box = model_box();
        model_box.to = [5.0, 8.0, 11.0];
        model_box.to[axis] = model_box.from[axis] + 1.0;
        model_box.inflate = -0.5;
        let plane = quads(&model_box);
        assert_eq!(plane.len(), 2, "axis={axis}");
        for face in &plane {
            assert_valid_winding(face);
        }
    }
}

#[test]
fn lines_points_and_inverted_boxes_emit_no_invalid_faces() {
    let mut model_box = model_box();
    for nonzero_axis in 0..3 {
        model_box.to = model_box.from;
        model_box.to[nonzero_axis] += 4.0;
        assert!(quads(&model_box).is_empty());
    }
    model_box.to = model_box.from;
    assert!(quads(&model_box).is_empty());
    model_box.to = [3.0, 6.0, 9.0];
    model_box.to[0] = model_box.from[0] - 1.0;
    assert!(quads(&model_box).is_empty());
}
