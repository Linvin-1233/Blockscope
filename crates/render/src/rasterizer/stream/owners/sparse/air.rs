use super::super::empty::PageOccupancy;
use super::{Projected, Region, StreamingRenderer};
// A region-local hierarchy only for sparse packed arrays. Inspect groups
// of 16 contiguous palette indices at once; unaligned border bits can
// conservatively turn an empty row into an occupied one.
pub(super) struct Air {
    width: usize,
    depth: usize,
    cells: Vec<PageOccupancy>,
}

// Range of possible occupied depths per 16x16 screen patch. Skipping a
// candidate blocker can only retain extra geometry, never remove it.
pub(super) struct Intervals {
    pub(super) columns: usize,
    pub(super) ranges: Vec<[f32; 2]>,
}

impl Intervals {
    pub(super) fn new(renderer: &StreamingRenderer<'_>, region: &Projected<'_>) -> Option<Self> {
        let air = region.air.as_ref()?;
        let columns = renderer.width.div_ceil(16) as usize;
        let rows = renderer.height.div_ceil(16) as usize;
        let mut ranges = vec![[f32::INFINITY, f32::NEG_INFINITY]; columns * rows];
        let radius = 8. * 3f64.sqrt();
        let extent = radius * renderer.camera.scale() + 1.;
        for (i, mask) in air.cells.iter().enumerate() {
            if mask.step([0; 3]) == 16 {
                continue;
            }
            let page = [
                i % air.width,
                i / air.width / air.depth,
                i / air.width % air.depth,
            ];
            let [x, y, z] = renderer.camera.project(std::array::from_fn(|a| {
                region.region.origin[a] as f64 + (page[a] * 16 + 8) as f64
            }));
            let near = ((z - radius) as f32).next_down();
            let far = ((z + radius) as f32).next_up();
            for b in (y - extent) as usize / 16..=((y + extent) as usize / 16).min(rows - 1) {
                for a in (x - extent) as usize / 16..=((x + extent) as usize / 16).min(columns - 1)
                {
                    let v = &mut ranges[b * columns + a];
                    v[0] = v[0].min(near);
                    v[1] = v[1].max(far);
                }
            }
        }
        Some(Self { columns, ranges })
    }
}

impl Air {
    pub(super) fn build(
        renderer: &StreamingRenderer<'_>,
        region: &Region,
        budget: &mut usize,
    ) -> Option<Self> {
        if region.volume() < 1 << 20 || !region.palette.first()?.is_air() {
            return None;
        }
        let [sx, sy, sz] = region.size.map(|v| v as usize);
        let [width, height, depth] = [sx, sy, sz].map(|v| v.div_ceil(16));
        let n = width.checked_mul(height)?.checked_mul(depth)?;
        let bytes = n.checked_mul(size_of::<PageOccupancy>())?;
        if bytes > *budget {
            return None;
        }
        let (words, repeats) = region.states.word_pattern();
        if repeats > 1
            || words
                .iter()
                .step_by((words.len() / 1024).max(1))
                .filter(|&&v| v == 0)
                .count()
                < 512
        {
            return None;
        }
        *budget -= bytes;
        let bits = u64::from(region.states.bits());
        let mut cells = Vec::with_capacity(n);
        cells.resize_with(n, PageOccupancy::default);
        let mut slices: Vec<_> = cells.chunks_mut(512).enumerate().collect();
        renderer.workers.for_each_mut(&mut slices, |(chunk, dst)| {
            for (i, mask) in dst.iter_mut().enumerate() {
                let page = *chunk * 512 + i;
                let ox = page % width * 16;
                let oz = page / width % depth * 16;
                let oy = page / width / depth * 16;
                for y in oy..sy.min(oy + 16) {
                    for z in oz..sz.min(oz + 16) {
                        let row = sx * (z + sz * y);
                        let first = (row + ox) as u64 * bits / 64;
                        let last = ((row + sx.min(ox + 16)) as u64 * bits).div_ceil(64);
                        if words[first as usize..last as usize].iter().all(|&v| v == 0) {
                            continue;
                        }
                        for x in ox..sx.min(ox + 16) {
                            if region.states.get((row + x) as u64) != 0 {
                                mask.mark([x as i32, y as i32, z as i32]);
                            }
                        }
                    }
                }
            }
        });
        drop(slices);
        Some(Self {
            width,
            depth,
            cells,
        })
    }

    pub(super) fn step(&self, p: [i64; 3]) -> i64 {
        let [x, y, z] = p.map(|a| a as usize / 16);
        i64::from(self.cells[x + self.width * (z + self.depth * y)].step(p.map(|v| v as i32)))
    }
}
