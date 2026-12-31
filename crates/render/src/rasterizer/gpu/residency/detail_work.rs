use super::*;
use blockscope_core::LitematicFile;
use blockscope_material::{AssetSource, MaterialSet};
use fixture::*;

#[path = "../../../../../litematic/tests/support/mod.rs"]
mod fixture;
use crate::rasterizer::gpu::support;

// Count the actual encoded node and quad candidates along a +Z ray. Ignore
// early depth rejection so a favourable traversal order cannot hide overlap.
fn visits(data: &[u32], x: f32, y: f32) -> (usize, usize) {
    let mut at = data[55] as usize + 8;
    let mut nodes = 0;
    let mut tests = 0;
    while at < data[56] as usize + 8 {
        nodes += 1;
        let next = data[at + 6] as usize + 8;
        if [x, y]
            .into_iter()
            .enumerate()
            .any(|(a, v)| v < f32::from_bits(data[at + a]) || v > f32::from_bits(data[at + 3 + a]))
        {
            at = next;
        } else if data[at + 7] == 0 {
            at += 8;
        } else {
            tests += match data[at + 7] {
                255 => data[data[at + 11] as usize + 8] as usize,
                n => n as usize,
            };
            at = next;
        }
    }
    (nodes, tests)
}

fn index(materials: &MaterialSet, n: usize, translated: bool) -> Vec<u32> {
    let mut seed = 1234567u32;
    let mut entities = Vec::new();
    let mixed = !translated && n % 2 == 1 && n != 10923;
    for i in 0..n - usize::from(mixed) {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let x = (seed >> 24) as f32 + if i % 2 == 0 { 0. } else { 512. };
        let y = ((seed >> 16) & 63) as f32;
        let anchor = (i / 2 * 16) as f32;
        let pos = if translated {
            [anchor, 0., 0.]
        } else {
            [x, y, 0.]
        };
        let mut fields = [
            string("id", "minecraft:block_display"),
            double_list("Pos", &pos.map(f64::from)),
            compound("block_state", &string("Name", "minecraft:stone")),
        ]
        .concat();
        if translated {
            fields.extend(compound(
                "transformation",
                &float_list("translation", &[x - anchor, y, 0.]),
            ));
        }
        entities.push(compound_payload(&fields));
    }
    if mixed {
        entities.push(compound_payload(
            &[
                string("id", "minecraft:armor_stand"),
                double_list("Pos", &[5., 4., 1.]),
            ]
            .concat(),
        ));
    }
    let region = region_with_palette_and_lists(
        "r",
        [0; 3],
        [1; 3],
        None,
        &[palette_entry("air")],
        &[0],
        &RegionLists {
            entities,
            ..Default::default()
        },
    );
    let bytes = litematic(7, None, 3700, &[], &[region]);
    let world = LitematicFile::parse_for_render(&bytes, &Default::default(), &Default::default())
        .unwrap()
        .into_render_scene()
        .unwrap();
    let source = blockscope_entity_mesh::prepare_scene_stream(
        &world,
        Some(materials),
        &Default::default(),
        Default::default(),
    )
    .unwrap();
    let mut data = vec![0; 80];
    data[7] = 1;
    append(
        &mut data,
        false,
        &source,
        [0; 3],
        &Default::default(),
        1 << 30,
    )
    .unwrap();
    data
}

#[test]
fn spatial_ray_work_across_pages_and_overlaps() {
    let pack = tempfile::tempdir().unwrap();
    support::pack(pack.path());
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    for translated in [false, true] {
        for n in [1024, 2048, 4096, 8192, 10922] {
            let mut last = None;
            for count in [n, n + 1] {
                let data = index(&materials, count, translated);
                let (nodes, tests) = visits(&data, 384., 32.);
                assert!(
                    nodes < 64 && tests == 0,
                    "{count}: gap {nodes} nodes, {tests} tests"
                );
                let mut work = 0;
                let mut hits = 0;
                for i in 0..256 {
                    let (nodes, tests) = visits(&data, i as f32 + 0.5, (i * 17 % 64) as f32 + 0.5);
                    work += nodes + 4 * tests;
                    hits += tests;
                }
                assert!(hits > 0 && work < 256 * 256, "{count}: {work}, {hits}");
                if let Some(prev) = last {
                    assert!(work * 2 <= prev * 3, "{count}: {prev} -> {work}");
                }
                last = Some(work);
                assert!(
                    !Layers::select(&data, 10, false, true).deep(),
                    "{count}: opaque rays acquired a glass sort window"
                );
            }
        }
    }
}
