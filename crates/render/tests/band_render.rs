mod support;
use blockscope_mesh::{ColorBlockCatalog, MeshLimits, build_mesh};
use blockscope_render::{
    Background, RenderBackend, RenderOptions, RenderPrecision,
    band::{BandLayout, BandRenderer, Rows},
    render_mesh, will_stream,
};
use support::*;

#[test]
fn clipped_rows_match_full_and_streamed_geometry() {
    let scene = scene(vec![
        region(
            "a",
            [-16, 0, 0],
            [3, 2, 1],
            &["minecraft:air", "minecraft:stone", "minecraft:water"],
            &[1, 2, 1, 0, 2, 1],
        ),
        region("b", [1, 1, 0], [1, 1, 1], &["minecraft:glass"], &[0]),
    ]);
    let mesh = build_mesh(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
    )
    .unwrap();
    for precision in [RenderPrecision::Exact, RenderPrecision::Fast] {
        for supersample in 1..=4 {
            let options = RenderOptions {
                width: 257,
                height: 131,
                supersample,
                precision,
                backend: RenderBackend::Cpu,
                threads: 1,
                background: if supersample % 2 == 0 {
                    Background::Solid(blockscope_mesh::Rgba {
                        r: 30,
                        g: 42,
                        b: 55,
                        a: 117,
                    })
                } else {
                    Background::Transparent
                },
                ..Default::default()
            };
            assert!(!will_stream(&mesh, &options));
            let reference = render_mesh(&scene, &mesh, &options).unwrap();
            let streamed = render_mesh(
                &scene,
                &mesh,
                &RenderOptions {
                    force_streaming: true,
                    ..options.clone()
                },
            )
            .unwrap();
            assert_eq!(reference, streamed);
            for threads in [1, 4] {
                for b in [1, 7, 64, 131] {
                    let opts = RenderOptions {
                        threads,
                        ..options.clone()
                    };
                    let layout = BandLayout::new(&opts, b).unwrap();
                    let spill = b == 7;
                    let mut renderer = BandRenderer::with_budgets(
                        &scene,
                        &opts,
                        None,
                        b,
                        if spill { 1 } else { 10_000_000 },
                        if spill { 1 } else { 100_000 },
                    )
                    .unwrap();
                    for page in &mesh.pages {
                        renderer.render_pages(std::slice::from_ref(page)).unwrap();
                    }
                    let mut bytes = vec![];
                    let sink = Rows::new(layout, |row: &[u8]| {
                        bytes.extend_from_slice(row);
                        Ok(())
                    });
                    let result = renderer.finish(sink).unwrap();
                    assert!(
                        bytes == reference.rgba,
                        "first mismatch {:?}, b={b} s={supersample}",
                        bytes.iter().zip(&reference.rgba).position(|(x, y)| x != y)
                    );
                    assert_eq!(result.statistics, reference.statistics);
                    assert_eq!(result.translucent_spilled, spill);
                    assert_eq!(result.translucent_written > 0, spill);
                    assert!(result.translucent_read >= result.translucent_written);
                    assert!(result.opaque_capacity <= if spill { 1 } else { 10_000_000 });
                    assert_eq!(result.spool_bytes > 0, spill);
                    assert!(
                        result.peak_pixel_bytes
                            <= 257
                                * b as usize
                                * (28 * supersample as usize * supersample as usize + 4)
                    );
                }
            }
        }
    }
}

#[test]
fn textured_cutout_and_equal_depth_crossing_layers_keep_order() {
    use blockscope_material::{AssetSource, MaterialSet};
    use blockscope_mesh::{Quad, RenderLayer, Vertex};
    use blockscope_render::render_mesh_with_textures;
    let pack = tempfile::tempdir().unwrap();
    cutout_pack(pack.path());
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let scene = scene(vec![region(
        "a",
        [0; 3],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let mut mesh = build_mesh(&scene, &materials, &MeshLimits::default()).unwrap();
    let page = &mut mesh.pages[0];
    let texture = page.quads[0].texture;
    assert_ne!(texture, blockscope_mesh::NO_TEXTURE);
    for (near, far, color) in [
        (1., 2., [255, 0, 0, 128]),
        (2., 1., [0, 255, 0, 128]),
        (2., 1., [0, 0, 255, 128]),
    ] {
        let vertices =
            [[0., 0., near], [1., 0., far], [1., 1., far], [0., 1., near]].map(|position| Vertex {
                position,
                uv: blockscope_mesh::encode_uv([position[0], position[1]]),
            });
        page.quads.push(Quad::new(
            vertices,
            [0., 0., 1.],
            color,
            [3; 4],
            texture,
            RenderLayer::Translucent,
            false,
            &mut page.float_positions,
            &mut page.float_normals,
        ));
    }
    let textures = materials.textures();
    for precision in [RenderPrecision::Exact, RenderPrecision::Fast] {
        for supersample in 1..=4 {
            let mut opts = RenderOptions {
                width: 257,
                height: 131,
                yaw: 0.,
                elevation: 0.,
                supersample,
                precision,
                backend: RenderBackend::Cpu,
                threads: 1,
                ..Default::default()
            };
            let reference = render_mesh_with_textures(&scene, &mesh, &opts, &textures).unwrap();
            assert!(
                reference.statistics.cutout_triangles > 0
                    && reference.statistics.translucent_triangles > 0
            );
            for threads in [1, 4] {
                opts.threads = threads;
                for b in [1, 7, 64, 131] {
                    let mut renderer = BandRenderer::with_budgets(
                        &scene,
                        &opts,
                        Some(&textures),
                        b,
                        100000,
                        if b == 64 { 1 } else { 100 },
                    )
                    .unwrap();
                    renderer.render_pages(&mesh.pages).unwrap();
                    let mut bytes = vec![];
                    let result = renderer
                        .finish(Rows::new(
                            BandLayout::new(&opts, b).unwrap(),
                            |rgba: &[u8]| {
                                bytes.extend_from_slice(rgba);
                                Ok(())
                            },
                        ))
                        .unwrap();
                    assert!(
                        reference.rgba == bytes,
                        "precision {precision:?}, S={supersample}, B={b}"
                    );
                    assert_eq!(reference.statistics, result.statistics);
                }
            }
        }
    }
}

#[test]
fn memory_high_water_is_independent_of_height() {
    let scene = scene(vec![region(
        "empty",
        [0; 3],
        [1; 3],
        &["minecraft:air"],
        &[0],
    )]);
    let mut last = 0;
    for (w, h, s) in [
        (1024, 257, 2),
        (1024, 1024, 2),
        (1024, 2048, 2),
        (4096, 4096, 1),
    ] {
        let o = RenderOptions {
            width: w,
            height: h,
            supersample: s,
            backend: RenderBackend::Cpu,
            threads: 4,
            ..Default::default()
        };
        let r = BandRenderer::new(&scene, &o, None, 64).unwrap();
        let layout = BandLayout::new(&o, 64).unwrap();
        let mut count = 0;
        let sink = Rows::new(layout, |data: &[u8]| {
            count += data.len();
            Ok(())
        });
        let result = r.finish(sink).unwrap();
        assert_eq!(count, w as usize * h as usize * 4);
        println!("{w}x{h} ss{s}: {}", result.peak_pixel_bytes);
        assert!(result.peak_pixel_bytes <= w as usize * 64 * (28 * s as usize * s as usize + 4));
        if w == 1024 && last != 0 {
            assert_eq!(last, result.peak_pixel_bytes);
        }
        last = result.peak_pixel_bytes;
    }
}
