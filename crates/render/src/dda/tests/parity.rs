use super::reference::{compose, trace};
use super::*;
use crate::dda::{DdaLimits, DdaRenderer, render::Worker};
use blockscope_mesh::{
    BlockCatalog, BlockModel, FaceDirection, ModelQuad, NO_TEXTURE, RenderLayer, ResolvedBlock,
    Rgba,
};
use std::sync::{Arc, Mutex};

use crate::rasterizer::trace::{Fragment, fragments};

fn replay(
    input: &[Fragment],
    average: bool,
    closed: bool,
) -> (Vec<(usize, usize, usize)>, [u8; 4]) {
    let mut hits = input.to_vec();
    if !closed {
        hits.dedup_by(|a, b| a.id.0 == b.id.0 && a.id.1 == b.id.1 && b.diagonal);
    }
    let stop = hits
        .iter()
        .filter(|h| h.solid)
        .min_by(|a, b| a.depth.total_cmp(&b.depth))
        .cloned();
    hits.retain(|h| !h.solid && stop.as_ref().is_none_or(|s| h.depth < s.depth));
    let depth = |h: &Fragment| if average { h.key } else { h.depth };
    hits.sort_by(|a, b| depth(a).total_cmp(&depth(b)).then_with(|| b.id.cmp(&a.id)));
    hits.extend(stop);
    let samples = hits
        .iter()
        .map(|h| reference::Sample {
            depth: h.depth,
            rgba: h.rgba.map(f64::from),
            opaque: h.solid,
            order: h.id,
            uv: [0.; 2],
        })
        .collect::<Vec<_>>();
    (
        hits.iter().map(|h| h.id).collect(),
        compose(&samples, [0.; 4]),
    )
}

fn exceptions(
    m: &blockscope_mesh::Mesh,
    c: &Camera,
    o: &RenderOptions,
    x: u32,
    y: u32,
    raster: [u8; 4],
) -> [bool; 3] {
    let exact = fragments(m, c, o, None, x, y, false);
    let base = replay(&exact, false, false);
    let avg = replay(&exact, true, false);
    let both = replay(&exact, true, true);
    let rounded = (o.precision == crate::RenderPrecision::Fast)
        .then(|| replay(&fragments(m, c, o, None, x, y, true), true, true));
    let cpu = rounded.as_ref().unwrap_or(&both);
    assert!(
        close(cpu.1, raster),
        "CPU replay {x},{y} {:?} vs {raster:?}",
        cpu.1
    );
    [base.0 != avg.0, avg.0 != both.0, &both != cpu]
}

fn close(a: [u8; 4], b: [u8; 4]) -> bool {
    (a[3] > 0) == (b[3] > 0) && a.into_iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1)
}

#[test]
fn grazing_cube_coverage_matches_cpu_and_independent_rays() {
    let s = scene(vec![region(
        "cube",
        [0; 3],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let o = RenderOptions {
        width: 65,
        height: 65,
        supersample: 1,
        padding: 16.,
        yaw: 45.,
        elevation: 30.,
        precision: crate::RenderPrecision::Exact,
        ..options()
    };
    assert_coverage(&s, &o, &[(31, 16, [117, 117, 117, 255])]);
}

#[test]
fn near_parallel_stone_edge_matches_cpu_and_independent_rays() {
    let s = scene(vec![region(
        "stone",
        [0; 3],
        [3, 2, 1],
        &["minecraft:stone"],
        &[0; 6],
    )]);
    let o = RenderOptions {
        width: 65,
        height: 64,
        supersample: 1,
        padding: 16.,
        yaw: 90.,
        elevation: 0.,
        precision: crate::RenderPrecision::Exact,
        ..options()
    };
    // The final column touches the slab. Adjacent samples must stay transparent.
    assert_coverage(
        &s,
        &o,
        &[
            (40, 16, [70, 70, 70, 255]),
            (41, 16, [0; 4]),
            (40, 15, [0; 4]),
            (40, 48, [0; 4]),
        ],
    );
}

fn assert_coverage(s: &Scene, o: &RenderOptions, witnesses: &[(u32, u32, [u8; 4])]) {
    let catalog = ColorBlockCatalog::default();
    let mesh = build_mesh(s, &catalog, &MeshLimits::default()).unwrap();
    let cpu = crate::render_mesh(s, &mesh, o).unwrap();
    let r = DdaRenderer::new(s, &catalog, None, o, DdaLimits::default()).unwrap();
    let budget = Mutex::new(r.budget.clone());
    let mut worker = Worker::new(&r, &budget).unwrap();
    let mut mismatches = Vec::new();
    for y in 0..o.height {
        for x in 0..o.width {
            let i = 4 * (y * o.width + x) as usize;
            let raster = &cpu.rgba[i..i + 4];
            let hits = trace(&mesh, &r.camera, o, None, x, y);
            let expected = compose(&hits, [0.; 4]);
            let actual = worker.sample(&r, x, y, &budget).unwrap();
            // Test the entire silhouette, including rays just outside the scene.
            assert_eq!(raster[3], expected[3], "references disagree at {x},{y}");
            if actual[3] != expected[3] {
                mismatches.push((x, y));
            }
        }
    }
    assert_eq!(
        mismatches.len(),
        0,
        "DDA coverage differs at {mismatches:?}"
    );
    for &(x, y, rgba) in witnesses {
        let i = 4 * (y * o.width + x) as usize;
        let hits = trace(&mesh, &r.camera, o, None, x, y);
        assert_eq!(&cpu.rgba[i..i + 4], rgba, "CPU at {x},{y}");
        assert_eq!(compose(&hits, [0.; 4]), rgba, "reference at {x},{y}");
        assert_eq!(
            worker.sample(&r, x, y, &budget).unwrap(),
            rgba,
            "DDA at {x},{y}"
        );
    }
}

#[test]
fn ordinary_pixels_and_hits_match_both_references() {
    let s = scene(vec![region(
        "mixed",
        [-1, 0, -1],
        [3, 2, 2],
        &[
            "minecraft:air",
            "minecraft:stone",
            "minecraft:oak_stairs",
            "minecraft:water",
            "minecraft:glass",
        ],
        &[1, 2, 3, 1, 0, 4, 0, 0, 0, 0, 1, 0],
    )]);
    let catalog = ColorBlockCatalog::default();
    let m = build_mesh(&s, &catalog, &MeshLimits::default()).unwrap();
    for yaw in [17., 137., 248.] {
        let o = RenderOptions {
            width: 54,
            height: 48,
            yaw,
            elevation: 23.,
            ..options()
        };
        let r = DdaRenderer::new(&s, &catalog, None, &o, DdaLimits::default()).unwrap();
        let b = Mutex::new(r.budget.clone());
        let mut worker = Worker::new(&r, &b).unwrap();
        let identities = super::texture::identities(&r, &m);
        let cpu = crate::render_mesh(&s, &m, &o).unwrap();
        let mut differences = 0;
        let mut causes = [0; 3];
        let mut union = 0;
        let mut max_delta = [0; 4];
        let mut coverage = 0;
        let mut worst = (0, 0);
        for y in 0..o.height {
            for x in 0..o.width {
                let hits = trace(&m, &r.camera, &o, None, x, y);
                let expected = compose(&hits, [0.; 4]);
                let i = 4 * (y * o.width + x) as usize;
                let raster: [u8; 4] = cpu.rgba[i..i + 4].try_into().unwrap();
                let proof = exceptions(&m, &r.camera, &o, x, y, raster);
                let actual = worker.sample(&r, x, y, &b).unwrap();
                for j in 0..4 {
                    let d = actual[j].abs_diff(raster[j]);
                    if d > *max_delta.iter().max().unwrap() {
                        worst = (x, y);
                    }
                    max_delta[j] = max_delta[j].max(d);
                }
                coverage += usize::from((actual[3] > 0) != (raster[3] > 0));
                if proof.contains(&true) {
                    for j in 0..3 {
                        causes[j] += usize::from(proof[j]);
                    }
                    union += 1;
                }
                assert!(
                    close(actual, expected),
                    "{x},{y} yaw {yaw}: {actual:?} vs {expected:?}"
                );
                assert!(
                    close(actual, raster) || proof.contains(&true),
                    "{x},{y} yaw {yaw}: {actual:?} vs CPU {raster:?}"
                );
                differences += usize::from(actual != raster);
                assert_eq!(worker.hits.len(), hits.len(), "{x},{y} yaw {yaw}");
                for (a, h) in worker.hits.iter().zip(&hits) {
                    assert_eq!(a.opaque, h.opaque);
                    assert!((a.depth - h.depth).abs() < 1e-8);
                    assert_eq!(identities[&a.order], h.order);
                    assert!(a.uv.iter().zip(h.uv).all(|(u, v)| (*u - v).abs() < 1e-4));
                }
            }
        }
        println!(
            "yaw {yaw}: {differences}/{} raw CPU pixel differences, max {max_delta:?} at {worst:?}, coverage {coverage}, witnesses {causes:?}, union {union}",
            o.width * o.height
        );
    }
}

struct Sheets {
    crossing: bool,
    left: f32,
}
impl BlockCatalog for Sheets {
    fn resolve(&self, s: &BlockStateKey) -> ResolvedBlock {
        let red = s.name == "test:red";
        let (z0, z1) = if self.crossing {
            if red { (0., 16.) } else { (0., -16.) }
        } else {
            (8., 8.)
        };
        let l = self.left;
        let model = BlockModel {
            quads: vec![ModelQuad {
                vertices: [[l, 0., z0], [16., 0., z1], [16., 16., z1], [l, 16., z0]],
                normal: [0., 0., 1.],
                face: FaceDirection::South,
                cullface: None,
                uv: [[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
                texture: NO_TEXTURE,
                tint: Rgba::WHITE,
                layer: None,
                shade: false,
            }],
            ambient_occlusion: false,
            is_full_cube: false,
        };
        ResolvedBlock {
            color: if red {
                Rgba::new(255, 0, 0, 128)
            } else {
                Rgba::new(0, 0, 255, 128)
            },
            model: Arc::new(model),
            known: true,
            layer: RenderLayer::Translucent,
        }
    }
}

fn spilled_bands(
    s: &Scene,
    mesh: &blockscope_mesh::Mesh,
    o: &RenderOptions,
) -> (Vec<u8>, crate::band::BandResult) {
    let mut banded = crate::band::BandRenderer::with_budgets(s, o, None, 7, 1, 1).unwrap();
    banded.render_pages(&mesh.pages).unwrap();
    let mut pixels = Vec::new();
    let sink = crate::band::Rows::new(
        crate::band::BandLayout::new(o, 7).unwrap(),
        |row: &[u8]| {
            pixels.extend_from_slice(row);
            Ok(())
        },
    );
    let stats = banded.finish(sink).unwrap();
    assert!(stats.translucent_spilled);
    (pixels, stats)
}

#[test]
fn opaque_wins_coplanar_overlap_but_not_a_nearer_translucent_sheet() {
    struct Layers(f32);
    impl BlockCatalog for Layers {
        fn resolve(&self, state: &BlockStateKey) -> ResolvedBlock {
            let opaque = state.name == "test:red";
            let mut block = Sheets {
                crossing: false,
                left: if opaque { 0. } else { 4. },
            }
            .resolve(state);
            // The two blocks meet at world z = 1; their quads have different widths.
            let face = &mut Arc::make_mut(&mut block.model).quads[0];
            for p in &mut face.vertices {
                p[2] = if opaque { 16. } else { self.0 * 16. };
            }
            if opaque {
                block.color = Rgba::new(255, 0, 0, 255);
                block.layer = RenderLayer::Opaque;
            }
            block
        }
    }
    let s = scene(vec![region(
        "layers",
        [0; 3],
        [1, 1, 2],
        &["test:red", "test:blue"],
        &[0, 1],
    )]);
    let o = RenderOptions {
        width: 61,
        height: 53,
        padding: 3.,
        yaw: 0.,
        elevation: 0.,
        camera_target: Some([0.5, 0.5, 1.5]),
        ..options()
    };
    // At z = 1, f32::EPSILON moves the blue sheet one representable step closer.
    for (offset, expected) in [(f32::EPSILON, [127, 0, 128, 255]), (0., [255, 0, 0, 255])] {
        let layers = Layers(offset);
        let mesh = build_mesh(&s, &layers, &MeshLimits::default()).unwrap();
        let cpu = crate::render_mesh(&s, &mesh, &o).unwrap();
        // Force both the opaque spool and the translucent spill through disk.
        let (pixels, stats) = spilled_bands(&s, &mesh, &o);
        assert!(stats.spool_bytes > 0);
        assert!(cpu.rgba == pixels);
        let r = DdaRenderer::new(&s, &layers, None, &o, DdaLimits::default()).unwrap();
        let budget = Mutex::new(r.budget.clone());
        let mut worker = Worker::new(&r, &budget).unwrap();
        // Test the entire overlap. At (26, 3), coplanar depths differed by one ulp.
        for y in 3..50 {
            for x in 19..54 {
                let index = ((y * o.width + x) * 4) as usize;
                assert_eq!(
                    &cpu.rgba[index..index + 4],
                    expected,
                    "CPU {x},{y} offset {offset}"
                );
                let pixel = worker.sample(&r, x, y, &budget).unwrap();
                assert_eq!(
                    pixel, expected,
                    "{x},{y} offset {offset}, {:?}",
                    worker.hits
                );
            }
        }
    }
}

#[test]
fn folded_translucent_face_has_two_distinct_intersections() {
    struct Fold;
    impl BlockCatalog for Fold {
        fn resolve(&self, s: &BlockStateKey) -> ResolvedBlock {
            let mut model = Sheets {
                crossing: false,
                left: 0.,
            }
            .resolve(s);
            let face = &mut Arc::make_mut(&mut model.model).quads[0];
            face.vertices = [[0., 4., 0.], [0., 12., 16.], [16., 4., 16.], [16., 12., 0.]];
            face.normal = [0., 1., 0.];
            face.face = FaceDirection::Up;
            model
        }
    }
    let s = scene(vec![region("fold", [0; 3], [1; 3], &["test:red"], &[0])]);
    let o = RenderOptions {
        yaw: 0.,
        elevation: 0.25f32.atan().to_degrees(),
        camera_target: Some([0.5, 0.325, 0.5]),
        ..options()
    };
    let m = build_mesh(&s, &Fold, &Default::default()).unwrap();
    let r = DdaRenderer::new(&s, &Fold, None, &o, Default::default()).unwrap();
    let b = Mutex::new(r.budget.clone());
    let mut w = Worker::new(&r, &b).unwrap();
    let pixel = w.sample(&r, 30, 26, &b).unwrap();
    let reference = trace(&m, &r.camera, &o, None, 30, 26);
    assert_eq!(w.hits.len(), 2);
    assert!(w.hits[0].depth + 0.1 < w.hits[1].depth);
    assert_eq!(reference.len(), 2);
    assert!(close(pixel, compose(&reference, [0.; 4])));
    assert_eq!(pixel[3], 192);
}

#[test]
fn exact_translucent_edges_match_both_references_in_memory_and_on_disk() {
    let s = scene(vec![region("plane", [0; 3], [1; 3], &["test:red"], &[0])]);
    let cat = Sheets {
        crossing: false,
        left: 8.125,
    };
    let mesh = build_mesh(&s, &cat, &MeshLimits::default()).unwrap();
    // All three left edges round to the same f32 sample center.
    for offset in [-1e-9, 0., 1e-9] {
        let o = RenderOptions {
            width: 64,
            height: 64,
            padding: 0.,
            yaw: 0.,
            elevation: 0.,
            precision: crate::RenderPrecision::Exact,
            camera_target: Some([0.5 + offset, 0.5, 0.5]),
            ..options()
        };
        let r = DdaRenderer::new(&s, &cat, None, &o, DdaLimits::default()).unwrap();
        let edge = r.camera.project([8.125 / 16., 0., 0.5])[0];
        assert_eq!(edge as f32, 32.5);
        let budget = Mutex::new(r.budget.clone());
        let mut worker = Worker::new(&r, &budget).unwrap();
        let cpu = crate::render_mesh(&s, &mesh, &o).unwrap();
        let mut stream =
            crate::StreamingRenderer::with_translucent_budget(&s, &o, None, 1).unwrap();
        stream.render_pages(&mesh.pages).unwrap();
        let spilled = stream.finish().unwrap();
        let (bands, _) = spilled_bands(&s, &mesh, &o);
        for y in 0..o.height {
            for x in 0..o.width {
                let expected = compose(&trace(&mesh, &r.camera, &o, None, x, y), [0.; 4]);
                if (x, y) == (32, 47) {
                    assert_eq!(
                        expected,
                        if offset < 0. {
                            [0; 4]
                        } else {
                            [255, 0, 0, 128]
                        }
                    );
                }
                let actual = worker.sample(&r, x, y, &budget).unwrap();
                assert_eq!(actual, expected, "DDA {x},{y}, edge {edge}");
                let i = 4 * (x + y * o.width) as usize;
                for (path, image) in [
                    ("table", &cpu.rgba),
                    ("spill", &spilled.rgba),
                    ("bands", &bands),
                ] {
                    assert_eq!(&image[i..i + 4], expected, "{path} {x},{y}, edge {edge}");
                }
            }
        }
    }
}

#[test]
fn controlled_translucent_exceptions_have_independent_witnesses() {
    for case in 0..3 {
        let s = if case == 0 {
            scene(vec![region(
                "crossing",
                [0; 3],
                [1, 1, 2],
                &["test:red", "test:blue"],
                &[0, 1],
            )])
        } else {
            scene(vec![region("plane", [0; 3], [1; 3], &["test:red"], &[0])])
        };
        let cat = Sheets {
            crossing: case == 0,
            left: if case == 2 { 8.125 } else { 0. },
        };
        let o = RenderOptions {
            width: 64,
            height: 64,
            padding: 0.,
            yaw: 0.,
            elevation: 0.,
            camera_target: if case == 2 {
                Some([0.5 - 1e-9, 0.5, 0.5])
            } else {
                None
            },
            ..options()
        };
        let m = build_mesh(&s, &cat, &Default::default()).unwrap();
        let c = Camera::new(&s.bounds, &o).unwrap();
        let mut cpu_options = o.clone();
        if case == 2 {
            cpu_options.precision = crate::RenderPrecision::Fast;
        }
        let cpu = crate::render_mesh(&s, &m, &cpu_options).unwrap();
        let (x, y) = match case {
            0 => (27, 55),
            1 => (10, 53),
            _ => (32, 47),
        };
        let hits = trace(&m, &c, &o, None, x, y);
        let expected = compose(&hits, [0.; 4]);
        let i = 4 * (x + y * 64) as usize;
        let raster = cpu.rgba[i..i + 4].try_into().unwrap();
        let mask = exceptions(&m, &c, &cpu_options, x, y, raster);
        assert!(mask[case], "{case} {mask:?}");
        let mut replay = hits.clone();
        match case {
            0 => {
                assert_eq!(hits.len(), 2);
                assert!(hits[0].rgba[2] > 0.);
                replay.reverse();
            }
            1 => {
                assert_eq!(hits.len(), 1);
                replay.push(hits[0]);
            }
            _ => {
                let px = c.project([8.125 / 16., 0., 0.])[0];
                assert!(px > 32.5 && px as f32 == 32.5);
                assert!(hits.is_empty());
                let mut exact = o.clone();
                exact.camera_target = None;
                replay = trace(
                    &m,
                    &Camera::new(&s.bounds, &exact).unwrap(),
                    &exact,
                    None,
                    x,
                    y,
                );
            }
        }
        assert_ne!(
            expected, raster,
            "fixture {case} needs to expose a difference"
        );
        assert!(
            close(compose(&replay, [0.; 4]), raster),
            "CPU replay case {case}"
        );
        let r = DdaRenderer::new(&s, &cat, None, &o, DdaLimits::default()).unwrap();
        let b = Mutex::new(r.budget.clone());
        let mut worker = Worker::new(&r, &b).unwrap();
        assert!(close(worker.sample(&r, x, y, &b).unwrap(), expected));
    }
}
