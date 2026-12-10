use crate::{DecodeLimits, LitematicFile, LitematicLimits};
use std::hint::black_box;
use std::time::Instant;

const SIZE: usize = 256;
const VOLUME: usize = SIZE * SIZE * SIZE;
const PALETTE_LEN: u32 = 17;
const BITS: u32 = 5;
const PREVIEW_LEN: usize = 2 * 1024 * 1024;
const SAMPLES: usize = 15;

fn named(tag: u8, name: &str, payload: &[u8], output: &mut Vec<u8>) {
    output.push(tag);
    output.extend_from_slice(&(name.len() as u16).to_be_bytes());
    output.extend_from_slice(name.as_bytes());
    output.extend_from_slice(payload);
}

fn compound(name: &str, children: Vec<u8>, output: &mut Vec<u8>) {
    let mut payload = children;
    payload.push(0);
    named(10, name, &payload, output);
}

fn int(name: &str, value: i32, output: &mut Vec<u8>) {
    named(3, name, &value.to_be_bytes(), output);
}

fn string(name: &str, value: &str, output: &mut Vec<u8>) {
    let mut payload = (value.len() as u16).to_be_bytes().to_vec();
    payload.extend_from_slice(value.as_bytes());
    named(8, name, &payload, output);
}

fn vec3i(name: &str, value: i32, output: &mut Vec<u8>) {
    let mut children = Vec::new();
    for axis in ["x", "y", "z"] {
        int(axis, value, &mut children);
    }
    compound(name, children, output);
}

fn region_children() -> Vec<u8> {
    let mut region = Vec::new();
    vec3i("Position", 0, &mut region);
    vec3i("Size", SIZE as i32, &mut region);
    let mut palette = vec![10];
    palette.extend_from_slice(&PALETTE_LEN.to_be_bytes());
    for index in 0..PALETTE_LEN {
        let mut entry = Vec::new();
        let name = if index == 0 {
            "minecraft:air".to_string()
        } else {
            format!("minecraft:benchmark_{index}")
        };
        string("Name", &name, &mut entry);
        entry.push(0);
        palette.extend_from_slice(&entry);
    }
    named(9, "BlockStatePalette", &palette, &mut region);

    let word_count = (VOLUME as u64 * u64::from(BITS)).div_ceil(64) as usize;
    let mut words = vec![0u64; word_count];
    for index in 0..VOLUME {
        let value =
            u64::from(((index as u32).wrapping_mul(37) ^ (index as u32 >> 7)) % PALETTE_LEN);
        let offset = index as u64 * u64::from(BITS);
        let word = (offset / 64) as usize;
        let shift = (offset % 64) as u32;
        words[word] |= value << shift;
        if shift + BITS > 64 {
            words[word + 1] |= value >> (64 - shift);
        }
    }
    let mut states = (word_count as i32).to_be_bytes().to_vec();
    for word in words {
        states.extend_from_slice(&word.to_be_bytes());
    }
    named(12, "BlockStates", &states, &mut region);
    for name in [
        "TileEntities",
        "Entities",
        "PendingBlockTicks",
        "PendingFluidTicks",
    ] {
        named(9, name, &[10, 0, 0, 0, 0], &mut region);
    }
    region
}

fn fixture() -> Vec<u8> {
    let mut output = vec![10, 0, 0];
    int("Version", 7, &mut output);
    int("MinecraftDataVersion", 3700, &mut output);

    let mut metadata = Vec::new();
    string("Name", "parser-simd-benchmark", &mut metadata);
    let mut preview = (PREVIEW_LEN as i32).to_be_bytes().to_vec();
    for index in 0..PREVIEW_LEN {
        let value = (index as i32).wrapping_mul(1_103_515_245).rotate_left(13);
        preview.extend_from_slice(&value.to_be_bytes());
    }
    named(11, "PreviewImageData", &preview, &mut metadata);
    compound("Metadata", metadata, &mut output);

    let mut regions = Vec::new();
    compound("main", region_children(), &mut regions);
    compound("Regions", regions, &mut output);
    output.push(0);
    output
}

fn parse(bytes: &[u8]) -> blockscope_scene::Scene {
    LitematicFile::parse_bytes(
        black_box(bytes),
        black_box(&DecodeLimits::default()),
        black_box(&LitematicLimits::default()),
    )
    .unwrap()
    .into_scene()
    .unwrap()
}

fn verify(scene: &blockscope_scene::Scene) {
    assert_eq!(scene.statistics.volume, VOLUME as u64);
    assert_eq!(scene.statistics.blocks.len(), PALETTE_LEN as usize);
    assert_eq!(scene.regions.len(), 1);
    assert_eq!(scene.regions[0].states.get(VOLUME as u64 - 1), {
        let index = VOLUME as u32 - 1;
        (index.wrapping_mul(37) ^ (index >> 7)) % PALETTE_LEN
    });
    black_box(scene.scene_hash());
}

fn verify_with_hash(scene: &blockscope_scene::Scene, expected: &str) {
    verify(scene);
    assert_eq!(scene.scene_hash().to_hex(), expected);
}

#[test]
#[ignore = "explicit parser benchmark"]
fn parser_bench_end_to_end() {
    let bytes = fixture();
    let baseline = parse(&bytes);
    verify(&baseline);
    let expected_hash = baseline.scene_hash().to_hex();
    println!(
        "INPUT,bytes={},volume={},bits={},palette={},preview_ints={}",
        bytes.len(),
        VOLUME,
        BITS,
        PALETTE_LEN,
        PREVIEW_LEN
    );
    for _ in 0..3 {
        verify_with_hash(&parse(&bytes), &expected_hash);
    }

    let mut times = Vec::with_capacity(SAMPLES);
    for sample in 0..SAMPLES {
        let started = Instant::now();
        let scene = parse(&bytes);
        let elapsed = started.elapsed();
        black_box(&scene);
        verify_with_hash(&scene, &expected_hash);
        let millis = elapsed.as_secs_f64() * 1000.0;
        println!("E2E_SAMPLE,{sample},{millis:.6}");
        times.push(millis);
    }
    print_summary("end_to_end_auto", &mut times);
}

fn print_summary(label: &str, values: &mut [f64]) {
    values.sort_by(f64::total_cmp);
    println!(
        "{label}: median_ms={:.6} range_ms={:.6}-{:.6} samples={}",
        values[values.len() / 2],
        values[0],
        values[values.len() - 1],
        values.len()
    );
}
