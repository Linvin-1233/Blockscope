use super::*;
use crate::Camera;
use blockscope_scene::Bounds;

fn camera() -> Camera {
    Camera::new(
        &Bounds {
            min: [0; 3],
            max_exclusive: [1; 3],
        },
        &Default::default(),
    )
    .unwrap()
}

#[test]
fn clipped_hidden_spans_count_the_same_samples_in_both_windings() {
    let camera = camera();
    let depths = [-100.; 17 * 13];
    for origin in [0, 7, (1 << 20) - 48] {
        let tile = DepthTile {
            camera: &camera,
            depths: &depths,
            x0: origin,
            y0: origin,
            width: 17,
            height: 13,
        };
        let mut counted = 0;
        for left in [-1.25, 0.125, 3.4375, 6.49, 8.501] {
            for top in [-4.25, 0.125, 1.75, 4.875] {
                let mut points = [[left, top, 1.], [20.125, 3.75, 2.], [7.125, 16.75, 3.]]
                    .map(|[x, y, z]| [f64::from(origin) + x, f64::from(origin) + y, z]);
                for _ in 0..2 {
                    let [a, b, c] = points;
                    let mut expected = 0;
                    let positive = edge(a, b, c) > 0.;
                    for y in origin..origin + tile.height {
                        for x in origin..origin + tile.width {
                            let p = [f64::from(x) + 0.5, f64::from(y) + 0.5, 0.];
                            if [edge(a, b, p), edge(b, c, p), edge(c, a, p)]
                                .into_iter()
                                .all(|w| if positive { w >= 0. } else { w <= 0. })
                            {
                                expected += 1;
                            }
                        }
                    }
                    if let Some(n) = tile.hidden_count(&points, None) {
                        assert_eq!(n, expected, "{points:?}");
                        counted += 1;
                    }
                    points.swap(1, 2);
                }
            }
        }
        assert!(
            counted >= 20,
            "ordinary clipped triangles should be classified"
        );
    }
}

#[test]
fn visible_holes_depth_ties_and_uncertain_edges_reach_the_pixel_loop() {
    let camera = camera();
    let points = [[0.125, 0.125, 1.], [6.75, 0.125, 1.], [0.125, 6.75, 1.]];
    let hidden = |z: f64, points: [[f64; 3]; 3]| {
        let mut depths = [0.; 64];
        depths[2 * 8 + 2] = z;
        DepthTile {
            camera: &camera,
            depths: &depths,
            x0: 0,
            y0: 0,
            width: 8,
            height: 8,
        }
        .hidden_count(&points, None)
    };
    assert_eq!(hidden(0.0, points), Some(21));
    for z in [1.0, 2.0, f64::INFINITY, f64::NAN] {
        assert_eq!(hidden(z, points), None);
    }
    for x in [0.5_f64.next_down(), 0.5, 0.5_f64.next_up()] {
        let mut edge = points;
        edge[0][0] = x;
        edge[2][0] = x;
        assert_eq!(hidden(0., edge), None);
    }
    let mut invalid = points;
    invalid[1][2] = f64::NAN;
    assert_eq!(hidden(0., invalid), None);
    let mut large = points;
    large[1][0] = 100_000.;
    assert_eq!(hidden(0., large), None);
}
