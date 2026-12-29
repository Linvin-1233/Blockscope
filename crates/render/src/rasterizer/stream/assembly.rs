use super::{Mutex, StreamTile, TileJob, Workers, to_u8};

pub(super) fn copy_rows(
    tiles: &mut [Mutex<StreamTile>],
    output: &mut [u8],
    width: u32,
    tile_size: u32,
    workers: &Workers,
) {
    // tile_jobs is row-major. Each worker owns a disjoint strip of the final buffer.
    let columns = width.div_ceil(tile_size) as usize;
    let strip_bytes = (width as usize * 4).saturating_mul(tile_size as usize);
    let rows = tiles
        .chunks_mut(columns)
        .zip(output.chunks_mut(strip_bytes));
    workers.map(rows.collect(), |_, (tiles, strip)| {
        for tile in tiles {
            let tile = tile.get_mut().expect("stream tile mutex poisoned");
            let job = TileJob { y0: 0, ..tile.job };
            copy_tile(&job, &tile.colors, strip, width);
        }
    });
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
