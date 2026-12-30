mod order;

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
fn untouched_tiles_need_no_samples_and_glass_can_draw_first() {
    let options = RenderOptions {
        width: 79,
        height: 67,
        yaw: 0.,
        elevation: 0.,
        threads: 2,
        ..Default::default()
    };
    let mut renderer = StreamingRenderer::with_camera(camera(&options, [0; 3]), &options, None);
    let pages = [
        page([0; 3], [0., 0., 1., 1.], 7., RenderLayer::Opaque),
        page([0; 3], [3., 3., 5., 5.], 5., RenderLayer::Translucent),
    ];
    renderer.render_pages(&pages).unwrap();
    let corner = renderer.tiles[0].get_mut().unwrap();
    assert_eq!(corner.colors.capacity() + corner.depths.capacity(), 0);
    let result = renderer.finish().unwrap();
    assert_eq!(&result.rgba[..4], &[0; 4]);
    let center = (33 * 79 + 41) * 4;
    assert_eq!(result.rgba[center + 3], 128);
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

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn repeated_overestimates_cost_at_most_one_missed_projection_per_draw() {
    use blockscope_mesh::MeshBatchSink;

    let options = RenderOptions {
        width: 64,
        height: 64,
        tile_size: 16,
        supersample: 1,
        threads: 2,
        ..Default::default()
    };
    let face = page([0; 3], [1., 1., 7., 7.], 3., RenderLayer::Translucent);
    let mut renderer = StreamingRenderer::with_camera(camera(&options, [0; 3]), &options, None);
    let mut sink = renderer.batched(16);
    let mut projected = Vec::new();
    // All estimates are large. Tiny batches should wait; the eight-face batch
    // makes a flush plausible, but the next nonempty batch still fits.
    for count in [1, 1, 8, 0, 1, 4, 1, 12, 0, 12] {
        let pending = sink.pending_pages().len();
        if let Some(project) = sink.prepare(2, 16) {
            project();
            projected.push(pending);
        }
        assert!(sink.push(vec![face.clone(); count]).is_continue());
    }
    // The first draw fills exactly. The next can speculate again and its
    // projection survives an empty submission until the actual overflow.
    assert_eq!(projected, [10, 12]);
    assert_eq!(sink.finish().unwrap().0, 40);
    let (reference, _) = render(&vec![face; 40], &options, None, usize::MAX, false, true);
    assert_eq!(renderer.finish().unwrap(), reference);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn pending_projection_uses_actual_draw_boundaries_for_glass_and_counters() {
    use blockscope_mesh::MeshBatchSink;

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
    let glass = page([0; 3], [1., 1., 7., 7.], 7.5, RenderLayer::Translucent);
    let back = page(
        [0; 3],
        [1.39, 1.23, 6.61, 6.63],
        3.,
        RenderLayer::Translucent,
    );
    let wall = page([0; 3], [0., 0., 8., 8.], 7., RenderLayer::Opaque);
    let last = [glass.clone(), back.clone(), wall.clone()];
    let run = |overlap| {
        let mut renderer =
            StreamingRenderer::with_camera_and_budget(camera(&options, [0; 3]), &options, None, 0);
        for tile in &mut renderer.tiles {
            tile.get_mut().unwrap().counters.samples_enabled = true;
        }
        if overlap {
            let mut sink = renderer.batched(4);
            assert!(sink.push(vec![glass.clone(), back.clone()]).is_continue());
            assert!(sink.prepare(3, 4).is_none());
            sink.prepare(2, 4).unwrap()();
            // One actual face fits: both glass quads must see the wall.
            assert!(sink.push(vec![wall.clone()]).is_continue());
            assert!(sink.prepare(2, 3).is_none());
            assert!(sink.push(last.to_vec()).is_continue());
            assert_eq!(sink.finish().unwrap().0, 6);
        } else {
            renderer.render_pages(&last).unwrap();
            renderer.render_pages(&last).unwrap();
        }
        assert!(renderer.hidden_glass > 0);
        let samples = sample_classes(&mut renderer);
        let TranslucentParts::Spilled(reader) = renderer.translucent.finish().unwrap().0 else {
            panic!("visible glass must spill");
        };
        let bytes: Vec<_> = (0..reader.bucket_count())
            .map(|i| reader.read_bucket(i).unwrap().bytes)
            .collect();
        (bytes, samples, renderer.statistics)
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

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn dense_partial_tile_splits_rows_without_changing_coverage_or_spilled_glass() {
    let origin = [0; 3];
    // These faces cross the strip boundary inside the 7×5 bottom-right tile.
    let front = page(origin, [6.75, 0.05, 7.5, 0.96], 6., RenderLayer::Opaque);
    let mut back = page(origin, [7.0, 0.05, 7.9, 0.96], 5., RenderLayer::Cutout);
    back.quads[0].color = [94, 108, 203, 255];
    back.quads.resize(4095, back.quads[0].clone());
    let hidden_glass = page(
        origin,
        [6.88, 0.08, 7.42, 0.92],
        4.,
        RenderLayer::Translucent,
    );
    let glass = page(
        origin,
        [6.75, 0.05, 7.9, 0.96],
        7.,
        RenderLayer::Translucent,
    );
    let mut overlay = glass.clone();
    overlay.quads[0].color = [230, 41, 97, 128];
    let light = page(origin, [1., 1.3, 1.5, 1.8], 6., RenderLayer::Opaque);
    let pages = [front, back, hidden_glass, glass, overlay, light];

    for precision in [RenderPrecision::Exact, RenderPrecision::Fast] {
        let options = |threads| RenderOptions {
            width: 39,
            height: 37,
            tile_size: 8,
            supersample: 1,
            padding: 0.,
            yaw: 0.,
            elevation: 0.,
            precision,
            threads,
            ..Default::default()
        };
        let serial = options(1);
        let parallel = options(3);
        let render = |split, budget| {
            let options = if split { &parallel } else { &serial };
            let mut renderer = StreamingRenderer::with_camera_and_budget(
                camera(options, origin),
                options,
                None,
                budget,
            );
            assert_eq!(renderer.threads, options.threads as usize);
            for tile in &mut renderer.tiles {
                tile.get_mut().unwrap().counters.samples_enabled = true;
            }
            renderer.render_pages(&pages).unwrap();

            let tile_count = renderer.tiles.len();
            let tail = renderer.tiles.last_mut().unwrap().get_mut().unwrap();
            assert_eq!((tail.job.width, tail.job.height), (7, 5));
            let references = |index| {
                renderer
                    .parts
                    .iter()
                    .map(|part| part.bins.get(index).len())
                    .sum::<usize>()
            };
            assert_eq!(references(tail.job.index), 4096);
            // With three workers, the extra light tile must not raise the 2048-share floor.
            assert_eq!((0..tile_count).map(references).sum::<usize>(), 4097);
            assert_eq!(
                tail.counters.split_rows_jobs,
                if options.threads == 1 { 0 } else { 2 },
                "{precision:?}: dense tail tile must use the row scheduler"
            );
            assert!(renderer.hidden_glass > 0, "{precision:?}: hidden glass");
            renderer
        };

        let mut reference = render(false, 0);
        let mut candidate = render(true, 0);
        let samples = sample_classes(&mut reference);
        let cutout = samples[RenderLayer::Cutout.index()];
        assert!(
            cutout[1] > 0 && cutout[3] > 0,
            "{precision:?}: partially occluded cutout"
        );
        assert_eq!(
            sample_classes(&mut candidate),
            samples,
            "{precision:?}: logical samples"
        );
        let expected = reference.finish().unwrap();
        assert_eq!(
            candidate.finish().unwrap(),
            expected,
            "{precision:?}: spilled output"
        );
        assert_eq!(
            render(true, usize::MAX).finish().unwrap(),
            expected,
            "{precision:?}: in-memory output"
        );

        let (stored, _) = render(true, 0).translucent.finish().unwrap();
        let TranslucentParts::Spilled(reader) = stored else {
            panic!("{precision:?}: surviving glass must spill");
        };
        let bytes = (0..reader.bucket_count())
            .map(|i| reader.read_bucket(i).unwrap().bytes)
            .sum::<u64>();
        assert_eq!(
            bytes,
            4 * Triangle::RECORD_BYTES as u64,
            "{precision:?}: two visible glass quads in one tile"
        );
    }
}
