use super::*;

#[test]
fn splitting_any_word_or_string_preserves_the_value_and_offset() {
    let mut root = vec![10, 0, 0, 12, 0, 1, b'x', 0, 0, 0, 3];
    for word in [i64::MIN, 0x1020_3040_5060_7080, -1] {
        root.extend(word.to_be_bytes());
    }
    root.extend([8, 0, 1, b's', 0, 3, b'a', b'b', b'c', 0]);
    let limits = DecodeLimits::default();
    let expected = decode(&root, &limits).unwrap();
    for split in 1..root.len() {
        let input = Input {
            current: Cow::Borrowed(&root[..split]),
            rest: vec![root[split..].to_vec()].into_iter(),
            base: 0,
            total: root.len(),
            bridge: Vec::new(),
        };
        let mut decoder = Decoder::with_input(input, &limits);
        assert_eq!(decoder.read_root().unwrap(), expected, "split at {split}");
        assert_eq!(decoder.pos, root.len());
    }
}

#[test]
fn consumed_inflation_chunks_are_released_during_array_conversion() {
    let limits = DecodeLimits::default();
    let size = CHUNK + 13;
    let input = read_limited(std::io::repeat(0).take(size as u64), size, 0).unwrap();
    let mut decoder = Decoder::with_input(input, &limits);
    decoder.skip_bytes(5).unwrap();
    let words = decoder.words((size - 5) / 8, i64::from_be_bytes);
    assert_eq!(words.len(), CHUNK / 8 + 1);
    assert_eq!(decoder.remaining(), 0);
    assert!(decoder.data.current.len() < CHUNK);
}
