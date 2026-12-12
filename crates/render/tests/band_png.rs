use blockscope_render::{
    RenderOptions, RenderOutput,
    band::{BandLayout, png_rows},
    write_png,
};
use std::io::{self, Cursor, Seek, SeekFrom, Write};

#[test]
fn files_match_reference_including_idat_and_crc() {
    let opt = RenderOptions {
        width: 257,
        height: 131,
        ..Default::default()
    };
    let mut data = vec![0; 257 * 131 * 4];
    let mut seed = 0x42f31984u32;
    for kind in 0..5 {
        for (i, b) in data.iter_mut().enumerate() {
            *b = match kind {
                0 => 0,
                1 => 255,
                2 => (i % 1028) as u8,
                3 => {
                    if i % 5 == 0 {
                        128
                    } else {
                        0
                    }
                }
                _ => {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    seed as u8
                }
            };
        }
        let mut expected = vec![];
        write_png(
            &RenderOutput {
                width: 257,
                height: 131,
                rgba: data.clone(),
                statistics: Default::default(),
            },
            &mut expected,
        )
        .unwrap();
        if kind == 4 {
            assert!(expected.len() > 4096);
        }
        for height in [1, 7, 64, 131] {
            let layout = BandLayout::new(&opt, height).unwrap();
            let mut out = Cursor::new(Vec::new());
            let mut sink = png_rows(&mut out, layout).unwrap();
            for r in layout.bands() {
                sink.push(
                    r.start,
                    r.end - r.start,
                    &data[r.start as usize * 1028..r.end as usize * 1028],
                )
                .unwrap();
            }
            sink.finish().unwrap();
            let encoded = out.into_inner();
            assert!(
                encoded == expected,
                "mismatch case {kind}, band {height}, first diff {:?}",
                encoded.iter().zip(&expected).position(|(a, b)| a != b)
            );
            let mut reader = png::Decoder::new(Cursor::new(encoded)).read_info().unwrap();
            let mut decoded = vec![0; data.len()];
            reader.next_frame(&mut decoded).unwrap();
            assert_eq!(data, decoded);
        }
    }
}
#[derive(Default)]
struct Fault {
    bytes: Cursor<Vec<u8>>,
    fail: &'static str,
}
impl Write for Fault {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.fail == "write" && self.bytes.position() >= 41 {
            return Err(io::Error::other("disk full"));
        }
        self.bytes.write(&buf[..buf.len().min(5)])
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.fail == "flush" {
            Err(io::Error::other("flush failure"))
        } else {
            Ok(())
        }
    }
}
impl Seek for Fault {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        if self.fail == "seek" && matches!(pos, SeekFrom::Start(33)) {
            return Err(io::Error::other("seek failure"));
        }
        self.bytes.seek(pos)
    }
}
#[test]
fn output_never_reports_success_after_write_seek_or_flush_failure() {
    let opts = RenderOptions {
        width: 36,
        height: 36,
        ..Default::default()
    };
    for fail in ["write", "seek", "flush"] {
        let mut file = Fault {
            fail,
            ..Default::default()
        };
        let layout = BandLayout::new(&opts, 36).unwrap();
        let result = png_rows(&mut file, layout).and_then(|mut sink| {
            sink.push(0, 36, &vec![0; 36 * 36 * 4])?;
            sink.finish()
        });
        assert!(result.is_err(), "{fail}");
    }
}
