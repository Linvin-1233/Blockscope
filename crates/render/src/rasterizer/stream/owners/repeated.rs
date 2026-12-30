//! A translated copy of one model per cell. Rasterize the model once per
//! subpixel phase, then reduce depth at individual samples. A hole in one
//! ray must not keep the whole screen tile open through the entire volume.
use super::*;
use crate::rasterizer::geometry::{bounds, edge};
use blockscope_material::{Texture, TextureFilter};
use blockscope_mesh::{ModelQuad, decode_uv, encode_uv};
use std::sync::atomic::AtomicU16;

const N: usize = 256;
const HALF_BIN: f64 = 0.5 / N as f64;
const CHUNK: usize = 16384;

#[derive(Default, Clone, Copy)]
struct Stamp {
    possible: u64,
    certain: u64,
    uncertain_depth: bool,
}

// Only certify cutouts whose entire open UV rectangle is opaque. Require
// distinct endpoints on both axes of each triangle. Interior weights above
// 0.001 then keep the f32 UV strictly inside, even at a wrapping seam.
fn opaque_uv(texture: &Texture, uv: [[f32; 2]; 3]) -> bool {
    let [w, h] = [texture.width, texture.height];
    if !w.is_power_of_two() || !h.is_power_of_two() {
        return false;
    }
    let uv = uv.map(|p| decode_uv(encode_uv(p)));
    let mut ranges = [0..0, 0..0];
    for (i, extent) in [w, h].into_iter().enumerate() {
        let [a, b, c] = uv.map(|p| p[i]);
        let lo = a.min(b).min(c);
        let hi = a.max(b).max(c);
        if lo < 0. || hi > 1. || hi - lo < 1. / 64. {
            return false;
        }
        ranges[i] = (lo * extent as f32) as usize..(hi * extent as f32).ceil() as usize;
    }
    let [x, mut y] = ranges;
    y.all(|j| {
        x.clone()
            .all(|i| texture.rgba[(j * w as usize + i) * 4 + 3] == 255)
    })
}

fn blocks(
    renderer: &StreamingRenderer<'_>,
    layer: RenderLayer,
    q: &ModelQuad,
    indices: [usize; 3],
) -> bool {
    q.cullface.is_none()
        && (layer == RenderLayer::Opaque
            || (q.tint.a == 255
                && renderer.options.texture_filter == TextureFilter::Nearest
                && renderer
                    .textures
                    .and_then(|set| set.get(q.texture))
                    .is_some_and(|t| opaque_uv(t, indices.map(|i| q.uv[i])))))
}

fn add(table: &mut [Stamp], [a, b, c]: [[f64; 3]; 3], opaque: bool) {
    let area = edge(a, b, c);
    // The page-local f32 addition moves a projected endpoint by < 0.000005
    // pixels. Over this footprint the determinant changes by < 0.0002.
    // Near collapse, test both windings over the full raster scan window
    // and leave any possible hit to replay without using its depth.
    let thin = area.abs() < 0.001;
    let pad = HALF_BIN + if thin { 1.51 } else { 0.00001 };
    let [x0, y0, x1, y1] = bounds(&[a, b, c]);
    let edges = [(a, b), (b, c), (c, a)].map(|(p, q)| {
        let span = (p[0] - q[0]).abs() + (p[1] - q[1]).abs();
        (p, q, span * HALF_BIN + 0.0002)
    });
    for (i, stamp) in table.iter_mut().enumerate() {
        let offset = |j: usize| 1. - (j as f64 + 0.5) / N as f64;
        let dx = offset(i % N);
        let dy = offset(i / N);
        for y in (y0 - pad - dy).ceil() as i32..=(y1 + pad - dy).floor() as i32 {
            for x in (x0 - pad - dx).ceil() as i32..=(x1 + pad - dx).floor() as i32 {
                let p = [f64::from(x) + dx, f64::from(y) + dy, 0.];
                let weights = edges.map(|(u, v, err)| (edge(u, v, p) * area.signum(), err));
                let possible = weights.iter().all(|&(w, err)| w >= -err);
                if thin {
                    stamp.uncertain_depth |= possible || weights.iter().all(|&(w, err)| w <= err);
                } else if possible {
                    let bit = 1 << ((y + 4) * 8 + x + 4);
                    stamp.possible |= bit;
                    if opaque
                        && weights
                            .iter()
                            .all(|&(w, err)| w > err + 0.001 * (area.abs() + 0.0002))
                    {
                        stamp.certain |= bit;
                    }
                }
            }
        }
    }
}

fn stamps(renderer: &StreamingRenderer<'_>, block: &ResolvedBlock) -> Option<Vec<Stamp>> {
    let camera = &renderer.camera;
    let visible = renderer.model_face_filter();
    let mut table = vec![Stamp::default(); N * N];
    for q in block.model.quads.iter().filter(|q| visible(q)) {
        let layer = q.layer.unwrap_or(block.layer);
        if layer == RenderLayer::Translucent
            || q.vertices
                .iter()
                .flatten()
                .any(|v| !(0.0..=16.).contains(v))
        {
            return None;
        }
        let points = q.vertices.map(|p| {
            let project = |axis: [f64; 3]| {
                (0..3)
                    .map(|i| (f64::from(p[i]) / 16. - 0.5) * axis[i])
                    .sum::<f64>()
                    * camera.scale()
            };
            [project(camera.right()), -project(camera.up()), 0.]
        });
        for indices in [[0, 1, 2], [0, 2, 3]] {
            add(
                &mut table,
                indices.map(|i| points[i]),
                blocks(renderer, layer, q, indices),
            );
        }
    }
    Some(table)
}

pub(super) fn select(
    renderer: &StreamingRenderer<'_>,
    scene: &Scene,
    snapshot: &MaterialSnapshot,
) -> Option<Vec<u64>> {
    let [region] = scene.regions.as_slice() else {
        return None;
    };
    let camera = &renderer.camera;
    let [sx, sy, sz] = region.size.map(|v| v as usize);
    let n = usize::try_from(region.volume()).ok()?;
    let words = n.div_ceil(64);
    let width = renderer.width as usize;
    let height = renderer.height as usize;
    let samples = width * height;
    // At 4.5 px/block the projected half diagonal is < 4 px. The remaining
    // 4 MiB cover the phase table, chunk descriptors and palette lookup.
    if !(0.5..=4.5).contains(&camera.scale())
        || n < samples
        || words > (124 << 20) / 8
        || words * 8 + samples * 2 > 124 << 20
        || (0..3).any(|a| {
            let lo = region.origin[a] as f64;
            let hi = lo + f64::from(region.size[a]);
            lo.abs() > 1e8
                || hi.abs() > 1e8
                || (lo - camera.center()[a])
                    .abs()
                    .max((hi - camera.center()[a]).abs())
                    > 8192.
        })
    {
        return None;
    }
    let key = scene.statistics.blocks.keys().next()?;
    if scene.statistics.blocks.len() != 1 || is_pure_fluid(key) || needs_water_style(key) {
        return None;
    }
    let block = snapshot.resolve(key);
    if full_cube(&block) || block.model.quads.len() > 128 {
        return None;
    }
    let table = stamps(renderer, &block)?;
    let depth: Vec<_> = (0..samples).map(|_| AtomicU16::new(u16::MAX)).collect();
    let mut mask = vec![0u64; words];
    let mut jobs: Vec<_> = mask.chunks_mut(CHUNK / 64).enumerate().collect();
    let origin = region.origin.map(|v| v as f64 + 0.5);
    for write in [true, false] {
        renderer.workers.for_each_mut(&mut jobs, |(chunk, dst)| {
            let start = *chunk * CHUNK;
            let end = n.min(start + CHUNK);
            let mut row = start;
            while row < end {
                let x0 = row % sx;
                let z = row / sx % sz;
                let y = row / sx / sz;
                let count = (sx - x0).min(end - row);
                for j in 0..count {
                    let [x, y, d] = camera.project([
                        origin[0] + (x0 + j) as f64,
                        origin[1] + y as f64,
                        origin[2] + z as f64,
                    ]);
                    let (x, y) = (x + 0.5, y + 0.5);
                    let (u, v) = (x.floor(), y.floor());
                    let bin = |f: f64| ((f * N as f64) as usize).min(N - 1);
                    let stamp = table[bin(x - u) + N * bin(y - v)];
                    let mut bits = if write { stamp.certain } else { stamp.possible };
                    let mut keep = !write && stamp.uncertain_depth;
                    // Quantize cell centers in half blocks. Five bins apart
                    // implies > 2 blocks separation, exceeding both radii.
                    let key = ((d + 16384.) * 2.) as u16;
                    while bits != 0 {
                        let bit = bits.trailing_zeros() as i32;
                        bits &= bits - 1;
                        let px = (u as i32 + bit % 8 - 4) as usize;
                        let py = (v as i32 + bit / 8 - 4) as usize;
                        if px >= width || py >= height {
                            continue;
                        }
                        let slot = &depth[py * width + px];
                        let old = slot.load(Ordering::Relaxed);
                        if write {
                            if key < old {
                                slot.fetch_min(key, Ordering::Relaxed);
                            }
                        } else if old >= key - 4 {
                            keep = true;
                            break;
                        }
                    }
                    if keep {
                        let i = row + j - start;
                        dst[i / 64] |= 1 << (i % 64);
                    }
                }
                row += count;
            }
        });
    }
    if renderer.timing {
        eprintln!(
            "repeated owners {} of {n} size={sx}x{sy}x{sz}",
            mask.iter().map(|m| m.count_ones()).sum::<u32>()
        );
    }
    Some(mask)
}

#[test]
fn corner_at_phase_boundary_is_possible_but_cannot_block() {
    let mut table = vec![Stamp::default(); N * N];
    // At the start of bin zero the sample offset is exactly (1, 1).
    // The bin midpoint falls outside both bounds of the triangle.
    add(&mut table, [[1., 1., 0.], [2., 1., 0.], [1., 2., 0.]], true);
    let corner = 1 << (4 * 8 + 4);
    assert_ne!(table[0].possible & corner, 0);
    assert_eq!(table[0].certain & corner, 0);
}
