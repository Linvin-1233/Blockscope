use blockscope_render::{
    RenderError, RenderOptions,
    band::{BandLayout, Rows},
};

fn options(s: u32) -> RenderOptions {
    RenderOptions {
        width: 37,
        height: 131,
        supersample: s,
        ..Default::default()
    }
}

#[test]
fn bands_cover_exactly_once() {
    for s in 1..=4 {
        for b in [1, 7, 64, 131] {
            let layout = BandLayout::new(&options(s), b).unwrap();
            let mut samples = Vec::new();
            let mut bytes = Vec::new();
            let mut sink = Rows::new(layout, |data: &[u8]| {
                bytes.extend_from_slice(data);
                Ok(())
            });
            for range in layout.bands() {
                samples.extend(layout.samples(range.clone()));
                let rgba: Vec<_> = range
                    .clone()
                    .flat_map(|i| std::iter::repeat_n(i as u8, 37 * 4))
                    .collect();
                sink.push(range.start, range.end - range.start, &rgba)
                    .unwrap();
            }
            sink.finish().unwrap();
            assert_eq!(samples, (0..131 * s).collect::<Vec<_>>());
            assert_eq!(
                bytes
                    .as_chunks::<148>()
                    .0
                    .iter()
                    .map(|r| r[0])
                    .collect::<Vec<_>>(),
                (0..131).collect::<Vec<u8>>()
            );
        }
    }
}

#[test]
fn invalid_or_failed_rows_poison_the_delivery() {
    for b in [0, 132, u32::MAX] {
        assert!(BandLayout::new(&options(1), b).is_err());
    }
    assert!(BandLayout::new(&options(u32::MAX), 1).is_err());
    let layout = BandLayout::new(&options(1), 7).unwrap();
    for (y, n, len) in [
        (0, 0, 0),
        (1, 1, 148),
        (0, 8, 1184),
        (0, 1, 147),
        (u32::MAX, 2, 296),
    ] {
        let mut sink = Rows::new(layout, |_: &[u8]| Ok(()));
        assert!(sink.push(y, n, &vec![0; len]).is_err());
        assert!(sink.push(0, 1, &[0; 148]).is_err());
        assert!(sink.finish().is_err());
    }
    let mut sink = Rows::new(layout, |_: &[u8]| Ok(()));
    sink.push(0, 1, &[0; 148]).unwrap();
    assert!(sink.push(0, 1, &[0; 148]).is_err());
    assert!(Rows::new(layout, |_: &[u8]| Ok(())).finish().is_err());
    let mut calls = 0;
    let mut sink = Rows::new(layout, |_: &[u8]| {
        calls += 1;
        Err(RenderError::png("fault"))
    });
    assert!(sink.push(0, 1, &[0; 148]).is_err());
    assert!(sink.push(0, 1, &[0; 148]).is_err());
    assert!(sink.finish().is_err());
    assert_eq!(calls, 1);
}
