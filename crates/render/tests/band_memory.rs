//! One test in its own process, following the parser's allocation-peak test.
use blockscope_render::{
    RenderOptions,
    band::{BandLayout, png_rows},
};
#[path = "support/allocation.rs"]
mod allocation;
use allocation::measure;

#[test]
fn compressed_output_and_queue_do_not_grow_with_image_height() {
    let mut seed = 0x42f31984u32;
    let data: Vec<u8> = (0..1024 * 64 * 4)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        })
        .collect();
    let mut initial = None;
    for height in [257, 1024, 2048] {
        let opts = RenderOptions {
            width: 1024,
            height,
            supersample: 2,
            ..Default::default()
        };
        let layout = BandLayout::new(&opts, 64).unwrap();
        let mut file = tempfile::tempfile().unwrap();
        let (_, peak) = measure(|| {
            let mut rows = png_rows(&mut file, layout).unwrap();
            for band in layout.bands() {
                rows.push(
                    band.start,
                    band.end - band.start,
                    &data[..band.len() * 4096],
                )
                .unwrap();
            }
            rows.finish().unwrap();
        });
        let first = *initial.get_or_insert(peak);
        println!(
            "H={height} encoder peak={peak} file={}",
            file.metadata().unwrap().len()
        );
        assert!(
            peak <= first + 4096,
            "additional rows retained in the encoder"
        );
        assert!(peak < 1024 * 1024, "unexpected full-frame scratch space");
    }
}
