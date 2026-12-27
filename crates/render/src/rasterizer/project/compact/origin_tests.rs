use super::*;
use crate::RenderOptions;
use blockscope_scene::Bounds;

#[test]
fn local_geometry_keeps_world_bits_when_camera_center_rounds_either_way() {
    for offset in [-29_000_000i64, 0, 29_000_000] {
        for shift in [-0.51, -0.5, -0.49, 0.125, 0.49, 0.5, 0.51] {
            let camera = Camera::new(
                &Bounds {
                    min: [offset - 8; 3],
                    max_exclusive: [offset + 8; 3],
                },
                &RenderOptions {
                    camera_target: Some([
                        offset as f64 + shift,
                        offset as f64 - 0.375,
                        offset as f64 + 0.625,
                    ]),
                    yaw: 31.,
                    elevation: 27.,
                    ..Default::default()
                },
            )
            .unwrap();
            let origin = camera.center().map(f64::round);
            let tiny = f32::EPSILON * 0.0625;
            let shapes = [
                [
                    [0.25, -2., 1.5],
                    [0.25, 3., 1.5],
                    [0.25, 3., 4.],
                    [0.25, -2., 4.],
                ],
                [
                    [-1.25, 0.5, 1.],
                    [2.5, -0.75, 1.25],
                    [0.25, 1.5, 3.],
                    [-0.5, 2.25, 2.75],
                ],
                [
                    [tiny, 0.5, 1.],
                    [tiny, 1.5, 1.],
                    [tiny, 1.5, 2.],
                    [tiny, 0.5, 2.],
                ],
            ];
            for (shape, local) in shapes.into_iter().enumerate() {
                let world = local.map(|p| restore(p, origin));
                let stored = lossless_points(world, &camera).unwrap();
                for indices in [[0, 1, 2], [0, 2, 3]] {
                    let expected = indices.map(|i| camera.project(world[i]));
                    let expected_plane = Plane::through(&indices.map(|i| world[i]), &camera);
                    let mut triangle = Triangle::for_test(0.25);
                    (triangle.plane, triangle.points) =
                        encode(Some(&stored), indices, &world, expected, &camera);
                    let (tile, restored) = Triangle::decode_record(&triangle.encode_record(123));
                    let (actual, plane) = restored.cpu_geometry(&camera);
                    assert_eq!(tile, 123);
                    assert_eq!(
                        actual.map(|p| p.map(f64::to_bits)),
                        expected.map(|p| p.map(f64::to_bits))
                    );
                    assert_eq!(plane.is_some(), shape != 1);
                    if let (Some(actual), Some(expected)) = (plane, expected_plane) {
                        for xy in [[0.5, 0.5], [149.25, 271.75], [-13., 901.125]] {
                            assert_eq!(
                                actual.depth(&camera, xy).to_bits(),
                                expected.depth(&camera, xy).to_bits()
                            );
                        }
                    }
                }
            }
        }
    }
}
