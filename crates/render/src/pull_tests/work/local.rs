use super::*;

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
