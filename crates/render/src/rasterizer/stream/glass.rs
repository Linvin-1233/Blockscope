use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_stream_translucent(
    tiles: &[Mutex<StreamTile>],
    triangles: &[Triangle],
    bins: &BinSet,
    touched: &[usize],
    options: &RenderOptions,
    workers: &Workers,
    textures: Option<&TextureSet>,
    camera: &Camera,
) {
    let strips = if BARE_WASM {
        1
    } else {
        worker_count(options.threads, tiles.len()).div_ceil(touched.len().max(1))
    };
    workers.for_each(touched, |&tile_index| {
        let mut tile = tiles[tile_index]
            .lock()
            .expect("stream tile mutex poisoned");
        let ids = bins.get(tile.job.index);
        let indices = || ids.iter().map(|&index| index as usize);
        let mut buffer = glass_buffer(&mut tile, options, textures, camera);
        // A narrow projection can concentrate the entire stack in one tile.
        // Share its ordered candidate list across disjoint rows.
        let count = strips.min(ids.len());
        if count > 1 && ids.iter().all(|&i| !triangles[i as usize].large) {
            let mut visible: Vec<_> = indices().map(|i| (i, &triangles[i])).collect();
            TileBuffer::sort_glass(&mut visible);
            // Only divide rows intersecting projected triangles. Keep
            // the same conservative scan bounds as the rasterizer.
            let mut lo = buffer.height;
            let mut hi = 0;
            for (_, t) in &visible {
                let points @ [a, b, c] = t.cpu_geometry(camera).0;
                let [_, top, _, bottom] = crate::rasterizer::geometry::sample_bounds(
                    &points,
                    crate::rasterizer::geometry::edge(a, b, c),
                );
                lo = lo.min((top.max(0) as u32).saturating_sub(buffer.y0));
                hi = hi.max(
                    (bottom.saturating_add(1).max(0) as u32)
                        .saturating_sub(buffer.y0)
                        .min(buffer.height),
                );
            }
            if lo < hi {
                let range = (lo * buffer.width) as usize..(hi * buffer.width) as usize;
                buffer.y0 += lo;
                buffer.height = hi - lo;
                buffer.colors = &mut buffer.colors[range.clone()];
                buffer.depths = &mut buffer.depths[range];
                balance::split_rows(buffer, workers, count, |strip| {
                    strip.draw_sorted_glass(&visible)
                });
            }
        } else {
            draw_candidates(&mut buffer, triangles, indices());
        }
    });
}

pub(super) fn render_translucent_bucket(
    tiles: &[Mutex<StreamTile>],
    first_tile: usize,
    bucket: &SpillBucket,
    options: &RenderOptions,
    workers: &Workers,
    textures: Option<&TextureSet>,
    camera: &Camera,
) {
    workers.for_each(&bucket.tiles, |(index, triangles)| {
        if !(first_tile..first_tile + tiles.len()).contains(index) {
            return;
        }
        let mut tile = tiles[*index - first_tile]
            .lock()
            .expect("stream tile mutex poisoned");
        render_translucent_tile(
            &mut tile,
            triangles,
            0..triangles.len(),
            options,
            textures,
            camera,
        );
    });
}

pub(super) fn render_translucent_tile(
    tile: &mut StreamTile,
    triangles: &[Triangle],
    indices: impl ExactSizeIterator<Item = usize>,
    options: &RenderOptions,
    textures: Option<&TextureSet>,
    camera: &Camera,
) {
    draw_candidates(
        &mut glass_buffer(tile, options, textures, camera),
        triangles,
        indices,
    );
}

fn glass_buffer<'a>(
    tile: &'a mut StreamTile,
    options: &RenderOptions,
    textures: Option<&'a TextureSet>,
    camera: &'a Camera,
) -> TileBuffer<'a> {
    tile.allocate();
    TileBuffer {
        camera,
        x0: tile.job.x0,
        y0: tile.job.y0,
        width: tile.job.width,
        height: tile.job.height,
        colors: &mut tile.colors,
        depths: &mut tile.depths,
        counters: &mut tile.counters,
        textures,
        filter: options.texture_filter,
    }
}

fn draw_candidates(
    buffer: &mut TileBuffer<'_>,
    triangles: &[Triangle],
    indices: impl ExactSizeIterator<Item = usize>,
) {
    let has_depth = buffer.counters.pixels_written != 0;
    // Both the in-memory bins and the spill lists are in submission order.
    // Test in that contiguous order and only sort potentially visible records.
    let mut visible = Vec::with_capacity(indices.len());
    for index in indices {
        let triangle = &triangles[index];
        if !has_depth || !buffer.reject_translucent(triangle) {
            visible.push((index, triangle));
        }
    }
    buffer.draw_glass(&mut visible);
}
