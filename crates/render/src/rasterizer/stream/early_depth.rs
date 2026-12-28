use super::{ChunkPart, StreamingRenderer, Triangle};
use crate::rasterizer::geometry::bounds;
use crate::rasterizer::tile::DepthTile;

impl StreamingRenderer<'_> {
    pub(super) fn filter_glass(&mut self, parts: &mut [ChunkPart]) -> u64 {
        if !parts.iter().any(|part| !part.translucent.is_empty()) {
            return 0;
        }
        // Tile workers have joined. Share their immutable depth slices without
        // cloning the image or locking a tile for every candidate triangle.
        let tiles: Vec<_> = self
            .tiles
            .iter_mut()
            .map(|tile| {
                let tile = tile.get_mut().expect("stream tile mutex poisoned");
                DepthTile {
                    camera: &self.camera,
                    depths: &tile.depths,
                    x0: tile.job.x0,
                    y0: tile.job.y0,
                    width: tile.job.width,
                    height: tile.job.height,
                }
            })
            .collect();
        let columns = self.width.div_ceil(self.tile_size);
        let size = self.tile_size;
        let textures = self
            .textures
            .filter(|set| set.has_effects() || set.has_entity_texture_passes());
        let hidden = |triangle: &Triangle| -> Option<u64> {
            if let Some(set) = textures
                && (set.entity_texture_pass(triangle.texture).is_some()
                    || (set.has_effects() && set.portal_effect(triangle.texture).is_some()))
            {
                return None;
            }
            let (points, plane) = triangle.cpu_geometry(&self.camera);
            let bbox = bounds(&points);
            // Leave offscreen and exceptional cases to the original bins.
            if !(bbox[0] >= 0.0
                && bbox[1] >= 0.0
                && bbox[2] < f64::from(self.width)
                && bbox[3] < f64::from(self.height))
            {
                return None;
            }
            let [x0, y0, x1, y1] = if size.is_power_of_two() {
                bbox.map(|p| (p as u32) >> size.trailing_zeros())
            } else {
                bbox.map(|p| (p / f64::from(size)) as u32)
            };
            let mut count = 0;
            for y in y0..=y1 {
                for x in x0..=x1 {
                    count += tiles[(y * columns + x) as usize].hidden_count(&points, plane)?;
                }
            }
            Some(count)
        };
        self.workers.for_each_mut(parts, |part| {
            part.translucent.retain(|triangle| {
                if let Some(count) = hidden(triangle) {
                    part.hidden_glass += count;
                    return false;
                }
                true
            });
        });
        parts.iter().map(|part| part.hidden_glass).sum()
    }
}
