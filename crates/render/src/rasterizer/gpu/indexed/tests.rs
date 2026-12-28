use super::*;

fn rotated() -> GpuQuad {
    GpuQuad {
        positions: [
            [-0., 0.125, 1.],
            [0., 0.25, 1.],
            [1.875, -0.75, -9.5],
            [f32::from_bits(0x3f800001), 0.25, 1.],
        ],
        uvs: [[i16::MIN, i16::MAX], [-1, 0], [512, -4096], [4096, 32767]],
        page_offset: [-16., 256., 29_000_000.],
        color: [0, 97, 254, 255],
        ao: [3, 0, 1, 2],
        shade: 0.85,
        texture: u16::MAX,
        flags: 0xef,
        _pad: 0,
    }
}

#[test]
fn signed_uvs_and_float_bits_survive_indexed_vertex_fetch() {
    let q = rotated();
    let mut second = q;
    second.positions[0][0] = 0.;
    second.texture = 17;
    let mut records = Fallback::Full(vec![q, second]);
    let mut encoder = Encoder::default();
    encoder.encode(&mut records, false);
    let Fallback::Indexed(packed, 0) = &records else {
        panic!("expected indexed layer")
    };
    for (record, expected) in packed.iter().zip([q, second]) {
        let row = |index: u16| encoder.rows[index as usize];
        assert_eq!(
            row(record.origin)[..3],
            expected.page_offset.map(f32::to_bits)
        );
        for i in 0..4 {
            for axis in 0..3 {
                assert_eq!(
                    row(record.xyz_uv[axis])[i],
                    expected.positions[i][axis].to_bits()
                );
            }
            let uv = row(record.xyz_uv[3])[i];
            assert_eq!([uv as i16, (uv >> 16) as i16], expected.uvs[i]);
            assert_eq!((record.ao >> (2 * i)) & 3, expected.ao[i]);
        }
        assert_eq!(record.flags, expected.flags);
        assert_eq!(record.texture, expected.texture);
        assert_eq!(record.color, expected.color);
        assert_eq!(record.shade.to_bits(), expected.shade.to_bits());
    }
    let mut decoded = Vec::new();
    records.visit_positions(&encoder.rows, |points| {
        decoded.push(points.map(|p| p.map(f32::to_bits)))
    });
    assert_eq!(
        decoded,
        [q, second].map(|r| r.positions.map(|p| p.map(f32::to_bits)))
    );
}

#[test]
fn a_layer_crossing_the_row_limit_keeps_earlier_pages_and_restarts_in_one_bank() {
    let q = rotated();
    let mut first = Fallback::Full(vec![q]);
    let mut encoder = Encoder::default();
    encoder.encode(&mut first, true);
    let mut other = q;
    other.page_offset[0] = 32.;
    let mut next = other;
    next.positions[1][0] = 37.;
    encoder.rows.resize(ROWS - 1, [0; 4]);
    let mut more = Fallback::Full(vec![other, next]);
    encoder.encode(&mut more, true);
    let Fallback::Indexed(packed, 1) = &more else {
        panic!("a second bank should prevent full-record uploads");
    };
    for (record, expected) in packed.iter().zip([other, next]) {
        let row = |index: u16| encoder.rows[ROWS + index as usize];
        assert_eq!(
            row(record.origin)[..3],
            expected.page_offset.map(f32::to_bits)
        );
        for (corner, [u, v]) in expected.uvs.iter().enumerate() {
            let pair = row(record.xyz_uv[3])[corner];
            assert_eq!([pair as i16, (pair >> 16) as i16], [*u, *v]);
        }
    }
    let mut decoded = Vec::new();
    for layer in [&first, &more] {
        layer.visit_positions(&encoder.rows, |points| {
            decoded.push(points.map(|p| p.map(f32::to_bits)))
        });
    }
    assert_eq!(
        decoded,
        [q, other, next].map(|r| r.positions.map(|p| p.map(f32::to_bits)))
    );

    // The last bank must never wrap onto a live row in either bank.
    encoder.rows.resize(2 * ROWS, [0; 4]);
    let mut last = next;
    last.positions[3][2] = 99.;
    let mut exhausted = Fallback::Full(vec![other, last]);
    encoder.encode(&mut exhausted, true);
    assert_eq!(
        exhausted.data(),
        bytemuck::cast_slice::<_, u8>(&[other, last])
    );
}

#[test]
fn capacity_or_ao_overflow_never_submits_a_partial_layer() {
    let q = rotated();
    for overflow in [true, false] {
        let mut encoder = Encoder::default();
        let mut second = q;
        if overflow {
            // Exactly enough distinct rows for the first quad, not the next.
            encoder.rows.resize(ROWS - 5, [0; 4]);
            second.positions[2][0] = 37.;
        } else {
            second.ao[3] = 4;
        }
        let original = [q, second];
        let mut records = Fallback::Full(original.to_vec());
        encoder.encode(&mut records, false);
        assert!(matches!(records, Fallback::Full(_)));
        assert_eq!(records.data(), bytemuck::cast_slice::<_, u8>(&original));
    }
}
