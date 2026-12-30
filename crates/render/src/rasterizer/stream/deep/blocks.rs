//! Ordinary triangles have one draw order across a whole tile. Visit each
//! triangle once, retiring samples as their final bytes become certain.
use super::*;
use crate::rasterizer::bin::BinSet;

pub(super) fn render(
    tiles: &[Mutex<StreamTile>],
    faces: &[Face<'_>],
    workers: &Workers,
    camera: &Camera,
    size: u32,
) -> bool {
    if size > 64 || faces.iter().any(|f| f.large) {
        return false;
    }
    let first = tiles[0].lock().unwrap().job;
    let last = tiles.last().unwrap().lock().unwrap().job;
    let rows = first.y0 / size..last.y0 / size + 1;
    let mut bins = BinSet::window(last.x0 + last.width, last.y0 + last.height, size, rows);
    let mut references = 0;
    for (i, face) in faces.iter().enumerate() {
        references += bins.push_bounds(bounds(&face.points), i as u32);
        // Very broad faces are better served by the shared tree.
        if references > 32 << 20 {
            return false;
        }
    }
    workers.for_each(tiles, |tile| {
        let mut tile = tile.lock().expect("stream tile mutex poisoned");
        let ids = bins.get(tile.job.index);
        if !ids.is_empty() {
            draw(&mut tile, faces, ids, camera);
        }
    });
    true
}

fn draw(tile: &mut StreamTile, faces: &[Face<'_>], ids: &[u32], camera: &Camera) {
    let job = tile.job;
    let width = job.width as usize;
    let n = width * job.height as usize;
    let mut order = ids.to_vec();
    order.sort_unstable_by(|&a, &b| {
        faces[a as usize]
            .depth_key
            .total_cmp(&faces[b as usize].depth_key)
            .then_with(|| b.cmp(&a))
    });
    if tile.colors.is_empty() {
        tile.colors.resize(n, [0.; 4]);
    }
    let mut open = [u64::MAX >> (64 - width); 64];
    let mut remaining = n;
    let mut lengths = vec![0u8; n];
    const LIMIT: usize = 2 * PREFIX;
    let mut stacks = vec![[[0.; 4]; LIMIT]; n];
    let mut count = 0;
    for &id in &order {
        if remaining == 0 {
            break;
        }
        let face = &faces[id as usize];
        let [x0, y0, x1, y1] = face.rect;
        let left = (x0 - job.x0 as i32).max(0);
        let right = (x1 - job.x0 as i32 + 1).min(job.width as i32);
        if left >= right {
            continue;
        }
        let mask = (u64::MAX << left) & (u64::MAX >> (64 - right));
        for y in y0.max(job.y0 as i32)..=y1.min((job.y0 + job.height - 1) as i32) {
            let row = y as usize - job.y0 as usize;
            let mut bits = mask & open[row];
            while bits != 0 {
                let x = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let i = row * width + x;
                let p = [(job.x0 as usize + x) as f64 + 0.5, y as f64 + 0.5, 0.];
                let opaque = tile.depths.get(i).copied().unwrap_or(f64::INFINITY);
                let Some((_, src)) = face.sample::<true>(p, camera, opaque) else {
                    continue;
                };
                count += 1;
                let stack = &mut stacks[i];
                stack[lengths[i] as usize] = src;
                lengths[i] += 1;
                let len = lengths[i] as usize;
                if len != PREFIX && len != LIMIT {
                    continue;
                }
                if valid_destination(tile.colors[i])
                    && let Some(result) = certified(&stack[..len])
                {
                    tile.colors[i] = result;
                } else if len == LIMIT {
                    // A byte boundary survived both prefixes. Replay only
                    // this sample, with the original destination and ties.
                    for &j in order.iter().rev() {
                        if let Some((_, src)) = faces[j as usize].sample::<true>(p, camera, opaque)
                        {
                            blend(&mut tile.colors[i], src);
                        }
                    }
                } else {
                    continue;
                }
                open[row] &= !(1 << x);
                remaining -= 1;
                lengths[i] = 0;
            }
        }
    }
    for ((dst, stack), len) in tile.colors.iter_mut().zip(&stacks).zip(lengths) {
        for &src in stack[..len as usize].iter().rev() {
            blend(dst, src);
        }
    }
    tile.counters.pixels_tested += count;
    tile.counters.pixels_written += count;
    if tile.counters.samples_enabled {
        tile.counters.samples[2].tested += count;
        tile.counters.samples[2].written += count;
    }
}

#[test]
fn block_prefix_keeps_submission_ties_and_replays_ambiguous_samples() {
    use crate::Background;
    use crate::rasterizer::bin::TileJob;
    let options = RenderOptions {
        width: 64,
        height: 64,
        padding: 0.,
        supersample: 1,
        ..Default::default()
    };
    let camera = Camera::new(
        &blockscope_scene::Bounds {
            min: [0; 3],
            max_exclusive: [1; 3],
        },
        &options,
    )
    .unwrap();
    let mut set = TextureSet::new();
    let texture = set.insert_rgba(1, 1, vec![255, 255, 255, 64]).unwrap();
    let mut t = Triangle::for_test(1.);
    t.texture = texture;
    t.points = [[0., 0., 0.], [64., 0., 0.], [0., 64., 0.]];
    let mut triangles = vec![t; 80];
    for (i, t) in triangles.iter_mut().enumerate() {
        // Half gray stays on a byte boundary; only the left half receives
        // the nearer interleaved green/blue submissions.
        t.shade = 0.5;
        if i >= 56 {
            t.points[1][0] = 32.;
            t.color = if i % 2 == 0 {
                [0, 255, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
        }
    }
    let job = TileJob {
        index: 0,
        x0: 0,
        y0: 0,
        width: 64,
        height: 64,
    };
    let mut reference = StreamTile::new(job, Background::Transparent);
    super::super::render_translucent_tile(
        &mut reference,
        &triangles,
        0..triangles.len(),
        &options,
        Some(&set),
        &camera,
    );
    let tile = Mutex::new(StreamTile::new(job, Background::Transparent));
    assert!(resolve(
        std::slice::from_ref(&tile),
        &triangles,
        &Workers::new(1),
        &set,
        &camera,
        64
    ));
    let actual = tile.into_inner().unwrap();
    assert!(actual.counters.pixels_written < reference.counters.pixels_written);
    for (a, b) in actual.colors.iter().zip(reference.colors) {
        assert_eq!(a.map(to_u8), b.map(to_u8));
    }
}
