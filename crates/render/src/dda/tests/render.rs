use super::*;
use crate::{
    band::{BandLayout, png_rows},
    dda::{DdaLimits, DdaRenderer},
};
use std::io::Cursor;

pub(super) fn image(
    scene: &Scene,
    opts: &RenderOptions,
    band: u32,
    skip: bool,
) -> (Vec<u8>, crate::dda::DdaStats) {
    let layout = BandLayout::new(opts, band).unwrap();
    let mut dest = Cursor::new(Vec::new());
    let mut renderer = DdaRenderer::new(
        scene,
        &ColorBlockCatalog::default(),
        None,
        opts,
        DdaLimits::default(),
    )
    .unwrap();
    renderer.skip = skip;
    let stats = renderer
        .render(png_rows(&mut dest, layout).unwrap())
        .unwrap();
    (dest.into_inner(), stats)
}
#[test]
fn threads_bands_and_skipping_preserve_png_and_rays() {
    let s = scene(vec![
        region(
            "a",
            [-2, 0, -33],
            [2, 1, 2],
            &["minecraft:stone", "minecraft:water"],
            &[0, 1, 1, 0],
        ),
        region("b", [0, 0, 1], [1; 3], &["minecraft:glass"], &[0]),
    ]);
    for supersample in 1..=4 {
        let mut o = RenderOptions {
            width: 35,
            height: 37,
            supersample,
            yaw: 5.,
            elevation: 3.,
            ..options()
        };
        let (expected, slow) = image(&s, &o, 37, false);
        for threads in [1, 4] {
            o.threads = threads;
            for b in [1, 7, 37] {
                let (actual, stats) = image(&s, &o, b, true);
                assert_eq!(stats.rays, 35 * 37 * u64::from(supersample).pow(2));
                assert!(stats.cells_visited < slow.cells_visited);
                assert!(stats.sections_skipped > 0);
                assert!(actual == expected, "ss={supersample} b={b} t={threads}");
                assert!(
                    stats.peak_pixel_bytes
                        <= b as usize * 35 * (28 * supersample.pow(2) as usize + 4)
                );
            }
        }
    }
}
#[test]
fn index_reports_preparation_peak_separately_from_worker_memory() {
    let s = scene(vec![region(
        "a",
        [0; 3],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let o = options();
    let r = DdaRenderer::new(
        &s,
        &ColorBlockCatalog::default(),
        None,
        &o,
        DdaLimits::default(),
    )
    .unwrap();
    let prepare = r.budget.peak();
    assert!(prepare > r.budget.live());
    let (_, stats) = image(&s, &o, 7, true);
    assert_eq!(stats.index_bytes, prepare);
    assert!(stats.peak_bytes >= stats.index_bytes);
    let forced = DdaLimits::from_mesh(
        &MeshLimits {
            max_pages: usize::MAX,
            max_quads: usize::MAX,
            max_vertices: usize::MAX,
        },
        true,
    )
    .unwrap();
    assert!(forced.max_bytes.is_none());
}

#[test]
fn real_budget_boundaries_and_sink_errors() {
    use crate::band::Rows;
    let s = scene(vec![region(
        "one",
        [0; 3],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let o = options();
    let (_, stats) = image(&s, &o, 7, true);
    let make = |bytes| {
        DdaRenderer::new(
            &s,
            &ColorBlockCatalog::default(),
            None,
            &o,
            DdaLimits {
                max_bytes: Some(bytes),
                max_pages: 1,
            },
        )
    };
    let layout = BandLayout::new(&o, 7).unwrap();
    let discard = || Rows::new(layout, |_: &[u8]| Ok(()));
    make(stats.peak_bytes).unwrap().render(discard()).unwrap();
    assert!(
        make(stats.peak_bytes - 1)
            .and_then(|r| r.render(discard()))
            .is_err()
    );
    let mut calls = 0;
    let result = make(stats.peak_bytes)
        .unwrap()
        .render(Rows::new(layout, |_: &[u8]| {
            calls += 1;
            Err(crate::RenderError::png("stop"))
        }));
    assert!(result.is_err());
    assert_eq!(calls, 1);
}
