use super::*;
use blockscope_mesh::{Quad, Vertex};
use blockscope_scene::Bounds;

fn page(mode: BillboardMode, normal: [f32; 3], floating: bool, collapsed: usize) -> MeshPage {
    let mut page = MeshPage {
        origin: [0; 3],
        quads: Vec::new(),
        float_positions: Vec::new(),
        float_normals: Vec::new(),
        instances: Vec::new(),
    };
    let shift = if floating { 0.013_579 } else { 0.0 };
    let mut positions = [
        [shift, 0.0, 0.0],
        [1.0 + shift, 0.0, 0.0],
        [1.0 + shift, 1.0, 0.0],
        [shift, 1.0, 0.0],
    ];
    if collapsed == 1 {
        positions[1] = positions[0];
    } else if collapsed == 2 {
        positions[3] = positions[0];
    }
    let uv = [[0, 0], [4096, 0], [4096, 4096], [0, 4096]];
    page.quads.push(
        Quad::new(
            std::array::from_fn(|i| Vertex {
                position: positions[i],
                uv: uv[i],
            }),
            normal,
            [160, 100, 40, 255],
            [0, 1, 2, 3],
            NO_TEXTURE,
            RenderLayer::Opaque,
            true,
            &mut page.float_positions,
            &mut page.float_normals,
        )
        .with_billboard(mode),
    );
    page
}

fn camera(options: &RenderOptions, origin: [i32; 3]) -> Camera {
    Camera::new(
        &Bounds {
            min: origin.map(|p| i64::from(p) - 2),
            max_exclusive: origin.map(|p| i64::from(p) + 2),
        },
        options,
    )
    .unwrap()
}

#[test]
fn visible_geometry_matches_decode_then_cull_including_billboard_fallbacks() {
    for (yaw, elevation) in [(0.0, 0.0), (37.0, 29.0), (90.0, 89.0)] {
        let options = RenderOptions {
            width: 64,
            height: 64,
            supersample: 1,
            yaw,
            elevation,
            ..Default::default()
        };
        for origin in [[0; 3], [-29_000_000, 64, 29_000_000]] {
            let camera = camera(&options, origin);
            for mode in [
                BillboardMode::None,
                BillboardMode::Center,
                BillboardMode::Vertical,
                BillboardMode::Horizontal,
            ] {
                for normal in [
                    [0.0, 0.0, 1.0],
                    [0.0, 0.0, -1.0],
                    [0.0, 1.0, 0.0],
                    [0.25, 0.5, -0.75],
                ] {
                    for floating in [false, true] {
                        for collapsed in 0..3 {
                            let mut page = page(mode, normal, floating, collapsed);
                            page.origin = origin;
                            let quad = &page.quads[0];
                            let (world, normal) = quad_world_positions(&page, quad, &camera);
                            let expected = if dot3(normal.map(f64::from), camera.forward()) >= 0.0 {
                                None
                            } else {
                                Some((world, normal))
                            };
                            assert_eq!(
                                visible_quad(&page, quad, &camera, None),
                                expected,
                                "{mode:?}, {origin:?}, {floating}, {collapsed}, {yaw}, {elevation}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn billboard_projection_does_not_cull_using_the_stored_normal() {
    let options = RenderOptions {
        width: 64,
        height: 64,
        supersample: 1,
        yaw: 37.0,
        elevation: 29.0,
        ..Default::default()
    };
    let camera = camera(&options, [0; 3]);
    let backward = camera.forward().map(|v| v as f32);
    for mode in [
        BillboardMode::Center,
        BillboardMode::Vertical,
        BillboardMode::Horizontal,
    ] {
        let page = page(mode, backward, false, 0);
        let mut stats = RenderStatistics::default();
        let (table, transparent) = project_pages(&[page], &camera, &options, None, &mut stats, 1);
        assert_eq!(stats.culled_backfaces, 0, "{mode:?}");
        assert_eq!(stats.triangles, 2, "{mode:?}");
        assert!(transparent.is_empty());
        assert_eq!(
            match table {
                QuadTable::Planar(_) => unreachable!("non-streaming projection"),
                QuadTable::Exact(q) => q.len(),
                QuadTable::Fast(q) => q.len(),
            },
            1
        );
    }
}

fn layered_page() -> MeshPage {
    let back_normal = page(BillboardMode::None, [0.0, 0.0, -1.0], true, 0).quads[0]
        .normal
        .clone();
    let mut page = page(BillboardMode::None, [0.0, 0.0, 1.0], true, 0);
    let front = page.quads.pop().unwrap();
    for layer in [
        RenderLayer::Opaque,
        RenderLayer::Cutout,
        RenderLayer::Translucent,
    ] {
        let mut quad = front.clone();
        quad.layer = layer;
        page.quads.push(quad.clone());
        quad.normal = back_normal.clone();
        page.quads.push(quad);
    }
    page
}

#[test]
fn parallel_glass_panels_keep_the_front_layer_across_both_diagonals() {
    let options = RenderOptions::default();
    let camera = camera(&options, [0; 3]);
    let panels = [0., 0.0625].map(|z| {
        let mut panel = page(BillboardMode::None, [0., 0., 1.], true, 0);
        panel.quads[0].layer = RenderLayer::Translucent;
        panel.float_positions[0] = [[2., -1., z], [2., 1., z], [-2., 1., z], [-2., -1., z]];
        panel
    });
    let mut stats = RenderStatistics::default();
    let (_, glass) = project_pages(&panels, &camera, &options, None, &mut stats, 1);
    assert_eq!(glass.len(), 4);
    for front in &glass[2..] {
        for back in &glass[..2] {
            assert!(front.depth_key < back.depth_key);
        }
    }
}

#[test]
fn cpu_projection_keeps_layer_counts_in_both_precisions() {
    for precision in [RenderPrecision::Exact, RenderPrecision::Fast] {
        let options = RenderOptions {
            width: 64,
            height: 64,
            supersample: 1,
            yaw: 0.0,
            elevation: 0.0,
            precision,
            ..Default::default()
        };
        let camera = camera(&options, [0; 3]);
        let mut stats = RenderStatistics::default();
        let (table, transparent) =
            project_pages(&[layered_page()], &camera, &options, None, &mut stats, 1);
        assert_eq!(stats.culled_backfaces, 3);
        assert_eq!(
            (
                stats.opaque_triangles,
                stats.cutout_triangles,
                stats.translucent_triangles
            ),
            (2, 2, 2)
        );
        assert_eq!(stats.triangles, 6);
        assert_eq!(
            match table {
                QuadTable::Planar(_) => unreachable!("non-streaming projection"),
                QuadTable::Exact(q) => q.len(),
                QuadTable::Fast(q) => q.len(),
            },
            2
        );
        assert_eq!(transparent.len(), 2);
    }
}

#[cfg(feature = "gpu")]
#[test]
fn gpu_translucent_preparation_keeps_only_front_translucent_faces() {
    let options = RenderOptions {
        width: 64,
        height: 64,
        supersample: 1,
        yaw: 0.0,
        elevation: 0.0,
        ..Default::default()
    };
    let camera = camera(&options, [0; 3]);
    let mut stats = RenderStatistics::default();
    let mut transparent = Vec::new();
    push_page_translucent(
        &layered_page(),
        &camera,
        &options,
        &mut stats,
        &mut transparent,
    );
    assert_eq!(stats.culled_backfaces, 1);
    assert_eq!(
        (
            stats.opaque_triangles,
            stats.cutout_triangles,
            stats.translucent_triangles
        ),
        (0, 0, 2)
    );
    assert_eq!(stats.triangles, 2);
    assert_eq!(transparent.len(), 2);
}
