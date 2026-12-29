use super::{Mutex, StreamTile, TileJob, Workers, downsample, to_u8};

pub(super) fn assemble(
    tiles: &mut [Mutex<StreamTile>],
    width: u32,
    height: u32,
    tile_size: u32,
    factor: u32,
    workers: &Workers,
) -> Vec<u8> {
    // tile_jobs is row-major. Each worker owns a disjoint strip of the final buffer.
    let columns = width.div_ceil(tile_size) as usize;
    let stride = (width / factor) as usize * 4;
    let mut output = vec![0; stride * (height / factor) as usize];
    let strip_bytes = stride.saturating_mul((tile_size / factor) as usize);
    let rows = tiles
        .chunks_mut(columns)
        .zip(output.chunks_mut(strip_bytes));
    workers.map(rows.collect(), |_, (tiles, strip)| {
        let mut samples = Vec::new();
        for tile in tiles {
            let tile = tile.get_mut().expect("stream tile mutex poisoned");
            if tile.colors.is_empty() {
                continue;
            }
            let mut job = TileJob { y0: 0, ..tile.job };
            if factor == 1 {
                copy_tile(&job, &tile.colors, strip, width);
                continue;
            }
            let offset = (job.x0 / factor) as usize * 4;
            job.x0 = 0;
            samples.resize(tile.colors.len() * 4, 0);
            copy_tile(&job, &tile.colors, &mut samples, job.width);
            let w = job.width / factor;
            let h = job.height / factor;
            let pixels = downsample(&samples, job.width, job.height, w, h, factor, 1);
            for (row, src) in strip
                .chunks_exact_mut(stride)
                .zip(pixels.chunks_exact(w as usize * 4))
            {
                row[offset..offset + src.len()].copy_from_slice(src);
            }
        }
    });
    output
}

pub(super) fn copy_tile(job: &TileJob, colors: &[[f32; 4]], output: &mut [u8], width: u32) {
    for (row, source) in colors.chunks_exact(job.width as usize).enumerate() {
        let offset = ((job.y0 as usize + row) * width as usize + job.x0 as usize) * 4;
        for (dest, color) in output[offset..]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(source)
        {
            let alpha = to_u8(color[3]);
            if alpha == 0 {
                dest.fill(0);
            } else {
                dest.copy_from_slice(&[to_u8(color[0]), to_u8(color[1]), to_u8(color[2]), alpha]);
            }
        }
    }
}
