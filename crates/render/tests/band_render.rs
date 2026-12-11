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
