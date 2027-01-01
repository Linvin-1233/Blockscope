use super::*;

#[test]
fn quantized_columns_stop_at_the_last_owner() {
    let mut o = view(65, 59);
    o.yaw = 90.;
    let image = |length: i64| {
        let scene = support::scene(
            [0, length - 1]
                .map(|x| support::region(&format!("r{x}"), [x, 0, 0], [1; 3], &PALETTE, &[3]))
                .into(),
        );
        StreamingRenderer::pull(
            &scene,
            &o,
            &ColorBlockCatalog::default(),
            &TextureSet::new(),
            None,
        )
        .unwrap()
        .0
        .rgba
    };
    let reference = image(128);
    assert_ne!(reference[(29 * 65 + 32) * 4 + 3], 0);
    for length in [65537, 131073, 524287] {
        assert!(image(length) == reference, "length {length}");
    }
}

#[test]
fn gaps_survive_more_than_one_face_word() {
    struct Posts(usize);
    impl BlockCatalog for Posts {
        fn resolve(&self, state: &BlockStateKey) -> ResolvedBlock {
            let mut b = ColorBlockCatalog::default().resolve(state);
            let model = Arc::make_mut(&mut b.model);
            model.is_full_cube = false;
            for q in &mut model.quads {
                q.cullface = None;
                for [x, y, z] in &mut q.vertices {
                    *x = 7. + *x / 8.;
                    *z = 7. + *z / 8.;
                    *y *= 0.375;
                }
            }
            model.quads = model
                .quads
                .iter()
                .cycle()
                .take(self.0 * model.quads.len())
                .cloned()
                .collect();
            b
        }
    }
    let scene = posts(0, 0);
    let mut o = view(728, 536);
    o.yaw = 45.;
    o.elevation = 30.;
    let sample = |n| {
        let (out, _) =
            StreamingRenderer::pull(&scene, &o, &Posts(n), &TextureSet::new(), None).unwrap();
        (WORK.get()[0], out.rgba)
    };
    let (before, reference) = sample(21);
    let (after, actual) = sample(22);
    assert_eq!(before, after);
    assert!(actual == reference);
}

#[test]
fn different_corner_shapes_keep_post_work_independent_of_palette_order() {
    struct Posts;
    impl BlockCatalog for Posts {
        fn resolve(&self, state: &BlockStateKey) -> ResolvedBlock {
            let mut b = ColorBlockCatalog::default().resolve(state);
            let i: f32 = state.name.strip_prefix("test:p").unwrap().parse().unwrap();
            let model = Arc::make_mut(&mut b.model);
            model.is_full_cube = false;
            for q in &mut model.quads {
                q.cullface = None;
                for [x, y, z] in &mut q.vertices {
                    *x = 7. + *x / 8.;
                    *z = 7. + *z / 8.;
                    *y *= 0.375 + i / 1024.;
                }
            }
            b
        }
    }
    let sample = |n: u32, reverse: bool| {
        let mut palette: Vec<_> = (0..=n)
            .map(|i| BlockStateKey::simple(format!("test:p{i}")))
            .collect();
        let mut cells = vec![0; 48 * 48 * 16];
        for i in 0..n as usize {
            cells[(i / 64 * 48 + i / 8 % 8) * 48 + i % 8] = i as u32 + 1;
        }
        if reverse {
            palette.reverse();
            cells.iter_mut().for_each(|x| *x = n - *x);
        }
        let scene = support::scene(vec![support::region_states(
            "posts",
            [0; 3],
            [48, 16, 48],
            &palette,
            &cells,
        )]);
        let mut o = view(364, 268);
        o.yaw = 45.;
        o.elevation = 30.;
        StreamingRenderer::pull(&scene, &o, &Posts, &TextureSet::new(), None).unwrap();
        let [cells, faces, ..] = WORK.get();
        [cells, faces]
    };
    let original = sample(0, false);
    let edited = sample(250, true);
    assert_eq!(sample(250, false), edited);
    for (a, b) in original.into_iter().zip(edited) {
        assert!(b <= a + 8192, "{original:?} -> {edited:?}");
    }
}

#[test]
fn wide_corner_does_not_expand_distant_candidates_when_bins_run_out() {
    struct Posts;
    impl BlockCatalog for Posts {
        fn resolve(&self, state: &BlockStateKey) -> ResolvedBlock {
            let mut b = ColorBlockCatalog::default().resolve(state);
            let model = Arc::make_mut(&mut b.model);
            model.is_full_cube = false;
            let height = state
                .name
                .strip_prefix("test:p")
                .map(|s| (6. + s.parse::<f32>().unwrap() / 4096.) / 16.);
            for q in &mut model.quads {
                q.cullface = None;
                for [x, y, z] in &mut q.vertices {
                    if let Some(h) = height {
                        *x = 7. + *x / 8.;
                        *z = 7. + *z / 8.;
                        *y *= h;
                    } else {
                        *y *= 0.5;
                    }
                }
            }
            b
        }
    }
    for (n, w, h, yaw, elevation) in [(2000, 417, 316, 38.7, 26.1), (6241, 503, 377, 45., 30.)] {
        let mut palette: Vec<_> = (0..=n)
            .map(|i| BlockStateKey::simple(format!("test:p{i}")))
            .collect();
        palette.push(BlockStateKey::simple("test:wide"));
        let sample = |wide: usize| {
            let mut cells = vec![0; 64 * 24 * 64];
            for i in 0..n + wide {
                cells[(i / 400 * 64 + i / 20 % 20) * 64 + i % 20] = i as u32 + 1;
            }
            let scene = support::scene(vec![support::region_states(
                "posts",
                [-31, -11, -37],
                [64, 24, 64],
                &palette,
                &cells,
            )]);
            let mut o = view(w, h);
            o.yaw = yaw;
            o.elevation = elevation;
            StreamingRenderer::pull(&scene, &o, &Posts, &TextureSet::new(), None).unwrap();
            let [cells, faces, tests, ..] = WORK.get();
            [cells, faces, tests]
        };
        let before = sample(0);
        let after = sample(1);
        for (a, b) in before.into_iter().zip(after) {
            assert!(b <= a + 8192, "{n}: {before:?} -> {after:?}");
        }
    }
}

fn models() -> (tempfile::TempDir, blockscope_material::MaterialSet) {
    let dir = tempfile::tempdir().unwrap();
    support::cutout_pack(dir.path());
    let root = dir.path().join("assets/minecraft");
    for (name, elements) in [
        ("post", r#"[{"from":[7,0,7],"to":[9,6,9]}]"#),
        ("step", r#"[{"from":[0,0,0],"to":[16,8,16]}]"#),
        (
            "cross",
            r#"[{"from":[7,0,0],"to":[9,16,16]},{"from":[0,0,7],"to":[16,16,9]}]"#,
        ),
    ] {
        std::fs::write(
            root.join(format!("blockstates/{name}.json")),
            format!(r#"{{"variants":{{"":{{"model":"block/{name}"}}}}}}"#),
        )
        .unwrap();
        let elements = elements.replace(
            '}',
            r#","faces":{
                "north":{"texture":"block/test_texture"},
                "east":{"texture":"block/test_texture"},
                "south":{"texture":"block/test_texture"},
                "west":{"texture":"block/test_texture"},
                "up":{"texture":"block/test_texture"}
            }}"#,
        );
        std::fs::write(
            root.join(format!("models/block/{name}.json")),
            format!(r#"{{"elements":{elements}}}"#),
        )
        .unwrap();
    }
    let mut source = blockscope_material::AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    (dir, blockscope_material::MaterialSet::open(source).unwrap())
}

fn counts(
    scene: &Scene,
    m: &blockscope_material::MaterialSet,
    o: &RenderOptions,
    shared: bool,
) -> [u64; 2] {
    let mut prep = blockscope_entity_mesh::prepare_scene_stream(
        scene,
        Some(m),
        &MeshLimits::default(),
        Default::default(),
    )
    .unwrap();
    if shared {
        prep.prepare_views();
    }
    StreamingRenderer::pull_prepared(o, &prep, None).unwrap();
    let [cells, faces, ..] = WORK.get();
    assert!(faces > 0);
    [cells, faces]
}

fn posts(slot: u32, index: usize) -> Scene {
    let mut values = vec![0; 96 * 32 * 96];
    values[index] = slot;
    support::scene(vec![support::region(
        "posts",
        [-55, -9, -73],
        [96, 32, 96],
        &["minecraft:post", "minecraft:step", "minecraft:stone"],
        &values,
    )])
}

#[test]
fn changing_one_shape_keeps_distant_post_gaps() {
    let (_dir, m) = models();
    let o = RenderOptions {
        width: 512,
        height: 350,
        supersample: 2,
        yaw: 45.,
        elevation: 30.,
        ..Default::default()
    };
    let before = counts(&posts(0, 0), &m, &o, false);
    for i in [0, (16 * 96 + 48) * 96 + 48] {
        let after = counts(&posts(1, i), &m, &o, false);
        for (a, b) in before.into_iter().zip(after) {
            assert!(b <= a + 8192, "{before:?} -> {after:?}");
        }
    }
}

#[test]
fn shared_views_preserve_packet_work() {
    let (_dir, m) = models();
    let scene = posts(2, 0);
    let o = RenderOptions {
        width: 340,
        height: 232,
        supersample: 2,
        yaw: 45.,
        elevation: 30.,
        ..Default::default()
    };
    assert_eq!(counts(&scene, &m, &o, false), counts(&scene, &m, &o, true));
}

#[test]
fn fast_crossed_cutouts_share_cell_lookups() {
    let (_dir, m) = models();
    let scene = support::scene(vec![support::region(
        "cross",
        [-43, -21, -67],
        [17, 9, 21],
        &["minecraft:cross"],
        &[0; 17 * 9 * 21],
    )]);
    let o = RenderOptions {
        width: 81,
        height: 57,
        supersample: 4,
        yaw: 134.9999,
        elevation: 19.,
        precision: RenderPrecision::Fast,
        ..Default::default()
    };
    let [cells, _] = counts(&scene, &m, &o, false);
    assert!(cells < 20000, "{cells} lookups");
}
