use super::*;
use crate::Camera;
use blockscope_scene::Bounds;

#[test]
fn clipped_spans_match_closed_edge_tests_at_every_sample() {
    let camera = Camera::new(
        &Bounds {
            min: [0; 3],
            max_exclusive: [1; 3],
        },
        &RenderOptions::default(),
    )
    .unwrap();
    // Include both windings, single-sample slivers, horizontal edges, nearly
    // collinear points, and spans that switch strategy when clipped to a tile.
    let half = 8.5_f64;
    for x in [
        half.next_down(),
        half,
        half.next_up(),
        9.25,
        11.5,
        12.5,
        12.5_f64.next_up(),
        19.5,
        20.5,
        47.0,
        1.0e11,
    ] {
        let a = [8.125, 1.5, 1.0];
        let b = [x, 1.5, 1.0];
        for c in [[x, 13.5, 1.0], [-4.25, 9.75, 1.0], [8.5, 1.5 + 1e-10, 1.0]] {
            for points in [[a, b, c], [c, b, a]] {
                for x0 in [0, 7, 23] {
                    let mut colors = [[0.0; 4]; 16 * 12];
                    let mut depths = [f64::INFINITY; 16 * 12];
                    let mut counters = TileCounters::default();
                    TileBuffer {
                        camera: &camera,
                        x0,
                        y0: 1,
                        width: 16,
                        height: 12,
                        colors: &mut colors,
                        depths: &mut depths,
                        counters: &mut counters,
                        textures: None,
                        filter: TextureFilter::Nearest,
                    }
                    .rasterize_triangle::<false>(
                        &points,
                        &[[1.0; 4]; 3],
                        &[[0.0; 2]; 3],
                        NO_TEXTURE,
                        RenderLayer::Opaque,
                        None,
                    );
                    let [p, q, r] = points;
                    let sign = edge(p, q, r).signum();
                    let mut covered = 0;
                    for (i, depth) in depths.iter().enumerate() {
                        let sample = [
                            f64::from(x0) + (i % 16) as f64 + 0.5,
                            (i / 16) as f64 + 1.5,
                            0.0,
                        ];
                        let hit = [(p, q), (q, r), (r, p)]
                            .iter()
                            .all(|&(a, b)| sign * edge(a, b, sample) >= 0.0);
                        assert_eq!(depth.is_finite(), hit, "{points:?} at {sample:?}");
                        covered += u64::from(hit);
                    }
                    assert_eq!(counters.pixels_tested, covered);
                    assert_eq!(counters.pixels_written, covered);
                }
            }
        }
    }
}

#[test]
fn occluded_prefix_preserves_the_first_visible_sample_and_counters() {
    let camera = Camera::new(
        &Bounds {
            min: [0; 3],
            max_exclusive: [1; 3],
        },
        &RenderOptions {
            yaw: 0.0,
            elevation: 0.0,
            ..RenderOptions::default()
        },
    )
    .unwrap();
    let plane =
        crate::depth::Plane::through(&[[0., 0., 1.], [1., 0., 1.], [1., 1., 1.]], &camera).unwrap();
    let z = plane.depth(&camera, [11.5, 5.5]);
    let mut colors = [[0.0; 4]; 8];
    let mut depths = [z.next_down(); 8];
    depths[5] = z.next_up();
    depths[6] = z;
    let mut counters = TileCounters {
        samples_enabled: true,
        ..Default::default()
    };
    TileBuffer {
        camera: &camera,
        x0: 11,
        y0: 5,
        width: 8,
        height: 1,
        colors: &mut colors,
        depths: &mut depths,
        counters: &mut counters,
        textures: None,
        filter: TextureFilter::Nearest,
    }
    .rasterize_triangle::<false>(
        &[[11., 5.5, 0.], [19., 5.5, 0.], [11., 6.5, 0.]],
        &[[0., 0., 0., 1.], [1., 0., 0., 1.], [0., 0., 0., 1.]],
        &[[0.; 2]; 3],
        NO_TEXTURE,
        RenderLayer::Opaque,
        Some(plane),
    );
    assert_eq!(colors[5], [5.5 / 8.0, 0.0, 0.0, 1.0]);
    assert_eq!(depths[5], z);
    assert_eq!(colors[6], [0.0; 4]);
    assert_eq!(counters.pixels_tested, 8);
    assert_eq!(counters.pixels_written, 1);
    assert_eq!(counters.samples[0].depth_rejected, 7);
}
