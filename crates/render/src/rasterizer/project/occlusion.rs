//! Conservative depth bounds from completed streaming batches. Uncovered
//! samples keep their whole cell open; uncertain coverage uses normal replay.
use crate::Camera;
use crate::depth::Plane;
use crate::rasterizer::bin::TileJob;
use crate::rasterizer::geometry::{edge, quad_bounds};
use crate::rasterizer::tile::{DepthTile, guarded_quad_coverage};

#[derive(Default)]
pub(in crate::rasterizer) struct RejectedCoverage {
    pub(in crate::rasterizer) samples: [u64; 4],
    pub(in crate::rasterizer) quads: u64,
}

pub(in crate::rasterizer) struct DepthBounds {
    pub(in crate::rasterizer) skip_hidden_counts: bool,
    side: u32,
    columns: u32,
    width: u32,
    height: u32,
    ready: bool,
    far: Vec<f64>,
}

impl DepthBounds {
    pub(in crate::rasterizer) fn new(width: u32, height: u32, tile_size: u32) -> Self {
        // Cells never cross tile boundaries, so refreshing a touched tile does
        // not invalidate its neighbors. The summary is bounded by image size.
        let side = [16, 8, 4]
            .into_iter()
            .find(|&side| tile_size.is_multiple_of(side))
            .unwrap_or(tile_size);
        let columns = width.div_ceil(side);
        Self {
            skip_hidden_counts: false,
            side,
            columns,
            width,
            height,
            ready: false,
            far: Vec::new(),
        }
    }

    pub(in crate::rasterizer) fn ready(&self) -> bool {
        self.ready
    }

    pub(in crate::rasterizer) fn update(&mut self, job: TileJob, depths: &[f64]) {
        if self.far.is_empty() {
            self.far.resize(
                (self.columns * self.height.div_ceil(self.side)) as usize,
                f64::INFINITY,
            );
        }
        let x = job.x0 / self.side;
        let y = job.y0 / self.side;
        let width = job.width as usize;
        let side = self.side as usize;
        for (dy, rows) in depths.chunks(width * side).enumerate() {
            let start = ((y + dy as u32) * self.columns + x) as usize;
            let cells = &mut self.far[start..start + width.div_ceil(side)];
            cells.fill(f64::NEG_INFINITY);
            for row in rows.chunks_exact(width) {
                for (cell, values) in cells.iter_mut().zip(row.chunks(side)) {
                    for &value in values {
                        *cell = if value.is_nan() {
                            f64::INFINITY
                        } else {
                            cell.max(value)
                        };
                    }
                }
            }
        }
        self.ready = true;
    }

    fn farthest(&self, bbox: [f64; 4]) -> Option<f64> {
        let [x0, y0, x1, y1] = bbox;
        let x1 = x1.ceil();
        let y1 = y1.ceil();
        // Enclose the inclusive raster scan, not just the mathematical face.
        // Offscreen and saturated coordinates retain the existing bin path.
        if !(x0 >= 0. && y0 >= 0. && x1 < self.width as f64 && y1 < self.height as f64) {
            return None;
        }
        let mut far = f64::NEG_INFINITY;
        let start = x0 as u32 / self.side;
        let end = x1 as u32 / self.side;
        for y in y0 as u32 / self.side..=y1 as u32 / self.side {
            let row = y * self.columns;
            for &depth in &self.far[(row + start) as usize..=(row + end) as usize] {
                if !depth.is_finite() {
                    return None;
                }
                far = far.max(depth);
            }
        }
        far.is_finite().then_some(far)
    }
}

/// The depth pixels are borrowed only while projection workers run. No image
/// copy, scene cache, or locks per face are needed between completed batches.
pub(in crate::rasterizer) struct CompletedDepth<'a> {
    bounds: &'a DepthBounds,
    tiles: Vec<DepthTile<'a>>,
    tile_size: u32,
    columns: u32,
}

impl<'a> CompletedDepth<'a> {
    pub(in crate::rasterizer) fn new(
        bounds: &'a DepthBounds,
        tiles: Vec<DepthTile<'a>>,
        tile_size: u32,
    ) -> Self {
        Self {
            bounds,
            tiles,
            tile_size,
            columns: bounds.width.div_ceil(tile_size),
        }
    }

    pub(super) fn hidden_count(
        &self,
        camera: &Camera,
        world: &[[f64; 3]; 4],
        projected: &[[f64; 3]; 4],
    ) -> Option<u64> {
        let bbox = quad_bounds(projected);
        let far = self.bounds.farthest(bbox)?;
        // Replay only uses a plane if its coordinate survives storage.
        // Its depth slots do not participate in coverage; XY and the fallback
        // vertex depths already match replay precision.
        let plane =
            Plane::through(world, camera).filter(|plane| plane.packed_coordinate().is_some());
        if let Some(plane) = plane {
            if !plane_behind(camera, bbox, plane, far) {
                return None;
            }
        } else if !vertices_behind(projected, bbox, far) {
            return None;
        }

        // The entire bounding box is behind completed depth. Coverage is
        // needed only by callers that count samples for discarded geometry.
        if self.bounds.skip_hidden_counts {
            return Some(0);
        }
        let power_of_two = self.tile_size.is_power_of_two();
        // These bins partition the original bbox at integer tile boundaries.
        // The guard excludes coverage far enough outside that bbox to reach
        // the half-integer centers of an omitted bin. Count each row once,
        // even when its samples are split across tiles.
        if power_of_two && let Some(count) = guarded_quad_coverage(projected, bbox) {
            return Some(count);
        }
        // Match BinSet's conversion even at a rounded non-power-of-two
        // boundary; an extra original bin must retain its logical samples.
        let [x0, y0, x1, y1] = if power_of_two {
            bbox.map(|p| (p as u32) >> self.tile_size.trailing_zeros())
        } else {
            bbox.map(|p| (p / f64::from(self.tile_size)) as u32)
        };
        if !power_of_two
            && x0 == x1
            && y0 == y1
            && let Some(count) = guarded_quad_coverage(projected, bbox)
        {
            return Some(count);
        }
        let mut count = 0;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let tile = &self.tiles[(y * self.columns + x) as usize];
                // Reuse the exact closed-edge coverage proof from fine culling.
                // Ties and ambiguous crossings fall back, even if the coarse
                // depth bound alone could prove the primitive invisible.
                for indices in super::coverage::TRIANGLES {
                    count += tile.covered_count(&indices.map(|i| projected[i]))?;
                }
            }
        }
        Some(count)
    }
}

fn plane_behind(camera: &Camera, bbox: [f64; 4], plane: Plane, far: f64) -> bool {
    let x0 = bbox[0].floor() + 0.5;
    let y0 = bbox[1].floor() + 0.5;
    let x1 = bbox[2].ceil() + 0.5;
    let y1 = bbox[3].ceil() + 0.5;
    plane.depth(camera, [x0, y0]) > far
        && plane.depth(camera, [x0, y1]) > far
        && plane.depth(camera, [x1, y0]) > far
        && plane.depth(camera, [x1, y1]) > far
}

fn vertices_behind(points: &[[f64; 3]; 4], bbox: [f64; 4], far: f64) -> bool {
    // Bound barycentric roundoff just as in fine culling. Degenerate and
    // ill-conditioned faces are left alone, rather than guessing their depth.
    let span = (bbox[2] - bbox[0]).max(bbox[3] - bbox[1]) + 2.;
    let mut near = f64::INFINITY;
    let mut magnitude = 1.0f64;
    for &[x, y, z] in points {
        if !x.is_finite() || !y.is_finite() || !z.is_finite() {
            return false;
        }
        near = near.min(z);
        magnitude = magnitude.max(z.abs());
    }
    let area = super::coverage::TRIANGLES
        .map(|[a, b, c]| edge(points[a], points[b], points[c]).abs())
        .into_iter()
        .fold(f64::INFINITY, f64::min);
    let error = 128. * f64::EPSILON * span * span / area;
    error < 1. && magnitude < f64::MAX / 4. && near - magnitude * error > far
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RenderOptions;
    use blockscope_scene::Bounds;

    #[test]
    fn holes_ties_and_ambiguous_closed_edges_never_reject_a_face() {
        let camera = Camera::new(
            &Bounds {
                min: [0; 3],
                max_exclusive: [1; 3],
            },
            &RenderOptions {
                width: 16,
                height: 16,
                supersample: 1,
                padding: 0.,
                yaw: 0.,
                elevation: 0.,
                ..Default::default()
            },
        )
        .unwrap();
        let job = TileJob {
            index: 0,
            x0: 0,
            y0: 0,
            width: 16,
            height: 16,
        };
        // No constant world-coordinate axis: exercise vertex-depth bounds.
        let world = [[0., 0., 0.], [1., 0., 1.], [1., 1., 2.], [0., 1., 3.]];
        let points = [
            [1.13, 1.27, 1.],
            [13.31, 1.27, 1.],
            [13.31, 12.67, 1.],
            [1.13, 12.67, 1.],
        ];
        for hole in [
            None,
            Some((0, f64::INFINITY)),
            Some((5 * 16 + 5, 1.)),
            Some((5 * 16 + 5, f64::NAN)),
        ] {
            let mut depths = vec![0.; 16 * 16];
            if let Some((index, depth)) = hole {
                depths[index] = depth;
            }
            let mut summary = DepthBounds::new(16, 16, 16);
            summary.update(job, &depths);
            let completed = CompletedDepth::new(
                &summary,
                vec![DepthTile {
                    camera: &camera,
                    depths: &depths,
                    x0: 0,
                    y0: 0,
                    width: 16,
                    height: 16,
                }],
                16,
            );
            let count = completed.hidden_count(&camera, &world, &points);
            if hole.is_none() {
                let mut expected = 0;
                for [a, b, c] in super::super::coverage::TRIANGLES.map(|t| t.map(|i| points[i])) {
                    let positive = edge(a, b, c) > 0.;
                    for y in 0..16 {
                        for x in 0..16 {
                            let p = [f64::from(x) + 0.5, f64::from(y) + 0.5, 0.];
                            if [edge(a, b, p), edge(b, c, p), edge(c, a, p)]
                                .into_iter()
                                .all(|w| if positive { w >= 0. } else { w <= 0. })
                            {
                                expected += 1;
                            }
                        }
                    }
                }
                assert_eq!(count, Some(expected));
                // Folding D onto B covers the first triangle twice.
                let [a, b, c, _] = points;
                assert_eq!(
                    completed.hidden_count(&camera, &world, &[a, b, c, b]),
                    completed.tiles[0].covered_count(&[a, b, c]).map(|n| n * 2)
                );
                // At (2.5, 2.5), only C -> A rounds to zero.
                let almost_tied = [
                    [2.0_f64.next_down(), 2., 1.],
                    [12., 2., 1.],
                    [12., 12., 1.],
                    [2., 12., 1.],
                ];
                assert_eq!(completed.hidden_count(&camera, &world, &almost_tied), None);
                let mut tied_edge = points;
                tied_edge[0][0] = 0.5;
                tied_edge[3][0] = 0.5;
                assert_eq!(completed.hidden_count(&camera, &world, &tied_edge), None);
                let mut offscreen = points;
                offscreen[0][0] = -0.125;
                assert_eq!(completed.hidden_count(&camera, &world, &offscreen), None);
            } else {
                assert_eq!(count, None);
            }
        }
    }

    #[test]
    fn cross_tile_hidden_quad_matches_closed_raster_samples_and_defers_near_ties() {
        use crate::TextureFilter;
        use crate::rasterizer::bin::tile_jobs;
        use crate::rasterizer::project::coverage::TRIANGLES;
        use crate::rasterizer::tile::{TileBuffer, TileCounters};
        use blockscope_mesh::{NO_TEXTURE, RenderLayer};

        let camera = Camera::new(
            &Bounds {
                min: [0; 3],
                max_exclusive: [1; 3],
            },
            &RenderOptions::default(),
        )
        .unwrap();
        let world = [[0., 0., 0.], [1., 0., 1.], [1., 1., 2.], [0., 1., 3.]];
        let points = [[2., 2., 1.], [12., 2., 1.], [12., 12., 1.], [2., 12., 1.]];
        let mut depths = [0.; 64];
        let mut summary = DepthBounds::new(16, 16, 8);
        let mut counters = TileCounters::default();
        let jobs = tile_jobs(16, 16, 8);
        for &job in &jobs {
            summary.update(job, &depths);
            let mut tile = TileBuffer {
                camera: &camera,
                x0: job.x0,
                y0: job.y0,
                width: job.width,
                height: job.height,
                colors: &mut [[0.; 4]; 64],
                depths: &mut depths,
                counters: &mut counters,
                textures: None,
                filter: TextureFilter::Nearest,
            };
            for triangle in TRIANGLES {
                tile.rasterize_triangle::<false>(
                    &triangle.map(|i| points[i]),
                    &[[1.; 4]; 3],
                    &[[0.; 2]; 3],
                    NO_TEXTURE,
                    RenderLayer::Opaque,
                    None,
                    crate::rasterizer::project::Sampling::Regular,
                );
            }
        }
        let tiles = jobs
            .iter()
            .map(|job| DepthTile {
                camera: &camera,
                depths: &depths,
                x0: job.x0,
                y0: job.y0,
                width: job.width,
                height: job.height,
            })
            .collect();
        let completed = CompletedDepth::new(&summary, tiles, 8);

        let mut near_tie = points;
        near_tie[0][0] = 2.0_f64.next_down();
        assert_eq!(completed.hidden_count(&camera, &world, &near_tie), None);
        // The 10×10 rectangle crosses both seams and its closed diagonal adds 10 samples.
        assert_eq!(counters.pixels_tested, 110);
        assert_eq!(
            completed.hidden_count(&camera, &world, &points),
            Some(counters.pixels_tested),
        );
    }

    #[test]
    fn refreshing_partial_edge_tiles_preserves_untouched_cells() {
        let mut summary = DepthBounds::new(19, 17, 16);
        let full = TileJob {
            index: 0,
            x0: 0,
            y0: 0,
            width: 16,
            height: 16,
        };
        let edge = TileJob {
            index: 3,
            x0: 16,
            y0: 16,
            width: 3,
            height: 1,
        };
        summary.update(full, &[2.; 16 * 16]);
        assert_eq!(summary.farthest([1., 1., 14., 14.]), Some(2.));
        assert_eq!(summary.farthest([16., 16., 18., 16.]), None);
        summary.update(edge, &[1., 3., 2.]);
        assert_eq!(summary.farthest([16., 16., 18., 16.]), Some(3.));
        assert_eq!(summary.farthest([1., 1., 14., 14.]), Some(2.));
        assert_eq!(summary.farthest([16., 1., 18., 14.]), None);
    }
}
