mod hidden;
mod sampler;
pub(super) use hidden::{DepthTile, guarded_quad_coverage};

use super::TileProgress;
use super::bin::{BinSet, TileJob};
use super::geometry::{edge, open_edge, sample_bounds, to_u8};
use super::project::{QuadPoint, QuadRender, QuadTable, Triangle, vertex_color};
use crate::{Background, RenderOptions};
use blockscope_material::{EntityTexturePass, TextureFilter, TextureSet};
use blockscope_mesh::{NO_TEXTURE, RenderLayer, decode_uv};
use std::sync::atomic::{AtomicU64, Ordering};

/// Shared tile counter handed to rasterizer workers.
pub(super) struct TileProgressSink<'a> {
    callback: TileProgress<'a>,
    total: u64,
    done: AtomicU64,
}

impl<'a> TileProgressSink<'a> {
    pub(super) fn new(callback: TileProgress<'a>, total: u64) -> Self {
        Self {
            callback,
            total,
            done: AtomicU64::new(0),
        }
    }

    pub(super) fn advance(&self) {
        let done = self.done.fetch_add(1, Ordering::Relaxed) + 1;
        (self.callback)(done, self.total);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_tiles_parallel(
    camera: &crate::Camera,
    quads: &QuadTable,
    translucent: &[Triangle],
    options: &RenderOptions,
    jobs: &[TileJob],
    quad_bins: &BinSet,
    triangle_bins: &BinSet,
    threads: usize,
    textures: Option<&TextureSet>,
    progress: Option<&TileProgressSink<'_>>,
) -> Vec<TileOutput> {
    let cursor = std::sync::atomic::AtomicUsize::new(0);

    let mut tiles: Vec<TileOutput> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(threads);
        for _ in 0..threads {
            let cursor = &cursor;
            handles.push(scope.spawn(move || {
                let mut local = Vec::new();
                loop {
                    let index = cursor.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(job) = jobs.get(index) else {
                        break;
                    };
                    local.push(render_tile(
                        camera,
                        quads,
                        translucent,
                        options,
                        job,
                        quad_bins,
                        triangle_bins,
                        textures,
                    ));
                    if let Some(progress) = progress {
                        progress.advance();
                    }
                }
                local
            }));
        }

        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("tile worker panicked"))
            .collect()
    });

    // Workers finish in any order; restore tile order so statistics stay stable.
    tiles.sort_unstable_by_key(|tile| tile.index);
    tiles
}

pub(super) struct TileOutput {
    pub(super) samples: [SampleClassCounters; 4],
    pub(super) index: usize,
    pub(super) x0: u32,
    pub(super) y0: u32,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) rgba: Vec<u8>,
    pub(super) pixels_tested: u64,
    pub(super) pixels_written: u64,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_tile(
    camera: &crate::Camera,
    quads: &QuadTable,
    translucent_triangles: &[Triangle],
    options: &RenderOptions,
    job: &TileJob,
    quad_bins: &BinSet,
    triangle_bins: &BinSet,
    textures: Option<&TextureSet>,
) -> TileOutput {
    let pixel_count = (u64::from(job.width) * u64::from(job.height)) as usize;
    let mut colors = vec![[0.0f32; 4]; pixel_count];
    if let Background::Solid(color) = options.background {
        let fill = [
            f32::from(color.r) / 255.0,
            f32::from(color.g) / 255.0,
            f32::from(color.b) / 255.0,
            f32::from(color.a) / 255.0,
        ];
        colors.fill(fill);
    }
    let mut depths = vec![f64::INFINITY; pixel_count];
    let mut counters = TileCounters::new();

    {
        let mut tile = TileBuffer {
            camera,
            x0: job.x0,
            y0: job.y0,
            width: job.width,
            height: job.height,
            colors: &mut colors,
            depths: &mut depths,
            counters: &mut counters,
            textures,
            filter: options.texture_filter,
        };

        for &index in quad_bins.get(job.index) {
            tile.rasterize_table_quad(quads, index);
        }

        let mut translucent: Vec<(u32, &Triangle)> = triangle_bins
            .get(job.index)
            .iter()
            .enumerate()
            .map(|(order, &index)| (order as u32, &translucent_triangles[index as usize]))
            .collect();
        translucent.sort_unstable_by(|(left_order, left), (right_order, right)| {
            right
                .depth_key
                .total_cmp(&left.depth_key)
                .then_with(|| left_order.cmp(right_order))
        });

        for (_, triangle) in translucent {
            tile.rasterize_translucent(triangle);
        }
    }

    let mut rgba = vec![0u8; pixel_count * 4];
    for local_y in 0..job.height {
        for local_x in 0..job.width {
            let color = colors[(local_y * job.width + local_x) as usize];
            let alpha = to_u8(color[3]);
            let [red, green, blue] = if alpha == 0 {
                [0, 0, 0]
            } else {
                [to_u8(color[0]), to_u8(color[1]), to_u8(color[2])]
            };
            let index = ((local_y * job.width + local_x) as usize) * 4;
            rgba[index] = red;
            rgba[index + 1] = green;
            rgba[index + 2] = blue;
            rgba[index + 3] = alpha;
        }
    }

    TileOutput {
        samples: counters.samples,
        index: job.index,
        x0: job.x0,
        y0: job.y0,
        width: job.width,
        height: job.height,
        rgba,
        pixels_tested: counters.pixels_tested,
        pixels_written: counters.pixels_written,
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct SampleClassCounters {
    pub(super) tested: u64,
    pub(super) depth_rejected: u64,
    pub(super) texture_rejected: u64,
    pub(super) written: u64,
}

#[derive(Default)]
pub(super) struct TileCounters {
    pub(super) pixels_tested: u64,
    pub(super) pixels_written: u64,
    pub(super) samples: [SampleClassCounters; 4],
    pub(super) samples_enabled: bool,
    #[cfg(test)]
    pub(super) split_rows_jobs: usize,
}

impl TileCounters {
    pub(super) fn new() -> Self {
        Self {
            samples_enabled: std::env::var_os("BLOCKSCOPE_PIXEL_COUNTS").is_some(),
            ..Default::default()
        }
    }
}

pub(super) struct TileBuffer<'a> {
    pub(super) camera: &'a crate::Camera,
    pub(super) x0: u32,
    pub(super) y0: u32,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) colors: &'a mut [[f32; 4]],
    pub(super) depths: &'a mut [f64],
    pub(super) counters: &'a mut TileCounters,
    pub(super) textures: Option<&'a TextureSet>,
    pub(super) filter: TextureFilter,
}

// On short rows the three crossings and their rounding cost more than walking
// directly to the first and last covered sample.
const DIRECT_SCAN_WIDTH: i32 = 4;

// For coordinates within the i32 raster range, crossing and edge evaluation
// differ by O(epsilon * 2^32) pixels near a sample. Leave much more slack
// than that and use the exact closed-edge test to trim both endpoints.
const SPAN_MARGIN: f64 = 1.0 / 256.0;

/// One triangle edge prepared for per-row span estimation.
///
/// On a fixed row the edge function is affine in screen x:
/// `w = dx * (py - ay) - dy * (px - ax)`. The sign of its x slope decides
/// whether the edge bounds an inside row from below or above, so a row only
/// visits the pixels between the three crossings instead of the whole bounding
/// box. The per-row values still come from the same expression the exact test
/// uses, keeping the accepted pixel set unchanged.
#[derive(Clone, Copy)]
struct RowEdge {
    ax: f64,
    ay: f64,
    dx: f64,
    dy: f64,
    /// `dx / dy`, used only to estimate the zero crossing of the row.
    slide: f64,
    base: f64,
    bound: RowBound,
}

#[derive(Clone, Copy, PartialEq)]
enum RowBound {
    Lower,
    Upper,
    /// `dy` is zero, so the edge accepts or rejects the whole row.
    Constant,
}

impl RowEdge {
    fn new(from: [f64; 3], to: [f64; 3], inside_positive: f64, estimate_span: bool) -> Self {
        let dx = to[0] - from[0];
        let dy = to[1] - from[1];
        let bound = if dy == 0.0 {
            RowBound::Constant
        } else if -inside_positive * dy > 0.0 {
            RowBound::Lower
        } else {
            RowBound::Upper
        };
        // At nonnegative sample indices, truncating (crossing + 0.5)
        // rounds the lower bound up; subtracting 0.5 rounds the upper down.
        // Shift both outward so a sample exactly on the edge is retained.
        let bias = 0.5 - SPAN_MARGIN;
        Self {
            ax: from[0],
            ay: from[1],
            dx,
            dy,
            base: if bound == RowBound::Lower {
                from[0] + bias
            } else {
                from[0] - bias
            },
            slide: if estimate_span && dy != 0.0 {
                dx / dy
            } else {
                0.0
            },
            bound,
        }
    }

    fn endpoint(&self, py: f64) -> i32 {
        (self.base + self.slide * (py - self.ay)) as i32
    }
}

impl TileBuffer<'_> {
    pub(super) fn rasterize_translucent(&mut self, triangle: &Triangle) {
        let colors = triangle.colors();
        let uvs = triangle.uvs();
        let (points, plane) = triangle.cpu_geometry(self.camera);
        if triangle.texture == NO_TEXTURE {
            self.rasterize_triangle::<false>(
                &points,
                &colors,
                &uvs,
                triangle.texture,
                RenderLayer::Translucent,
                plane,
            );
        } else {
            self.rasterize_triangle::<true>(
                &points,
                &colors,
                &uvs,
                triangle.texture,
                RenderLayer::Translucent,
                plane,
            );
        }
    }

    pub(super) fn rasterize_table_quad(&mut self, table: &QuadTable, index: u32) {
        match table {
            QuadTable::Planar(quads) => self.rasterize_quad(&quads.get(index)),
            QuadTable::Exact(quads) => self.rasterize_quad(&quads[index as usize]),
            QuadTable::Fast(quads) => self.rasterize_quad(&quads[index as usize]),
        }
    }

    pub(super) fn rasterize_quad<P: QuadPoint>(&mut self, quad: &QuadRender<P>) {
        let [a, b, c, d] = quad.points.map(QuadPoint::to_f64);
        let plane = crate::depth::Plane::unpack(quad.plane, &[a, b, c]);
        let ordinary = quad.texture == NO_TEXTURE
            || self.textures.is_none_or(|set| {
                set.entity_texture_pass(quad.texture).is_none()
                    && (!set.has_effects() || set.portal_effect(quad.texture).is_none())
            });
        let first = !ordinary || !self.reject_hidden(&[a, b, c], plane, quad.layer);
        let second = !ordinary || !self.reject_hidden(&[a, c, d], plane, quad.layer);
        if !first && !second {
            return;
        }

        let colors = [
            vertex_color(quad.color, quad.shade, quad.ao[0]),
            vertex_color(quad.color, quad.shade, quad.ao[1]),
            vertex_color(quad.color, quad.shade, quad.ao[2]),
            vertex_color(quad.color, quad.shade, quad.ao[3]),
        ];
        let textured = quad.texture != NO_TEXTURE;
        let uvs = if textured {
            quad.uvs.map(decode_uv)
        } else {
            [[0.0; 2]; 4]
        };
        let mut draw = |points, i, j| {
            let colors = [colors[0], colors[i], colors[j]];
            let uvs = [uvs[0], uvs[i], uvs[j]];
            if textured {
                self.rasterize_triangle::<true>(
                    &points,
                    &colors,
                    &uvs,
                    quad.texture,
                    quad.layer,
                    plane,
                );
            } else {
                self.rasterize_triangle::<false>(
                    &points,
                    &colors,
                    &uvs,
                    quad.texture,
                    quad.layer,
                    plane,
                );
            }
        };
        if first {
            draw([a, b, c], 1, 2);
        }
        if second {
            draw([a, c, d], 2, 3);
        }
    }

    pub(super) fn rasterize_triangle<const TEXTURED: bool>(
        &mut self,
        points: &[[f64; 3]; 3],
        colors: &[[f32; 4]; 3],
        uvs: &[[f32; 2]; 3],
        texture: u16,
        layer: RenderLayer,
        plane: Option<crate::depth::Plane>,
    ) {
        if self.counters.samples_enabled {
            self.rasterize_triangle_impl::<TEXTURED, true>(
                points, colors, uvs, texture, layer, plane,
            );
        } else {
            self.rasterize_triangle_impl::<TEXTURED, false>(
                points, colors, uvs, texture, layer, plane,
            );
        }
    }

    fn rasterize_triangle_impl<const TEXTURED: bool, const DIAGNOSTIC: bool>(
        &mut self,
        points: &[[f64; 3]; 3],
        colors: &[[f32; 4]; 3],
        uvs: &[[f32; 2]; 3],
        texture: u16,
        layer: RenderLayer,
        plane: Option<crate::depth::Plane>,
    ) {
        let [p0, p1, p2] = *points;
        let area = edge(p0, p1, p2);
        if area.abs() < 1e-12 {
            return;
        }
        let [min_x, min_y, max_x, max_y] = sample_bounds(points, area);
        // Saturated coordinates can lose the subpixel margin on cancellation.
        let bounded = min_x.min(min_y) > i32::MIN && max_x.max(max_y) < i32::MAX;
        let min_x = min_x.max(self.x0 as i32);
        let min_y = min_y.max(self.y0 as i32);
        let max_x = max_x.min((self.x0 + self.width - 1) as i32);
        let max_y = max_y.min((self.y0 + self.height - 1) as i32);
        if max_x < min_x || max_y < min_y {
            return;
        }

        // Barycentric weights, depth, and color interpolation stay in the same
        // order as the full bounding-box scan; only the visited pixel span is
        // narrowed, so accepted fragments are bit-identical.
        let estimate_span = bounded && max_x - min_x >= DIRECT_SCAN_WIDTH;
        let inverse = 1.0 / area;
        let positive = area > 0.0;
        let inside_positive = if positive { 1.0 } else { -1.0 };
        let edge0 = RowEdge::new(p1, p2, inside_positive, estimate_span);
        let edge1 = RowEdge::new(p2, p0, inside_positive, estimate_span);
        let edge2 = RowEdge::new(p0, p1, inside_positive, estimate_span);
        let depth0 = p0[2];
        let depth1 = p1[2];
        let depth2 = p2[2];

        let local_x0 = self.x0 as i32;
        let local_y0 = self.y0 as i32;
        let width = self.width as usize;
        let textures = if TEXTURED { self.textures } else { None };
        let portal = textures
            .filter(|set| set.has_effects())
            .and_then(|set| set.portal_effect(texture));
        let pass = textures.and_then(|set| set.entity_texture_pass(texture));
        let open = [
            open_edge(p1, p2, positive),
            open_edge(p2, p0, positive),
            open_edge(p0, p1, positive),
        ];
        let filter = self.filter;
        let sampled_texture = textures.and_then(|set| sampler::Sampler::new(set, texture, filter));
        let mut tested = 0u64;
        let mut depth_rejected = 0u64;
        let mut written = 0u64;

        let row_start = (min_y - local_y0) as usize;
        let row_count = (max_y - min_y + 1) as usize;
        let colors_rows = self
            .colors
            .chunks_mut(width)
            .skip(row_start)
            .take(row_count);
        let depths_rows = self
            .depths
            .chunks_mut(width)
            .skip(row_start)
            .take(row_count);
        let mut row_py = f64::from(min_y) + 0.5;
        let nearest = plane.map_or(f64::NEG_INFINITY, |p| {
            p.nearest_depth(self.camera, [min_x, min_y], [max_x, max_y])
        });

        for (colors_row, depths_row) in colors_rows.zip(depths_rows) {
            let py = row_py;
            row_py += 1.0;

            // Row-constant term of each edge function.
            let t0 = edge0.dx * (py - edge0.ay);
            let t1 = edge1.dx * (py - edge1.ay);
            let t2 = edge2.dx * (py - edge2.ay);

            let mut lo = min_x;
            let mut hi = max_x;
            if estimate_span {
                let mut empty = false;
                for (edge, t) in [(&edge0, t0), (&edge1, t1), (&edge2, t2)] {
                    match edge.bound {
                        RowBound::Lower => lo = lo.max(edge.endpoint(py)),
                        RowBound::Upper => hi = hi.min(edge.endpoint(py)),
                        RowBound::Constant => empty |= inside_positive * t < 0.0,
                    }
                }
                if empty || hi < lo {
                    continue;
                }
            }

            let passes = |x: i32| -> bool {
                let px = f64::from(x) + 0.5;
                let w0 = t0 - edge0.dy * (px - edge0.ax);
                let w1 = t1 - edge1.dy * (px - edge1.ax);
                let w2 = t2 - edge2.dy * (px - edge2.ax);
                if positive {
                    w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0
                } else {
                    w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0
                }
            };

            // The edge functions are monotone in x, so the accepted pixels of
            // a row form one interval; walk the two conservative endpoints in.
            while lo <= hi && !passes(lo) {
                lo += 1;
            }
            if hi < lo {
                continue;
            }
            // The first loop already proved that `lo` passes.
            while hi > lo && !passes(hi) {
                hi -= 1;
            }

            let mut start = (lo - local_x0) as usize;
            let end = (hi - local_x0) as usize;
            tested += (end - start + 1) as u64;

            // Skip a hidden prefix before computing any weights or ray depths.
            // Leave ties to the pass-specific depth test, including decals.
            while start <= end && depths_row[start] < nearest {
                start += 1;
                if DIAGNOSTIC {
                    depth_rejected += 1;
                }
            }
            if start > end {
                continue;
            }
            let mut px = (start + self.x0 as usize) as f64 + 0.5;
            for (color_slot, depth_slot) in colors_row[start..=end]
                .iter_mut()
                .zip(&mut depths_row[start..=end])
            {
                let w0 = t0 - edge0.dy * (px - edge0.ax);
                let w1 = t1 - edge1.dy * (px - edge1.ax);
                let w2 = t2 - edge2.dy * (px - edge2.ax);
                let sample_x = px;
                px += 1.0;

                let b0 = w0 * inverse;
                let b1 = w1 * inverse;
                let b2 = w2 * inverse;
                let depth = match plane {
                    Some(p) => p.depth(self.camera, [sample_x, py]),
                    None => b0 * depth0 + b1 * depth1 + b2 * depth2,
                };

                let occluded = match pass {
                    Some(EntityTexturePass::DragonDecal) => depth != *depth_slot,
                    Some(_) => depth > *depth_slot,
                    None => depth >= *depth_slot,
                };
                if occluded {
                    if DIAGNOSTIC {
                        depth_rejected += 1;
                    }
                    continue;
                }

                if let Some(effect) = portal {
                    *color_slot = self.camera.sample_portal(effect, [sample_x, py], filter);
                    *depth_slot = depth;
                    written += 1;
                    continue;
                }

                let mut color = [
                    (colors[0][0] as f64 * b0 + colors[1][0] as f64 * b1 + colors[2][0] as f64 * b2)
                        as f32,
                    (colors[0][1] as f64 * b0 + colors[1][1] as f64 * b1 + colors[2][1] as f64 * b2)
                        as f32,
                    (colors[0][2] as f64 * b0 + colors[1][2] as f64 * b1 + colors[2][2] as f64 * b2)
                        as f32,
                    (colors[0][3] as f64 * b0 + colors[1][3] as f64 * b1 + colors[2][3] as f64 * b2)
                        as f32,
                ];

                if let (Some(pass), Some(textures)) = (pass, textures) {
                    if [w0, w1, w2]
                        .into_iter()
                        .zip(open)
                        .any(|(weight, open)| weight == 0.0 && open)
                    {
                        continue;
                    }
                    let uv = std::array::from_fn(|i| {
                        (uvs[0][i] as f64 * b0 + uvs[1][i] as f64 * b1 + uvs[2][i] as f64 * b2)
                            as f32
                    });
                    let Some(fragment) = pass.sample(textures, texture, uv, filter, color) else {
                        continue;
                    };
                    match pass {
                        EntityTexturePass::DragonEyes { additive: true } => {
                            blend_additive(color_slot, fragment)
                        }
                        EntityTexturePass::DragonEyes { additive: false } => {
                            blend(color_slot, fragment)
                        }
                        _ => {
                            *color_slot = fragment;
                            *depth_slot = depth;
                        }
                    }
                    written += 1;
                    continue;
                }

                if let Some(texture) = sampled_texture {
                    let uv = [
                        (uvs[0][0] as f64 * b0 + uvs[1][0] as f64 * b1 + uvs[2][0] as f64 * b2)
                            as f32,
                        (uvs[0][1] as f64 * b0 + uvs[1][1] as f64 * b1 + uvs[2][1] as f64 * b2)
                            as f32,
                    ];
                    if let Some(texel) = texture.sample(uv) {
                        color[0] *= texel[0];
                        color[1] *= texel[1];
                        color[2] *= texel[2];
                        color[3] *= texel[3];
                    }
                }

                if layer == RenderLayer::Cutout && color[3] < 0.5 {
                    continue;
                }

                if layer == RenderLayer::Translucent {
                    blend(color_slot, color);
                } else {
                    *color_slot = color;
                    *depth_slot = depth;
                }
                written += 1;
            }
        }

        self.counters.pixels_tested += tested;
        self.counters.pixels_written += written;
        if DIAGNOSTIC {
            let class = if portal.is_some() || pass.is_some() {
                3
            } else {
                match layer {
                    RenderLayer::Opaque => 0,
                    RenderLayer::Cutout => 1,
                    RenderLayer::Translucent => 2,
                }
            };
            let counters = &mut self.counters.samples[class];
            counters.tested += tested;
            counters.depth_rejected += depth_rejected;
            counters.texture_rejected += tested - depth_rejected - written;
            counters.written += written;
        }
    }
}

pub(crate) fn blend(destination: &mut [f32; 4], source: [f32; 4]) {
    let source_alpha = source[3];
    if source_alpha <= 0.0 {
        return;
    }

    let destination_alpha = destination[3];
    let out_alpha = source_alpha + destination_alpha * (1.0 - source_alpha);
    if out_alpha <= 0.0 {
        return;
    }

    let destination_factor = destination_alpha * (1.0 - source_alpha);
    let inverse = 1.0 / out_alpha;
    destination[0] = (source[0] * source_alpha + destination[0] * destination_factor) * inverse;
    destination[1] = (source[1] * source_alpha + destination[1] * destination_factor) * inverse;
    destination[2] = (source[2] * source_alpha + destination[2] * destination_factor) * inverse;
    destination[3] = out_alpha;
}

pub(crate) fn blend_additive(destination: &mut [f32; 4], source: [f32; 4]) {
    // ADDITIVE_TRANSPARENCY uses ONE, ONE. Tile colors store straight RGBA.
    let dest_alpha = destination[3];
    let source_alpha = source[3];
    let out_alpha = (dest_alpha + source_alpha).min(1.0);
    if out_alpha > 0.0 {
        for (dst, src) in destination[..3].iter_mut().zip(source) {
            *dst = ((*dst * dest_alpha + src) / out_alpha).min(1.0);
        }
        destination[3] = out_alpha;
    }
}

#[cfg(test)]
mod coverage;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Camera;
    use blockscope_scene::Bounds;

    #[test]
    fn local_reject_counters_reconstruct_every_tested_sample() {
        let options = RenderOptions {
            width: 64,
            height: 64,
            yaw: 0.0,
            elevation: 0.0,
            supersample: 1,
            ..Default::default()
        };
        let camera = Camera::new(
            &Bounds {
                min: [0; 3],
                max_exclusive: [1, 1, 1],
            },
            &options,
        )
        .unwrap();
        let mut colors = vec![[0.0; 4]; 64 * 64];
        let mut depths = vec![f64::INFINITY; 64 * 64];
        let mut counters = TileCounters::new();
        // Exercise the diagnostic implementation even though the process-wide
        // switch is normally absent under parallel tests.
        counters.samples_enabled = true;
        let mut tile = TileBuffer {
            camera: &camera,
            x0: 0,
            y0: 0,
            width: 64,
            height: 64,
            colors: &mut colors,
            depths: &mut depths,
            counters: &mut counters,
            textures: None,
            filter: TextureFilter::Nearest,
        };
        let color = [[1.0; 4]; 3];
        let uvs = [[0.0; 2]; 3];
        let near = [[0., 0., 1.], [0., 1., 1.], [1., 1., 1.]].map(|p| camera.project(p));
        let far = [[0., 0., 0.], [0., 1., 0.], [1., 1., 0.]].map(|p| camera.project(p));
        tile.rasterize_triangle::<false>(
            &near,
            &color,
            &uvs,
            NO_TEXTURE,
            RenderLayer::Opaque,
            None,
        );
        tile.rasterize_triangle::<false>(&far, &color, &uvs, NO_TEXTURE, RenderLayer::Opaque, None);
        tile.depths.fill(f64::INFINITY);
        tile.rasterize_triangle::<false>(
            &far,
            &[[1., 1., 1., 0.]; 3],
            &uvs,
            NO_TEXTURE,
            RenderLayer::Cutout,
            None,
        );
        assert!(counters.samples[0].depth_rejected > 0);
        assert!(counters.samples[1].texture_rejected > 0);
        for class in counters.samples {
            assert_eq!(
                class.tested,
                class.depth_rejected + class.texture_rejected + class.written
            );
        }
    }
}
