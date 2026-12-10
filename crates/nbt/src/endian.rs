pub(crate) fn read_i32s(bytes: &[u8]) -> Vec<i32> {
    debug_assert_eq!(bytes.len() % 4, 0);
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|word| i32::from_be_bytes(*word))
        .collect()
}

pub(crate) fn read_i64s(bytes: &[u8]) -> Vec<i64> {
    debug_assert_eq!(bytes.len() % 8, 0);
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|word| i64::from_be_bytes(*word))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_arrays_decode_big_endian_boundaries_and_extremes() {
        let int_values = [0, 1, -1, i32::MIN, i32::MAX, 0x0102_0304, -0x0102_0304, 42];
        let int_bytes: Vec<u8> = int_values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect();
        assert_eq!(read_i32s(&int_bytes), int_values);

        let long_values = [
            0,
            1,
            -1,
            i64::MIN,
            i64::MAX,
            0x0102_0304_0506_0708,
            -0x0102_0304_0506_0708,
            42,
        ];
        let long_bytes: Vec<u8> = long_values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect();
        assert_eq!(read_i64s(&long_bytes), long_values);
    }
}
