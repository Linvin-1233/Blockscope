use super::*;

const WORD_COUNT: usize = 1 << 20;
const INT_COUNT: usize = 1 << 21;

fn long_payload() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(4 + WORD_COUNT * 8);
    bytes.extend_from_slice(&(WORD_COUNT as i32).to_be_bytes());
    for index in 0..WORD_COUNT {
        let value = (index as i64).wrapping_mul(0x517c_c1b7_2722_0a95);
        bytes.extend_from_slice(&value.to_be_bytes());
    }
    bytes
}

fn int_payload() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(4 + INT_COUNT * 4);
    bytes.extend_from_slice(&(INT_COUNT as i32).to_be_bytes());
    for index in 0..INT_COUNT {
        let value = (index as i32).wrapping_mul(1_103_515_245).rotate_left(13);
        bytes.extend_from_slice(&value.to_be_bytes());
    }
    bytes
}

fn decode_longs(bytes: &[u8]) -> Vec<i64> {
    let limits = DecodeLimits::default();
    let mut decoder = Decoder::new(bytes, &limits);
    let NbtValue::LongArray(values) = decoder.read_long_array().unwrap() else {
        unreachable!()
    };
    assert_eq!(values.len(), WORD_COUNT);
    values
}

fn decode_ints(bytes: &[u8]) -> Vec<i32> {
    let limits = DecodeLimits::default();
    let mut decoder = Decoder::new(bytes, &limits);
    let NbtValue::IntArray(values) = decoder.read_int_array().unwrap() else {
        unreachable!()
    };
    assert_eq!(values.len(), INT_COUNT);
    values
}

#[test]
#[ignore = "explicit parser benchmark"]
fn parser_bench_array_decode() {
    let longs = long_payload();
    let ints = int_payload();
    let long_expected: Vec<i64> = (0..WORD_COUNT)
        .map(|index| (index as i64).wrapping_mul(0x517c_c1b7_2722_0a95))
        .collect();
    let int_expected: Vec<i32> = (0..INT_COUNT)
        .map(|index| (index as i32).wrapping_mul(1_103_515_245).rotate_left(13))
        .collect();
    assert_eq!(decode_longs(&longs), long_expected);
    assert_eq!(decode_ints(&ints), int_expected);

    for _ in 0..3 {
        decode_longs(&longs);
        decode_ints(&ints);
    }

    let mut long_times = Vec::with_capacity(crate::bench::SAMPLES);
    let mut int_times = Vec::with_capacity(crate::bench::SAMPLES);
    for _ in 0..crate::bench::SAMPLES {
        let (values, elapsed) = crate::bench::measure(|| decode_longs(&longs));
        assert_eq!(values, long_expected);
        long_times.push(elapsed.as_secs_f64() * 1000.0);

        let (values, elapsed) = crate::bench::measure(|| decode_ints(&ints));
        assert_eq!(values, int_expected);
        int_times.push(elapsed.as_secs_f64() * 1000.0);
    }
    crate::bench::print_summary("scalar_long_array", &mut long_times);
    crate::bench::print_summary("scalar_int_array", &mut int_times);
}
