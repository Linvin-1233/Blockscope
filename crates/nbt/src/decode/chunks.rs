use super::*;

#[test]
fn complete_gzip_array_over_inflation_limit_reports_limit() {
    use std::io::Write;
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(&[12, 0, 0]).unwrap();
    gzip.write_all(&((CHUNK / 8) as i32).to_be_bytes()).unwrap();
    gzip.write_all(&vec![0; CHUNK]).unwrap();
    let limits = DecodeLimits {
        max_decompressed_bytes: CHUNK,
        ..Default::default()
    };
    assert_eq!(
        decode(&gzip.finish().unwrap(), &limits).unwrap_err().code,
        NbtErrorCode::LimitExceeded
    );
}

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
            reader: Some(Box::new(&root[split..])),
            base: 0,
            limit: root.len(),
        };
        let mut decoder = Decoder::with_input(input, &limits);
        let actual = decoder.read_root(()).unwrap();
        assert_eq!(actual, expected, "split at {split}");
        assert_eq!(decoder.pos, root.len());
        let NbtValue::Compound(compound) = actual.value else {
            unreachable!()
        };
        let Some(NbtValue::LongArray(words)) = compound.get("x") else {
            unreachable!()
        };
        assert_eq!(words.capacity(), words.len(), "split at {split}");
    }
}

#[test]
fn consumed_inflation_chunks_are_released_during_array_conversion() {
    let limits = DecodeLimits::default();
    let size = CHUNK + 13;
    let input = Input::stream(std::io::repeat(0).take(size as u64), size).unwrap();
    let mut decoder = Decoder::with_input(input, &limits);
    decoder.skip_bytes(5).unwrap();
    let words = decoder.words((size - 5) / 8, i64::from_be_bytes).unwrap();
    assert_eq!(words.len(), CHUNK / 8 + 1);
    assert_eq!(decoder.remaining(), 0);
    assert!(decoder.data.current.len() < CHUNK);
}
