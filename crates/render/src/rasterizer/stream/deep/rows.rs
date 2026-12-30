use super::*;
use crate::rasterizer::spill::RowSpill;
use crate::rasterizer::tile::{TileBuffer, TileCounters, order::Samples};
use std::cmp::Ordering;

pub(in crate::rasterizer::stream) fn render_rows(
    rows: &mut RowSpill,
    tiles: &[Mutex<StreamTile>],
    options: &RenderOptions,
    workers: &Workers,
    textures: &TextureSet,
    camera: &Camera,
) -> std::io::Result<()> {
    let size = super::super::effective_tile_size(
        options.internal_width(),
        options.internal_height(),
        options.tile_size,
    );
    let cols = options.internal_width().div_ceil(size) as usize;
    for (window, capacity) in rows.windows() {
        let tiles = &tiles[window.start * cols..window.end * cols];
        if let Some(count) = capacity {
            let mut triangles = Vec::with_capacity(count);
            // At small scales ordinary faces cover only a few samples.
            // Rebuild the resident tile index as records arrive, avoiding
            // a full expanded Face table and a prefix per sample.
            let mut bins = (count <= u32::MAX as usize).then(|| {
                super::super::BinSet::window(
                    options.internal_width(),
                    options.internal_height(),
                    size,
                    window.start as u32..window.end as u32,
                )
            });
            let mut references = 0;
            rows.replay(window, |t| {
                if let Some(index) = &mut bins {
                    references += index
                        .push_bounds(bounds(&t.cpu_geometry(camera).0), triangles.len() as u32);
                    if (!t.sampling.filtered() && (camera.scale() > 5. || t.large))
                        || references > 4 << 20
                    {
                        bins = None;
                    }
                }
                triangles.push(t);
            })?;
            render_memory(
                tiles,
                &triangles,
                options,
                workers,
                Some(textures),
                camera,
                bins,
            );
        } else {
            for tile in tiles {
                let mut tile = tile.lock().expect("stream tile mutex poisoned");
                render_tile(rows, window.start, &mut tile, textures, camera)?;
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Hit {
    depth: f64,
    id: usize,
    color: [f32; 4],
}

impl Hit {
    fn order(self, other: Self) -> Ordering {
        self.depth
            .total_cmp(&other.depth)
            .then_with(|| other.id.cmp(&self.id))
    }
}

const LIMIT: usize = 2 * PREFIX;

fn retain(list: &mut Vec<Hit>, hit: Hit, nearest: bool) {
    let before = |h: &Hit| h.order(hit).is_lt() == nearest;
    if list.len() == LIMIT && before(list.last().unwrap()) {
        return;
    }
    let i = list.partition_point(before);
    if list.len() == LIMIT {
        list.pop();
    }
    list.insert(i, hit);
}

#[derive(Default)]
struct Pixel {
    ray: Vec<Hit>,
    key: Vec<Hit>,
    large: bool,
    unsafe_color: bool,
    replay: bool,
    cursor: Option<Hit>,
    done: bool,
}

impl Pixel {
    fn push(&mut self, hit: Hit, t: &Triangle) {
        if self.done {
            return;
        }
        let by_key = Hit {
            depth: t.depth_key,
            ..hit
        };
        if self.replay {
            let next = if self.large { hit } else { by_key };
            if self.cursor.is_none_or(|last| next.order(last).is_lt()) {
                retain(&mut self.ray, next, false);
            }
            return;
        }
        // The last submission might be the first large face on this ray.
        self.large |= t.large;
        self.unsafe_color |= !(0.2..=0.9).contains(&hit.color[3])
            || hit.color[..3].iter().any(|c| !(0.0..=1.01).contains(c));
        retain(&mut self.ray, hit, true);
        if !self.large {
            retain(&mut self.key, by_key, true);
        }
    }

    fn finish(&mut self, dst: &mut [f32; 4]) {
        if self.done {
            return;
        }
        if self.replay {
            for h in &self.ray {
                blend(dst, h.color);
            }
            self.done = self.ray.len() < LIMIT;
            self.cursor = self.ray.last().copied();
        } else {
            let front = if self.large { &self.ray } else { &self.key };
            if front.len() < LIMIT {
                for hit in front.iter().rev() {
                    blend(dst, hit.color);
                }
                self.done = true;
            } else if !self.unsafe_color
                && valid_destination(*dst)
                && let Some(color) =
                    certified(&std::array::from_fn::<_, LIMIT, _>(|i| front[i].color))
            {
                *dst = color;
                self.done = true;
            } else {
                // Replay far-to-near in bounded runs, advancing past the
                // previous (depth, submission) pair even for coplanar hits.
                self.replay = true;
            }
        }
        self.ray.clear();
        self.key.clear();
    }
}

fn render_tile(
    rows: &mut RowSpill,
    row: usize,
    tile: &mut StreamTile,
    textures: &TextureSet,
    camera: &Camera,
) -> std::io::Result<()> {
    tile.allocate();
    let job = tile.job;
    let mut pixels: Vec<_> = (0..tile.colors.len()).map(|_| Pixel::default()).collect();
    let mut samples = Samples::default();
    let mut scratch = TileCounters::new();
    let mut first = true;
    loop {
        let mut target = TileBuffer {
            camera,
            x0: job.x0,
            y0: job.y0,
            width: job.width,
            height: job.height,
            colors: &mut tile.colors,
            depths: &mut tile.depths,
            counters: if first {
                &mut tile.counters
            } else {
                &mut scratch
            },
            textures: Some(textures),
            filter: TextureFilter::Nearest,
        };
        let mut id = 0;
        rows.replay(row..row + 1, |t| {
            let [x, _, u, _] = bounds(&t.cpu_geometry(camera).0);
            if u >= job.x0 as f64 && x < (job.x0 + job.width) as f64 {
                samples.collect(&mut target, &t, |i, depth, color| {
                    pixels[i].push(Hit { depth, id, color }, &t);
                });
                id += 1;
            }
        })?;
        for (pixel, dst) in pixels.iter_mut().zip(&mut tile.colors) {
            pixel.finish(dst);
        }
        if pixels.iter().all(|pixel| pixel.done) {
            return Ok(());
        }
        first = false;
    }
}
