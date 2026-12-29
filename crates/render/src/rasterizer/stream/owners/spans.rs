use super::{BlockCatalog, Camera, MaterialSnapshot, Scene, full_cube, needs_water_style};
use std::ops::Range;

// In an opaque background, only edits and their six neighbors can
// contribute interior faces. Restrict the screen rectangle, never the
// depth interval: each ray still starts on the actual scene boundary.
pub(super) fn interior(
    scene: &Scene,
    snapshot: &MaterialSnapshot,
) -> Option<([i64; 3], [usize; 3])> {
    let (base, edits) = scene.regions.split_first()?;
    let mut hi = scene.bounds.min;
    let mut lo = scene.bounds.max_exclusive;
    if edits.is_empty()
        || base.origin != hi
        || base.max_exclusive()? != lo
        || base.used_palette().any(|(_, state)| state.is_air())
    {
        return None;
    }
    for state in scene.statistics.blocks.keys().filter(|s| !s.is_air()) {
        let b = snapshot.resolve(state);
        if needs_water_style(state)
            || !full_cube(&b)
            || b.model.quads.iter().any(|q| q.cullface.is_none())
        {
            return None;
        }
    }
    for r in edits {
        let end = r.max_exclusive()?;
        for a in 0..3 {
            lo[a] = lo[a].min(r.origin[a].saturating_sub(1).max(scene.bounds.min[a]));
            hi[a] = hi[a].max(end[a].saturating_add(1).min(scene.bounds.max_exclusive[a]));
        }
    }
    Some((lo, std::array::from_fn(|a| (hi[a] - lo[a]) as usize)))
}

// A row of the projected box is an interval bounded by projected box edges.
// Include one extra sample at either end for forward/inverse rounding.
pub(super) fn project(
    camera: &Camera,
    min: [i64; 3],
    size: [usize; 3],
    width: u32,
    height: u32,
) -> Vec<Range<u32>> {
    let corners: [_; 8] = std::array::from_fn(|i| {
        camera.project(std::array::from_fn(|a| {
            min[a] as f64
                + if i & (1 << a) != 0 {
                    size[a] as f64
                } else {
                    0.
                }
        }))
    });
    let mut spans = vec![width..0; height as usize];
    for (i, a) in corners.iter().enumerate() {
        for bit in [1, 2, 4] {
            if i & bit != 0 {
                continue;
            }
            let b = corners[i | bit];
            let (lo, hi) = if a[1] <= b[1] { (*a, b) } else { (b, *a) };
            let start = ((lo[1] - 1.) as u32).min(height);
            let end = ((hi[1] + 2.) as u32).min(height);
            for y in start..end {
                let range = &mut spans[y as usize];
                let dy = hi[1] - lo[1];
                let (left, right) = if dy < 1. {
                    (lo[0].min(hi[0]), lo[0].max(hi[0]))
                } else {
                    let f = ((f64::from(y) + 0.5 - lo[1]) / dy).clamp(0., 1.);
                    let x = lo[0] + f * (hi[0] - lo[0]);
                    (x, x)
                };
                range.start = range.start.min((left - 1.) as u32);
                range.end = range.end.max(((right + 2.) as u32).min(width));
            }
        }
    }
    spans
}
