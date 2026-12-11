mod store;
use super::*;
use crate::band::BandLayout;
use std::ops::Range;

fn active_tiles(options: &RenderOptions, size: u32, window: Range<u32>) -> Vec<Mutex<StreamTile>> {
    let width = options.internal_width();
    let cols = width.div_ceil(size);
    let mut tiles = Vec::new();
    for ty in window.start / size..window.end.div_ceil(size) {
        let y0 = window.start.max(ty * size);
        let height = window.end.min((ty + 1) * size) - y0;
        for tx in 0..cols {
            let x0 = tx * size;
            let job = TileJob {
                index: (ty * cols + tx) as usize,
                x0,
                y0,
                width: (width - x0).min(size),
                height,
            };
            tiles.push(Mutex::new(StreamTile::new(job, options.background)));
        }
    }
    tiles
}

fn resolve_tiles(
    tiles: Vec<Mutex<StreamTile>>,
    options: &RenderOptions,
    win: Range<u32>,
    stats: &mut RenderStatistics,
) -> (Vec<u8>, usize) {
    let width = options.internal_width();
    let height = win.end - win.start;
    let mut pixels = vec![0; width as usize * height as usize * 4];
    let mut peak = pixels.capacity();
    for tile in tiles {
        let mut tile = tile.into_inner().expect("stream tile mutex poisoned");
        peak += tile.colors.capacity() * size_of::<[f32; 4]>()
            + tile.depths.capacity() * size_of::<f64>();
        stats.pixels_tested += tile.counters.pixels_tested;
        stats.pixels_written += tile.counters.pixels_written;
        tile.job.y0 -= win.start;
        copy_tile(&tile.job, &tile.colors, &mut pixels, width);
    }
    if options.supersample == 1 {
        return (pixels, peak);
    }
    let out = downsample(
        &pixels,
        width,
        height,
        options.width,
        height / options.supersample,
        options.supersample,
        worker_count(options.threads, height as usize),
    );
    let peak = peak.max(pixels.capacity() + out.capacity());
    (out, peak)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clips_tiles_and_quantizes_without_seams() {
        let opts = RenderOptions {
            width: 37,
            height: 41,
            supersample: 2,
            ..Default::default()
        };
        let layout = BandLayout::new(&opts, 7).unwrap();
        let mut stats = RenderStatistics::default();
        for band in layout.bands() {
            let win = layout.samples(band.clone());
            let mut tiles = active_tiles(&opts, 8, win.clone());
            let mut count = 0;
            for tile in &mut tiles {
                let tile = tile.get_mut().unwrap();
                count += tile.colors.len();
                assert!(tile.job.y0 >= win.start && tile.job.y0 + tile.job.height <= win.end);
                tile.colors[0] = [1.0, 0., 0., 1. / 255.];
            }
            assert_eq!(count, 74 * win.len());
            let (bytes, peak) = resolve_tiles(tiles, &opts, win, &mut stats);
            assert_eq!(&bytes[..4], &[255, 0, 0, 0]);
            assert_eq!(bytes.len(), band.len() * 37 * 4);
            assert!(peak <= count * 28 + bytes.len());
        }
    }
}
