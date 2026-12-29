use super::*;
use blockscope_mesh::{BillboardMode, NO_TEXTURE, Quad, Vertex};
use blockscope_scene::Bounds;

fn page(origin: [i32; 3], rect: [f32; 4], z: f32, layer: RenderLayer) -> MeshPage {
    let mut page = MeshPage {
        origin,
        quads: Vec::new(),
        float_positions: Vec::new(),
        float_normals: Vec::new(),
        instances: Vec::new(),
    };
    let [x0, y0, x1, y1] = rect;
    page.quads.push(Quad::new(
        [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]].map(|position| Vertex {
            position,
            uv: [0; 2],
        }),
        [0., 0., 1.],
        [
            123,
            194,
            67,
            if layer == RenderLayer::Translucent {
                128
            } else {
                255
            },
        ],
        [0, 1, 2, 3],
        NO_TEXTURE,
        layer,
        true,
        &mut page.float_positions,
        &mut page.float_normals,
    ));
    page
}

fn slanted_page(origin: [i32; 3]) -> MeshPage {
    let mut page = page(origin, [0.; 4], 0., RenderLayer::Opaque);
    page.quads[0] = Quad::new(
        [
            [1.31, 1.19, 3.],
            [6.67, 1.19, 4.],
            [6.67, 6.71, 5.],
            [1.31, 6.71, 4.],
        ]
        .map(|position| Vertex {
            position,
            uv: [0; 2],
        }),
        [-0.2, -0.2, 1.],
        [201, 49, 88, 255],
        [0, 1, 2, 3],
        NO_TEXTURE,
        RenderLayer::Opaque,
        true,
        &mut page.float_positions,
        &mut page.float_normals,
    );
    page
}

fn camera(options: &RenderOptions, origin: [i32; 3]) -> Camera {
    Camera::new(
        &Bounds {
            min: origin.map(i64::from),
            max_exclusive: origin.map(|v| i64::from(v) + 8),
        },
        options,
    )
    .unwrap()
}

fn render(
    pages: &[MeshPage],
    options: &RenderOptions,
    textures: Option<&TextureSet>,
    budget: usize,
    split: bool,
    cull: bool,
) -> (RenderOutput, u64) {
    let mut renderer = StreamingRenderer::with_camera_and_budget(
        camera(options, pages[0].origin),
        options,
        textures,
        budget,
    );
    if split {
        for page in pages {
            if !cull {
                renderer.pending_depth_tiles.clear();
                renderer.completed_depth = super::super::project::occlusion::DepthBounds::new(
                    renderer.width,
                    renderer.height,
                    renderer.tile_size,
                );
            }
            renderer.render_pages(std::slice::from_ref(page)).unwrap();
        }
    } else {
        renderer.render_pages(pages).unwrap();
    }
    let rejected = renderer.hidden_samples.iter().sum();
    (renderer.finish().unwrap(), rejected)
}

#[test]
fn completed_depth_preserves_rgba_and_every_counter_across_batches_and_precisions() {
    for precision in [RenderPrecision::Exact, RenderPrecision::Fast] {
        for lighting in [
            crate::LightingProfile::FlatV1,
            crate::LightingProfile::SimpleAoV1,
        ] {
            for origin in [[0; 3], [-29_000_000, 64, 29_000_000]] {
                let options = RenderOptions {
                    width: 79,
                    height: 67,
                    tile_size: 16,
                    supersample: 1,
                    padding: 0.,
                    yaw: 0.,
                    elevation: 0.,
                    precision,
                    lighting,
                    threads: 2,
                    ..Default::default()
                };
                let pages = [
                    page(origin, [0., 0., 8., 8.], 7., RenderLayer::Opaque),
                    page(origin, [1.13, 1.27, 6.81, 6.39], 5., RenderLayer::Opaque),
                    page(origin, [1.31, 1.19, 6.67, 6.71], 4., RenderLayer::Cutout),
                    slanted_page(origin),
                ];
                let (reference, _) = render(&pages, &options, None, usize::MAX, true, false);
                let (split, rejected) = render(&pages, &options, None, usize::MAX, true, true);
                let (single, _) = render(&pages, &options, None, usize::MAX, false, true);
                assert_eq!(split, reference);
                assert_eq!(single, reference);
                assert!(
                    rejected > 0,
                    "ordinary hidden faces must bypass projection storage"
                );
            }
        }
    }
}

#[test]
fn completed_depth_counts_small_faces_including_both_sides_of_a_closed_diagonal() {
    let png = |output: &RenderOutput| {
        let mut png = Vec::new();
        crate::write_png(output, &mut png).unwrap();
        png
    };
    let json = |output: &RenderOutput| serde_json::to_string(&output.statistics).unwrap();
    let front = page([0; 3], [-8., -8., 16., 16.], 7., RenderLayer::Opaque);
    for precision in [RenderPrecision::Exact, RenderPrecision::Fast] {
        for (yaw, elevation) in [(0., 0.), (45., 30.), (-31., 18.), (23., -39.)] {
            let options = RenderOptions {
                width: 72,
                height: 72,
                padding: 4.,
                supersample: 1,
                tile_size: 8,
                threads: 1,
                yaw,
                elevation,
                precision,
                ..Default::default()
            };
            for (left, right) in [(3.625, 4.375), (4.375, 3.625)] {
                let back = page([0; 3], [left, 3.625, right, 4.375], 4., RenderLayer::Cutout);
                let pages = [front.clone(), back];
                let (reference, _) = render(&pages, &options, None, usize::MAX, true, false);
                let (culled, rejected) = render(&pages, &options, None, usize::MAX, true, true);
                assert_eq!(json(&culled), json(&reference));
                assert_eq!(png(&culled), png(&reference));
                if yaw == 0. {
                    // Six rows of six samples, plus the shared sample on every row.
                    assert_eq!(rejected, 36 + 6);
                } else {
                    assert!(rejected > 0, "yaw={yaw}, elevation={elevation}");
                }
            }
        }
    }
}

#[test]
fn completed_depth_keeps_holes_ties_overhangs_billboards_and_special_surfaces() {
    let mut textures = TextureSet::new();
    let sky = textures.insert_rgba(1, 1, vec![96, 128, 192, 255]).unwrap();
    let stars = textures.insert_rgba(1, 1, vec![32, 48, 64, 255]).unwrap();
    let portal = textures.insert_portal_effect(sky, stars, false).unwrap();
    for precision in [RenderPrecision::Exact, RenderPrecision::Fast] {
        let options = RenderOptions {
            width: 71,
            height: 69,
            tile_size: 17,
            supersample: 1,
            padding: 0.,
            yaw: 0.,
            elevation: 0.,
            precision,
            threads: 2,
            ..Default::default()
        };
        let origin = [-29_000_000, 64, 29_000_000];
        let mut pages = vec![
            page(origin, [0., 0., 3.75, 8.], 6., RenderLayer::Opaque),
            page(origin, [4.25, 0., 8., 8.], 6., RenderLayer::Opaque),
            page(origin, [-1., -1., 9., 9.], 4., RenderLayer::Opaque),
            page(origin, [0.5, 0.5, 7.5, 7.5], 6., RenderLayer::Opaque),
            page(origin, [1.1, 1.3, 2.8, 6.7], 5., RenderLayer::Opaque),
            page(origin, [4.5, 1.1, 7.3, 6.3], 5., RenderLayer::Opaque),
        ];
        pages[4].quads[0].texture = portal;
        pages[5].quads[0] = pages[5].quads[0]
            .clone()
            .with_billboard(BillboardMode::Center);
        let (reference, _) = render(&pages, &options, Some(&textures), usize::MAX, true, false);
        let (culled, _) = render(&pages, &options, Some(&textures), usize::MAX, true, true);
        let (single, _) = render(&pages, &options, Some(&textures), usize::MAX, false, true);
        assert_eq!(culled, reference);
        assert_eq!(single, reference);
    }
}

fn sample_classes(renderer: &mut StreamingRenderer<'_>) -> [[u64; 4]; 4] {
    let mut samples = [[0; 4]; 4];
    for (class, count) in samples.iter_mut().zip(renderer.hidden_samples) {
        class[0] += count;
        class[1] += count;
    }
    let glass = &mut samples[RenderLayer::Translucent.index()];
    glass[0] += renderer.hidden_glass;
    glass[1] += renderer.hidden_glass;
    for tile in &mut renderer.tiles {
        let tile = tile.get_mut().unwrap();
        for (total, class) in samples.iter_mut().zip(tile.counters.samples) {
            total[0] += class.tested;
            total[1] += class.depth_rejected;
            total[2] += class.texture_rejected;
            total[3] += class.written;
        }
    }
    samples
}

#[test]
fn completed_depth_preserves_all_logical_sample_classes() {
    let mut textures = TextureSet::new();
    let sky = textures.insert_rgba(1, 1, vec![96, 128, 192, 255]).unwrap();
    let stars = textures.insert_rgba(1, 1, vec![32, 48, 64, 255]).unwrap();
    let portal = textures.insert_portal_effect(sky, stars, false).unwrap();
    for precision in [RenderPrecision::Exact, RenderPrecision::Fast] {
        let options = RenderOptions {
            width: 79,
            height: 67,
            tile_size: 16,
            supersample: 1,
            padding: 0.,
            yaw: 0.,
            elevation: 0.,
            precision,
            threads: 2,
            ..Default::default()
        };
        let mut pages = vec![
            page([0; 3], [0., 0., 8., 8.], 7., RenderLayer::Opaque),
            page([0; 3], [1.31, 1.19, 6.67, 6.71], 4., RenderLayer::Cutout),
            page([0; 3], [1.31, 1.19, 6.67, 6.71], 5., RenderLayer::Opaque),
        ];
        pages[2].quads[0].texture = portal;
        let run = |cull: bool| {
            let mut renderer = StreamingRenderer::with_camera_and_budget(
                camera(&options, [0; 3]),
                &options,
                Some(&textures),
                usize::MAX,
            );
            for tile in &mut renderer.tiles {
                tile.get_mut().unwrap().counters.samples_enabled = true;
            }
            for page in &pages {
                if !cull {
                    renderer.pending_depth_tiles.clear();
                    renderer.completed_depth =
                        DepthBounds::new(renderer.width, renderer.height, renderer.tile_size);
                }
                renderer.render_pages(std::slice::from_ref(page)).unwrap();
            }
            let samples = sample_classes(&mut renderer);
            (renderer.finish().unwrap(), samples)
        };
        assert_eq!(run(true), run(false));
    }
}

#[test]
fn rejected_opaque_bins_still_activate_the_original_hidden_glass_filter() {
    let options = RenderOptions {
        width: 79,
        height: 67,
        tile_size: 16,
        supersample: 1,
        padding: 0.,
        yaw: 0.,
        elevation: 0.,
        threads: 2,
        ..Default::default()
    };
    let front = page([0; 3], [0., 0., 8., 8.], 7., RenderLayer::Opaque);
    let next = [
        page([0; 3], [1.31, 1.19, 6.67, 6.71], 4., RenderLayer::Cutout),
        page(
            [0; 3],
            [1.39, 1.23, 6.61, 6.63],
            3.,
            RenderLayer::Translucent,
        ),
    ];
    let run = |cull: bool| {
        let mut renderer =
            StreamingRenderer::with_camera_and_budget(camera(&options, [0; 3]), &options, None, 0);
        for tile in &mut renderer.tiles {
            tile.get_mut().unwrap().counters.samples_enabled = true;
        }
        renderer.render_pages(std::slice::from_ref(&front)).unwrap();
        if !cull {
            renderer.pending_depth_tiles.clear();
            renderer.completed_depth =
                DepthBounds::new(renderer.width, renderer.height, renderer.tile_size);
        }
        renderer.render_pages(&next).unwrap();
        if cull {
            assert!(
                renderer.parts.iter().all(|part| {
                    (0..renderer.tiles.len()).all(|index| part.bins.is_empty(index))
                })
            );
            assert!(renderer.hidden_samples.iter().sum::<u64>() > 0);
        }
        let samples = sample_classes(&mut renderer);
        let hidden_glass = renderer.hidden_glass;
        let statistics = renderer.statistics.clone();
        let (stored, _) = renderer.translucent.finish().unwrap();
        assert!(hidden_glass > 0);
        assert!(matches!(&stored, TranslucentParts::Memory(triangles) if triangles.is_empty()));
        (samples, hidden_glass, statistics)
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn completed_depth_preserves_glass_storage_thresholds_and_stable_order() {
    for precision in [RenderPrecision::Exact, RenderPrecision::Fast] {
        let options = RenderOptions {
            width: 73,
            height: 61,
            tile_size: 16,
            supersample: 1,
            padding: 0.,
            yaw: 0.,
            elevation: 0.,
            precision,
            threads: 2,
            ..Default::default()
        };
        let origin = [0; 3];
        let mut pages = vec![
            page(origin, [0., 0., 8., 8.], 5., RenderLayer::Opaque),
            page(origin, [1.13, 1.27, 6.81, 6.39], 4., RenderLayer::Opaque),
            page(
                origin,
                [1.31, 1.19, 6.67, 6.71],
                3.,
                RenderLayer::Translucent,
            ),
            page(origin, [0.7, 0.9, 7.1, 7.3], 6., RenderLayer::Translucent),
            page(origin, [0.7, 0.9, 7.1, 7.3], 6., RenderLayer::Translucent),
        ];
        pages[4].quads[0].color = [230, 41, 97, 128];
        // Two visible quads retain four triangles. Exercise either side of the
        // writer's in-memory budget as well as forced disk storage.
        for budget in [0, 3, 4, 5, usize::MAX] {
            let (reference, _) = render(&pages, &options, None, budget, true, false);
            let (culled, _) = render(&pages, &options, None, budget, true, true);
            let (single, _) = render(&pages, &options, None, budget, false, true);
            assert_eq!(culled, reference, "budget={budget}");
            assert_eq!(single, reference, "single batch, budget={budget}");
        }
    }
}
