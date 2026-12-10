use std::hint::black_box;
use std::time::Instant;

use super::PackedIndices;

const VOLUME: u64 = 16 * 1024 * 1024;
const BITS: u8 = 9;
const PALETTE_LEN: u32 = 257;
const SAMPLES: usize = 15;

fn packed() -> PackedIndices {
    let values: Vec<u32> = (0..VOLUME)
        .map(|index| ((index as u32).wrapping_mul(37) ^ (index as u32 >> 7)) % PALETTE_LEN)
        .collect();
    PackedIndices::from_values(BITS, &values).unwrap()
}

fn first_invalid(states: &PackedIndices) -> Option<usize> {
    states.iter().position(|value| value >= PALETTE_LEN)
}

#[test]
#[ignore = "explicit parser benchmark"]
fn parser_bench_indices() {
    let states = packed();
    assert_eq!(first_invalid(&states), None);
    for _ in 0..3 {
        assert_eq!(first_invalid(black_box(&states)), None);
    }

    let mut times = Vec::with_capacity(SAMPLES);
    for sample in 0..SAMPLES {
        let started = Instant::now();
        let invalid = first_invalid(black_box(&states));
        let elapsed = started.elapsed();
        black_box(invalid);
        assert_eq!(invalid, None);
        let millis = elapsed.as_secs_f64() * 1000.0;
        println!("INDEX_SAMPLE,{sample},{millis:.6}");
        times.push(millis);
    }
    crate::bench::print_summary("scalar_index_validation", &mut times);
}
