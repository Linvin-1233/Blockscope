use super::*;
use crate::Camera;
use blockscope_scene::Bounds;

fn glass_samples(mut triangles: Vec<Triangle>, textures: &TextureSet) -> [[u8; 4]; 4] {
    let camera = Camera::new(
        &Bounds {
            min: [0; 3],
            max_exclusive: [1; 3],
        },
        &RenderOptions {
            supersample: 1,
            ..Default::default()
        },
    )
    .unwrap();
    let mut colors = [[0.; 4]; 4];
    for t in &mut triangles {
        *t = Triangle::decode_record(&t.encode_record(0)).1;
    }
    TileBuffer {
        camera: &camera,
        x0: 0,
        y0: 0,
        width: 2,
        height: 2,
        colors: &mut colors,
        depths: &mut [f64::INFINITY; 4],
        counters: &mut TileCounters::default(),
        textures: Some(textures),
        filter: TextureFilter::Nearest,
    }
    .draw_glass(&mut triangles.iter().enumerate().collect::<Vec<_>>());
    colors.map(|c| c.map(to_u8))
}

#[test]
fn transparent_large_sample_preserves_ordinary_glass_order() {
    let mut red = Triangle::for_test(1.);
    red.points = [[0., 0., 0.], [4., 0., 0.], [0., 4., 0.]];
    red.color = [255, 0, 0, 128];
    let mut blue = Triangle::for_test(0.);
    blue.points = red.points.map(|[x, y, _]| [x, y, 1.]);
    blue.color = [0, 0, 255, 128];
    let mut clear = red.clone();
    clear.large = true;
    let mut textures = TextureSet::new();
    clear.texture = textures.insert_rgba(1, 1, vec![255, 255, 255, 0]).unwrap();
    assert_eq!(
        glass_samples(vec![red, blue, clear], &textures)[0],
        [85, 0, 170, 192]
    );
}

#[test]
fn front_parallel_display_strips_share_one_stable_tile_sort() {
    let options = RenderOptions {
        yaw: 0.,
        elevation: 0.,
        ..Default::default()
    };
    let camera = Camera::new(
        &Bounds {
            min: [-1; 3],
            max_exclusive: [1; 3],
        },
        &options,
    )
    .unwrap();
    let triangles = [-1., 1., 1.].map(|depth| {
        let mut t = Triangle::for_test(depth);
        t.sampling = Sampling::Average;
        t.large = true;
        t.plane = 3;
        t.points = [[0., 0., -depth as f32], [8., 0., 0.], [0., 8., 0.]];
        t
    });
    let mut visible: Vec<_> = triangles.iter().enumerate().collect();
    TileBuffer {
        camera: &camera,
        x0: 0,
        y0: 0,
        width: 1,
        height: 1,
        colors: &mut [[0.; 4]],
        depths: &mut [f64::INFINITY],
        counters: &mut TileCounters::default(),
        textures: None,
        filter: TextureFilter::Nearest,
    }
    .draw_glass(&mut visible);
    assert_eq!(visible.iter().map(|v| v.0).collect::<Vec<_>>(), [1, 2, 0]);
}

#[test]
fn translucent_shared_edges_and_diagonals_blend_once() {
    let mut triangles = vec![];
    for x in [-1.5, 0.5] {
        let [a, b, c, d] = [
            [x, -0.5, 0.],
            [x + 2., -0.5, 0.],
            [x + 2., 1.5, 0.],
            [x, 1.5, 0.],
        ];
        for points in [[a, b, c], [a, c, d]] {
            let mut t = Triangle::for_test(0.);
            t.points = points;
            t.color[3] = 128;
            triangles.push(t);
        }
    }
    for sampling in [Sampling::Filter, Sampling::Regular] {
        for t in &mut triangles {
            t.sampling = sampling;
        }
        assert_eq!(
            glass_samples(triangles.clone(), &TextureSet::new()).map(|c| c[3]),
            [128, 128, 0, 0],
            "{sampling:?}"
        );
    }
}

#[test]
fn scaled_display_filters_only_compressed_uv_axis_including_alpha() {
    let mut set = TextureSet::new();
    let mut t = Triangle::for_test(0.);
    t.texture = set
        .insert_rgba(
            2,
            2,
            vec![255, 0, 0, 64, 0, 0, 0, 192, 0, 255, 0, 255, 0, 255, 0, 255],
        )
        .unwrap();
    t.points = [[0., 0., 0.], [3., 0., 0.], [0., 3., 0.]];
    t.uvs = [[0., 0.], [3., 0.], [0., 1.5]].map(blockscope_mesh::encode_uv);
    t.sampling = Sampling::Filter;
    let c = glass_samples(vec![t], &set);
    assert_eq!(c[0], [186, 0, 0, 145]);
    assert_eq!(c[2], [0, 255, 0, 255]);
}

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
                        Sampling::Regular,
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
        Sampling::Regular,
    );
    assert_eq!(colors[5], [5.5 / 8.0, 0.0, 0.0, 1.0]);
    assert_eq!(depths[5], z);
    assert_eq!(colors[6], [0.0; 4]);
    assert_eq!(counters.pixels_tested, 8);
    assert_eq!(counters.pixels_written, 1);
    assert_eq!(counters.samples[0].depth_rejected, 7);
}
