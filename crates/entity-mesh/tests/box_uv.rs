use blockscope_entity::ModelBox;
use blockscope_entity_mesh::{BoxSurface, EntityQuad, box_quads};
use blockscope_mesh::{FaceDirection, RenderLayer, Rgba};

fn model_box() -> ModelBox {
    ModelBox {
        from: [1.0, 2.0, 3.0],
        to: [3.0, 6.0, 9.0],
        uv: [3.0, 5.0],
        uv_scale: [1.0; 2],
        visible_faces: [true; 6],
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
            [[11., 5.], [11., 11.], [13., 11.], [13., 5.]],
        ),
        (
            FaceDirection::Up,
            // Y-up swaps the raw Cube DOWN/UP faces; each retains its UVs.
            [[9., 11.], [9., 5.], [11., 5.], [11., 11.]],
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
                // Cube mirror exchanges X faces, preserving their atlas regions,
                // and reverses the vertex/UV pairs after reflecting geometry.
                let mut normal = face.normal().map(f64::from);
                if mirror {
                    normal[0] = -normal[0];
                }
                let quad = quads.iter().find(|q| q.normal == normal).unwrap();
                let mut expected_uv = pixels.map(|[u, v]| [u / 64.0, v / 32.0]);
                if mirror {
                    expected_uv.reverse();
                }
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

#[test]
fn selected_polygons_do_not_gain_unrequested_backfaces_after_mirroring() {
    let mut cube = model_box();
    cube.visible_faces = [false; 6];
    cube.visible_faces[4] = true;
    for mirror in [false, true] {
        cube.mirror = mirror;
        let result = quads(&cube);
        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].normal,
            [if mirror { 1.0 } else { -1.0 }, 0.0, 0.0]
        );
        assert_valid_winding(&result[0]);
    }
    cube.visible_faces = [false; 6];
    assert!(quads(&cube).is_empty());
}

#[test]
fn atlas_multipliers_change_uv_denominators_without_moving_vertices() {
    let base = model_box();
    let expected = quads(&base);
    let mut scaled = base.clone();
    scaled.uv_scale = [2.0, 0.8];
    let actual = quads(&scaled);
    for (actual, expected) in actual.iter().zip(&expected) {
        assert_eq!(actual.positions, expected.positions);
        assert_eq!(actual.normal, expected.normal);
        for (actual, expected) in actual.uv.iter().zip(expected.uv) {
            assert!((actual[0] - expected[0] / 2.0).abs() < 1e-6);
            assert!((actual[1] - expected[1] / 0.8).abs() < 1e-6);
        }
        assert_valid_winding(actual);
    }
    for value in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        scaled.uv_scale = [value, 1.0];
        assert!(quads(&scaled).is_empty());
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
fn asymmetric_mirror_matches_final_cube_vertices_and_atlas_faces() {
    // Independent final-vertex oracle for Cube(1,2,3, 2,4,6), UV(3,5),
    // normalized to Y-up. In particular +X uses the original WEST rectangle.
    let expected = [
        (
            [0., -1., 0.],
            [[1., 2., 9.], [1., 2., 3.], [3., 2., 3.], [3., 2., 9.]],
            [[13., 5.], [13., 11.], [11., 11.], [11., 5.]],
        ),
        (
            [0., 1., 0.],
            [[1., 6., 3.], [1., 6., 9.], [3., 6., 9.], [3., 6., 3.]],
            [[11., 11.], [11., 5.], [9., 5.], [9., 11.]],
        ),
        (
            [0., 0., -1.],
            [[1., 2., 3.], [1., 6., 3.], [3., 6., 3.], [3., 2., 3.]],
            [[9., 15.], [9., 11.], [11., 11.], [11., 15.]],
        ),
        (
            [0., 0., 1.],
            [[3., 2., 9.], [3., 6., 9.], [1., 6., 9.], [1., 2., 9.]],
            [[17., 15.], [17., 11.], [19., 11.], [19., 15.]],
        ),
        (
            [1., 0., 0.],
            [[3., 2., 3.], [3., 6., 3.], [3., 6., 9.], [3., 2., 9.]],
            [[9., 15.], [9., 11.], [3., 11.], [3., 15.]],
        ),
        (
            [-1., 0., 0.],
            [[1., 2., 9.], [1., 6., 9.], [1., 6., 3.], [1., 2., 3.]],
            [[17., 15.], [17., 11.], [11., 11.], [11., 15.]],
        ),
    ];
    for inflate in [0.0, 0.5, -0.5] {
        let mut cube = model_box();
        cube.mirror = true;
        cube.inflate = inflate;
        let actual = quads(&cube);
        assert_eq!(actual.len(), 6);
        for (normal, positions, pixels) in expected {
            let face = actual.iter().find(|q| q.normal == normal).unwrap();
            let positions = positions.map(|p: [f64; 3]| {
                std::array::from_fn(|axis| {
                    p[axis]
                        + if p[axis] == f64::from(cube.from[axis]) {
                            -f64::from(inflate)
                        } else {
                            f64::from(inflate)
                        }
                })
            });
            assert_eq!(face.positions, positions, "{normal:?}, inflate={inflate}");
            assert_eq!(face.uv, pixels.map(|[u, v]| [u / 64., v / 32.]));
            assert_valid_winding(face);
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
