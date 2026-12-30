use super::super::{Background, TileJob, render_translucent_tile};
use super::*;
use crate::rasterizer::project::Sampling;

#[test]
fn ss3_display_uses_same_mip_in_deep_and_tile_replay() {
    let options = RenderOptions {
        width: 16,
        height: 18,
        supersample: 3,
        padding: 0.,
        ..Default::default()
    };
    let camera = Camera::new(
        &blockscope_scene::Bounds {
            min: [0; 3],
            max_exclusive: [1; 3],
        },
        &options,
    )
    .unwrap();
    let mut set = TextureSet::new();
    let mut t = Triangle::for_test(0.);
    t.sampling = Sampling::Filter;
    t.large = true;
    // Exactly one source texel per output pixel along U.
    t.points = [[0.; 3], [48., 0., 0.], [0., 53., 0.]];
    t.uvs = [[0., 0.], [1., 0.], [0., 1.]].map(blockscope_mesh::encode_uv);
    t.texture = set
        .insert_rgba(16, 16, [255, 0, 0, 128, 0, 0, 255, 128].repeat(128))
        .unwrap();
    let make = || {
        StreamTile::new(
            TileJob {
                index: 0,
                x0: 0,
                y0: 0,
                width: 8,
                height: 8,
            },
            Background::Transparent,
        )
    };
    let mut tile = make();
    let triangles = [t];
    render_translucent_tile(&mut tile, &triangles, 0..1, &options, Some(&set), &camera);
    let deep = Mutex::new(make());
    assert!(resolve(
        std::slice::from_ref(&deep),
        &triangles,
        &Workers::new(1),
        &set,
        &camera,
        8
    ));
    assert_eq!(deep.into_inner().unwrap().colors[0], tile.colors[0]);
}

#[test]
fn a_rounding_boundary_requires_the_tail() {
    // The two possible destinations straddle the 127/128 boundary.
    let front = [[0.5, 0., 0., 0.25]; PREFIX];
    let outputs = [0., 1.].map(|v| {
        let mut dst = [v, v, v, 1.];
        for &s in &front {
            blend(&mut dst, s);
        }
        to_u8(dst[0])
    });
    assert_eq!(outputs, [127, 128]);
    assert!(certified(&front).is_none());
}

#[test]
fn crossed_planes_open_edges_and_equal_depth_follow_tile_order_above_one_million() {
    let options = RenderOptions {
        width: 8,
        height: 8,
        padding: 0.,
        supersample: 1,
        ..Default::default()
    };
    let camera = Camera::new(
        &blockscope_scene::Bounds {
            min: [0; 3],
            max_exclusive: [1; 3],
        },
        &options,
    )
    .unwrap();
    let mut set = TextureSet::new();
    let texture = set.insert_rgba(1, 1, vec![255, 255, 255, 102]).unwrap();
    let mut triangles: Vec<_> = (0..100)
        .map(|i| Triangle {
            sampling: Sampling::Regular,
            large: i % 5 != 0,
            points: [[0., 0., 0.], [8., 0., 0.], [0., 8., 0.]],
            plane: if i % 3 == 0 { 1 } else { 3 },
            color: if i % 2 == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            },
            shade: 1.,
            ao: [3; 3],
            uvs: [[0; 2]; 3],
            texture,
            depth_key: 1.,
        })
        .collect();
    let make = || {
        StreamTile::new(
            TileJob {
                index: 0,
                x0: 0,
                y0: 0,
                width: 8,
                height: 8,
            },
            Background::Transparent,
        )
    };
    let mut reference = make();
    render_translucent_tile(
        &mut reference,
        &triangles,
        0..triangles.len(),
        &options,
        Some(&set),
        &camera,
    );
    let tile = Mutex::new(make());
    // Extra submissions miss this tile. Their count must not disable
    // prefix certification for the visible stack.
    let mut outside = triangles[0].clone();
    outside.points = [[9., 9., 0.], [10., 9., 0.], [9., 10., 0.]];
    triangles.resize((1 << 20) + 1, outside);
    render_memory(
        std::slice::from_ref(&tile),
        &triangles,
        &options,
        &Workers::new(1),
        Some(&set),
        &camera,
        None,
    );
    let actual = tile.into_inner().unwrap();
    assert_eq!(actual.colors.len(), reference.colors.len());
    assert!(actual.counters.pixels_written < reference.counters.pixels_written);
    for (a, b) in actual.colors.iter().zip(&reference.colors) {
        assert_eq!(a.map(to_u8), b.map(to_u8));
    }
}
