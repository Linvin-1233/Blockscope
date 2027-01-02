use super::*;
mod local;
mod overdraw;
use blockscope_scene::Scene;
thread_local! { pub(crate) static INDEX_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

#[test]
fn sparse_distance() {
    let mut prev = None;
    let mut work = None;
    for gap in [255, 511, 1023, 2047, 2048, 4095, 8191, 16383, 32767] {
        let scene = support::scene(
            [0, gap]
                .map(|i| support::region(&format!("r{i}"), [i; 3], [1; 3], &PALETTE, &[3]))
                .into(),
        );
        let w = measure(scene, &view(2048, 2048), None);
        if let Some(last) = work {
            continuous(last, w);
        }
        work = Some(w);
        let bytes = INDEX_BYTES.get();
        if let Some(last) = prev {
            assert!(
                bytes <= last + (1 << 20),
                "gap {gap}: index {last} -> {bytes}"
            );
        }
        prev = Some(bytes);
    }
}

#[test]
fn sparse_columns_pay_for_touched_pages() {
    let mut regions = Vec::new();
    for j in 0..4 {
        regions.push(support::region(
            &format!("r{j}"),
            [2 * j, 0, 128 * j],
            [1, 8192, 1],
            &PALETTE,
            &[3; 8192],
        ));
        for z in [16384, 16383, 32767, 32768] {
            let mut input = regions.clone();
            input.push(support::region(
                "end",
                [8191, 8191, z],
                [1; 3],
                &PALETTE,
                &[3],
            ));
            measure(support::scene(input), &view(4096, 4096), None);
            let bytes = INDEX_BYTES.get();
            let pages = (j as usize + 1) * 512 + 1;
            assert!(
                bytes <= pages * 1024 + 65536,
                "{pages} pages: {bytes} bytes"
            );
        }
    }
}

fn cutout() -> (tempfile::TempDir, blockscope_material::MaterialSet) {
    let dir = tempfile::tempdir().unwrap();
    support::cutout_pack(dir.path());
    let mut source = blockscope_material::AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    (dir, blockscope_material::MaterialSet::open(source).unwrap())
}

#[test]
fn gaps_between_posts_do_not_keep_whole_packets_alive() {
    struct Posts;
    impl BlockCatalog for Posts {
        fn resolve(&self, state: &BlockStateKey) -> ResolvedBlock {
            let mut block = ColorBlockCatalog::default().resolve(state);
            if state.name == "test:posts" {
                block.layer = blockscope_mesh::RenderLayer::Cutout;
                let model = Arc::make_mut(&mut block.model);
                model.is_full_cube = false;
                let cube = std::mem::take(&mut model.quads);
                for offset in [3., 9.] {
                    for mut q in cube.clone() {
                        q.cullface = None;
                        for [x, y, z] in &mut q.vertices {
                            *x = offset + *x / 8.;
                            *z = offset + *z / 8.;
                            *y *= 0.5;
                        }
                        model.quads.push(q);
                    }
                }
            }
            block
        }
    }
    let mut o = view(384, 216);
    o.yaw = 45.;
    o.elevation = 30.;
    let post = |wet: bool| {
        BlockStateKey::new(
            "test:posts",
            [(
                "waterlogged".into(),
                if wet { "true" } else { "false" }.into(),
            )]
            .into(),
        )
    };
    let sample = |first, materials: &[bool]| {
        let width = 48 / materials.len();
        let scene = support::scene(
            materials
                .iter()
                .enumerate()
                .map(|(i, &wet)| {
                    let mut values = vec![0; width * 20 * 48];
                    if i == 0 {
                        values[0] = first;
                    }
                    support::region_states(
                        &format!("posts{i}"),
                        [(i * width) as i64, 0, 0],
                        [width as u32, 20, 48],
                        &[post(wet), BlockStateKey::simple("minecraft:stone")],
                        &values,
                    )
                })
                .collect(),
        );
        StreamingRenderer::pull(&scene, &o, &Posts, &TextureSet::new(), None).unwrap();
        let w = work();
        let [_, faces, tests, ..] = WORK.get();
        assert!(
            tests > 0 && faces < u64::from(o.width * o.height),
            "{faces} faces"
        );
        w
    };
    for materials in [&[false][..], &[true], &[false, true], &[true, true]] {
        continuous(sample(0, materials), sample(1, materials));
    }
}

#[test]
fn axial_material_edit() {
    let (_dir, m) = cutout();
    let mut values = vec![0; 32 * 8 * 512];
    let mut sample = |slot| {
        values[0] = slot;
        let scene = support::scene(vec![support::region(
            "r",
            [0; 3],
            [32, 8, 512],
            &["minecraft:stone", "minecraft:gold_block"],
            &values,
        )]);
        measure(scene, &view(256, 64), Some(&m))
    };
    continuous(sample(0), sample(1));
    let mut last = None;
    let total = values.len();
    for n in (0..total.ilog2())
        .flat_map(|i| [1usize << i, (1usize << i) + 1])
        .chain([total - 1, total])
    {
        values.fill(0);
        for i in 0..n {
            values[(i * (total - 1)) % total] = 1;
        }
        let scene = support::scene(vec![support::region(
            "r",
            [0; 3],
            [32, 8, 512],
            &["minecraft:stone", "minecraft:gold_block"],
            &values,
        )]);
        let w = measure(scene, &view(256, 64), Some(&m));
        if let Some((prev, a)) = last
            && n == prev + 1
        {
            continuous(a, w);
        }
        last = Some((n, w));
    }
}

#[test]
fn adjacent_glass_layers() {
    let (_dir, m) = glass_pack(1);
    let mut o = view(32, 32);
    o.texture_filter = blockscope_material::TextureFilter::Linear;
    for yaw in [0., 0.001] {
        o.yaw = yaw;
        o.camera_zoom = Some(2.);
        let mut last = None;
        for n in 16..=272 {
            let v: Vec<_> = (0..n).map(|i| 1 + i % 2).collect();
            let w = measure(terrain([1, 1, n], &v), &o, Some(&m));
            if let Some(prev) = last {
                continuous(prev, w);
            }
            last = Some(w);
        }
    }
}

#[test]
fn adjacent_zoom() {
    let (_dir, m) = glass_pack(88);
    let (_holes, holes) = cutout();
    for (name, materials) in [("stone", &m), ("stone", &holes), ("red_stained_glass", &m)] {
        let scene = support::scene(vec![support::region(
            "wall",
            [0; 3],
            [256, 64, 1],
            &[&format!("minecraft:{name}")],
            &[0; 16384],
        )]);
        let mut o = view(96, 48);
        o.yaw = 45.;
        o.elevation = 30.;
        let fit = crate::Camera::new(&scene.bounds, &o).unwrap().scale();
        let prep = blockscope_entity_mesh::prepare_scene_stream(
            &scene,
            Some(materials),
            &MeshLimits::default(),
            Default::default(),
        )
        .unwrap();
        let mut last = None;
        for i in 0..=320 {
            let scale = 0.1 * 640f64.powf(i as f64 / 320.);
            o.camera_zoom = Some(scale / fit);
            StreamingRenderer::pull_prepared(&o, &prep, None).unwrap();
            let w = work();
            if let Some(prev) = last {
                continuous(prev, w);
            }
            last = Some(w);
        }
    }
}

#[test]
fn overlapping_overhangs() {
    let mut o = view(96, 64);
    o.camera_zoom = Some(0.25);
    let mut reference = None;
    for n in 1..=4 {
        let scene = support::scene(
            (0..n)
                .map(|i| support::region(&format!("r{i}"), [0; 3], [1; 3], &["test:reach"], &[0]))
                .collect(),
        );
        let image = StreamingRenderer::pull(
            &scene,
            &o,
            &Mixed(Default::default()),
            &TextureSet::new(),
            None,
        )
        .unwrap()
        .0;
        let alpha = image
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| c[3])
            .max()
            .unwrap();
        assert_eq!(alpha, 88);
        assert_eq!(
            reference.get_or_insert_with(|| image.rgba.clone()),
            &image.rgba
        );
    }
}

#[test]
fn deferred_display_blends_once() {
    use blockscope_nbt::{NbtCompound, NbtValue};
    let (dir, _) = glass_pack(88);
    let textures = dir.path().join("assets/minecraft/textures");
    let dragon = textures.join("entity/enderdragon");
    std::fs::create_dir_all(&dragon).unwrap();
    for name in ["dragon.png", "dragon_eyes.png"] {
        std::fs::copy(
            textures.join("block/red_stained_glass.png"),
            dragon.join(name),
        )
        .unwrap();
    }
    let mut source = blockscope_material::AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let m = blockscope_material::MaterialSet::open(source).unwrap();
    let mut scene = terrain([1, 1, 65], &(0..65).map(|i| 1 + i % 2).collect::<Vec<_>>());
    for (id, pos, slot) in [
        ("block_display", [0.; 3], 3),
        ("block_display", [0., 0., 65.], 2),
        ("ender_dragon", [12., 0., 5.], 0),
    ] {
        let mut state = NbtCompound::default();
        state.insert("Name".into(), NbtValue::String(PALETTE[slot].into()));
        let mut data = NbtCompound::default();
        data.insert("block_state".into(), NbtValue::Compound(state));
        scene.regions[0].entities.push(blockscope_scene::Entity {
            id: format!("minecraft:{id}"),
            local_pos: pos,
            rotation: [0.; 2],
            motion: None,
            data,
        });
    }
    let scene = support::scene(scene.regions);
    let prep = blockscope_entity_mesh::prepare_scene_stream(
        &scene,
        Some(&m),
        &MeshLimits::default(),
        Default::default(),
    )
    .unwrap();
    assert!(prep.textures.has_entity_texture_passes());
    let o = view(167, 111);
    let mut old = StreamingRenderer::new(&scene, &o, Some(&prep.textures)).unwrap();
    let _ = prep
        .try_stream_pages(None, |p| {
            old.render_pages(&p).unwrap();
            std::ops::ControlFlow::<()>::Continue(())
        })
        .unwrap();
    let expected = old.finish().unwrap();
    let actual = StreamingRenderer::pull_prepared(&o, &prep, None).unwrap().0;
    for (a, b) in actual
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(expected.rgba.as_chunks::<4>().0)
    {
        assert_eq!(a, b);
    }
}
const PALETTE: [&str; 4] = [
    "minecraft:air",
    "minecraft:red_stained_glass",
    "minecraft:blue_stained_glass",
    "minecraft:stone",
];
fn view(width: u32, height: u32) -> RenderOptions {
    RenderOptions {
        width,
        height,
        padding: 0.,
        yaw: 0.,
        elevation: 0.,
        supersample: 1,
        threads: 1,
        ..Default::default()
    }
}
fn measure(
    scene: Scene,
    o: &RenderOptions,
    materials: Option<&blockscope_material::MaterialSet>,
) -> u64 {
    let prep = blockscope_entity_mesh::prepare_scene_stream(
        &scene,
        materials,
        &MeshLimits::default(),
        Default::default(),
    )
    .unwrap();
    StreamingRenderer::pull_prepared(o, &prep, None).unwrap();
    work()
}
fn work() -> u64 {
    let [cells, faces, tests, projects, back, bytes] = WORK.get();
    let w = cells + 4 * faces + tests + 16 * projects + back;
    eprintln!(
        "W={w} cells={cells} faces={faces} tests={tests} projects={projects} back={back} mask_bytes={bytes}"
    );
    w
}
fn terrain(size: [u32; 3], values: &[u32]) -> Scene {
    support::scene(vec![support::region("r", [0; 3], size, &PALETTE, values)])
}
fn continuous(a: u64, b: u64) {
    assert!(a.max(b) <= a.min(b) * 3 / 2 + 4096, "work {a} -> {b}");
}
fn sweep(lo: usize, hi: usize, mut sample: impl FnMut(usize) -> u64) {
    let mut left = lo;
    let mut a = sample(left);
    while left < hi {
        let mut right = (left * 2).min(hi);
        let mut b = sample(right);
        assert!(
            b <= a * 22 / 10 + 4096 || right - left > 1,
            "doubling {a} -> {b}"
        );
        if b > a * 22 / 10 + 4096 || a > b * 2 + 4096 {
            while right - left > 1 {
                let mid = (left + right) / 2;
                let c = sample(mid);
                if c > a * 3 / 2 + 4096 || a > c * 3 / 2 + 4096 {
                    right = mid;
                    b = c;
                } else {
                    left = mid;
                    a = c;
                }
            }
            eprintln!("adjacent {left}..{right}");
            continuous(a, b);
        }
        left = right;
        a = b;
    }
}
#[test]
fn axial_mixed_columns() {
    for axis in [0., 90.] {
        let mut o = view(256, 64);
        o.yaw = axis;
        let mut v: Vec<_> = (0..64 * 256).map(|i| 1 + (i / 64) % 2).collect();
        let mut sample = |extra, yaw| {
            v[0] = extra;
            o.yaw = yaw;
            let mut data = v.clone();
            if axis != 0. {
                for i in 0..v.len() {
                    data[i % 64 * 256 + i / 64] = v[i];
                }
            }
            let size = if axis == 0. {
                [64, 1, 256]
            } else {
                [256, 1, 64]
            };
            measure(terrain(size, &data), &o, None)
        };
        let a = sample(0, axis);
        let b = sample(3, axis);
        let c = sample(3, axis + 0.001);
        continuous(a, b);
        assert!(b <= c * 3 / 2 + 4096);
    }
}
#[test]
fn sparse_fill() {
    sweep(32, 512, |n: usize| {
        let mut v = vec![0; 128 * 128 * 32];
        v[..n].fill(3);
        measure(terrain([128, 128, 32], &v), &view(256, 144), None)
    });
}
#[test]
fn distant_models() {
    sweep(4096, 16384, |n: usize| {
        let mut v = vec![0; 32 * 32 * 32];
        v[..n].fill(1);
        let scene = support::scene(vec![support::region(
            "r",
            [0; 3],
            [32; 3],
            &["minecraft:stone", "test:far"],
            &v,
        )]);
        let mut o = view(128, 128);
        o.yaw = 45.;
        o.elevation = 30.;
        StreamingRenderer::pull(
            &scene,
            &o,
            &Mixed(Default::default()),
            &TextureSet::new(),
            None,
        )
        .unwrap();
        work()
    });
}
#[test]
fn equivalent_cube_storage() {
    let p: Vec<_> = (0..2048)
        .map(|i| {
            BlockStateKey::new(
                "minecraft:stone",
                [("variant".into(), i.to_string())].into(),
            )
        })
        .collect();
    let v: Vec<_> = (0..2048).collect();
    let scene = support::scene(vec![support::region_states(
        "r",
        [0; 3],
        [2048, 1, 1],
        &p,
        &v,
    )]);
    let mut o = view(256, 64);
    o.yaw = 30.;
    measure(scene, &o, None);
    assert!(WORK.get()[5] <= 4 << 20, "phase storage {}", WORK.get()[5]);
}
#[test]
fn separated_regions_skip_empty_depth() {
    let mut o = view(96, 64);
    o.yaw = 0.001;
    let sample = |gap| {
        let regions = [0, gap]
            .map(|z| support::region(&format!("z{z}"), [0, 0, z], [8, 1, 1], &PALETTE, &[1; 8]));
        let scene = support::scene(regions.into());
        StreamingRenderer::pull(
            &scene,
            &o,
            &Mixed(Default::default()),
            &TextureSet::new(),
            None,
        )
        .unwrap();
        work()
    };
    continuous(sample(32), sample(32768));
}
#[test]
fn faint_glass() {
    let (_dir, m) = glass_pack(1);
    let mut last = 0;
    for depth in [512, 1024, 2048] {
        let mut v = vec![0; 216 * depth];
        for i in 0..depth {
            v[i * 216] = 1 + (i % 2) as u32;
        }
        let mut sample = |n: usize| {
            v[32..40].fill(0);
            v[32..32 + n].fill(3);
            measure(
                terrain([216, 1, depth as u32], &v),
                &view(1728, 512),
                Some(&m),
            )
        };
        let a = sample(0);
        sweep(1, 8, &mut sample);
        if last > 0 {
            assert!(a <= last * 22 / 10 + 4096);
        }
        last = a;
    }
}
#[test]
fn nonconverging_rays_visit_each_cell_at_most_twice() {
    let (_dir, materials) = glass_pack(1);
    let mut prior = None;
    for depth in [2048, 4096, 8192, 16384] {
        let v: Vec<_> = (0..depth).map(|i| 1 + i % 2).collect();
        let w = measure(terrain([1, 1, depth], &v), &view(4, 4), Some(&materials));
        let [cells, _, _, _, reverse, _] = WORK.get();
        assert!(
            cells + reverse <= 2 * u64::from(depth),
            "depth {depth}: {cells} + {reverse} probes"
        );
        if let Some(last) = prior {
            assert!(w <= last * 22 / 10 + 4096, "depth {depth}: {last} -> {w}");
        }
        prior = Some(w);
    }
}
fn displays(width: usize, count: usize, stones: usize, glass: bool) -> Scene {
    use nbt::*;
    let entities = (0..count)
        .map(|i| {
            let mut data = string("id", "minecraft:block_display");
            data.extend(double_list(
                "Pos",
                &[if glass { 0. } else { i.min(width - 1) as f64 }, 0., 0.],
            ));
            data.extend(compound(
                "block_state",
                &string("Name", PALETTE[if glass { 1 + i % 2 } else { 3 }]),
            ));
            compound_payload(&data)
        })
        .collect();
    let mut words = vec![0; (width * 4).div_ceil(32)];
    words[0] = ((1i64 << (2 * stones)) - 1) << 2;
    let region = region_with_palette_and_lists(
        "r",
        [0; 3],
        [width as i32, 4, 1],
        None,
        &PALETTE.map(palette_entry),
        &words,
        &RegionLists {
            entities,
            ..Default::default()
        },
    );
    let bytes = litematic(7, None, 3465, &[], &[region]);
    blockscope_core::LitematicFile::parse_for_render(
        &bytes,
        &Default::default(),
        &Default::default(),
    )
    .unwrap()
    .into_scene()
    .unwrap()
}
#[test]
fn placement_scale() {
    let (_dir, m) = glass_pack(128);
    let sample = |w, n| measure(displays(w, n, 0, false), &view(1024, 64), Some(&m));
    // The first 1024 positions stay fixed. Only the appended placement
    // crosses the old right edge.
    continuous(sample(1024, 1024), sample(1025, 1025));
}
#[test]
fn stacked_displays() {
    let (_dir, m) = glass_pack(128);
    let sample = |n| measure(displays(8, 256, n, true), &view(630, 630), Some(&m));
    sweep(1, 7, sample);
}
#[test]
fn extreme_zoom() {
    let scene = terrain([1; 3], &[3]);
    let mut o = view(101, 65);
    o.supersample = 3;
    o.yaw = 45.;
    o.elevation = 30.;
    o.camera_zoom = Some(1e17);
    let prep = blockscope_entity_mesh::prepare_scene_stream(
        &scene,
        None,
        &MeshLimits::default(),
        Default::default(),
    )
    .unwrap();
    let mut r = StreamingRenderer::new(&scene, &o, Some(&prep.textures)).unwrap();
    let _ = prep
        .try_stream_pages(None, |p| {
            r.render_pages(&p).unwrap();
            std::ops::ControlFlow::<()>::Continue(())
        })
        .unwrap();
    let expected = r.finish().unwrap();
    let actual = StreamingRenderer::pull_prepared(&o, &prep, None).unwrap().0;
    assert_eq!(
        actual
            .rgba
            .chunks(4)
            .zip(expected.rgba.chunks(4))
            .filter(|(a, b)| a != b)
            .count(),
        0
    );
}
