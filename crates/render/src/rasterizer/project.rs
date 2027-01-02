mod compact;
mod sampling;
pub(super) use sampling::Sampling;
mod coverage;
pub(in crate::rasterizer) mod occlusion;
pub(super) mod planar;
pub(crate) use compact::lossless_points;

use super::RenderStatistics;
use super::geometry::{bounds, dot3, misses_sample_grid};
use crate::camera::Camera;
use crate::{LightingProfile, RenderOptions, RenderPrecision};
use blockscope_material::{EntityTexturePass, TextureSet};
use blockscope_mesh::{
    BillboardMode, Mesh, MeshPage, NO_TEXTURE, QuadPositions, RenderLayer, ambient_occlusion_level,
    decode_uv,
};

#[cfg(test)]
mod cull_tests;
#[cfg(test)]
mod sample_tests;

pub(super) fn project_mesh_pages(
    mesh: &Mesh,
    camera: &Camera,
    options: &RenderOptions,
    textures: Option<&TextureSet>,
    statistics: &mut RenderStatistics,
    threads: usize,
) -> (QuadTable, Vec<Triangle>) {
    project_pages(&mesh.pages, camera, options, textures, statistics, threads)
}

/// Project an arbitrary page slice and return a table matching the requested
/// precision.
pub(super) fn project_pages(
    pages: &[MeshPage],
    camera: &Camera,
    options: &RenderOptions,
    textures: Option<&TextureSet>,
    statistics: &mut RenderStatistics,
    threads: usize,
) -> (QuadTable, Vec<Triangle>) {
    match options.precision {
        RenderPrecision::Exact => {
            let (quads, translucent) = project_pages_typed::<[f64; 3]>(
                pages, camera, options, textures, statistics, threads,
            );
            (QuadTable::Exact(quads), translucent)
        }
        RenderPrecision::Fast => {
            let (quads, translucent) = project_pages_typed::<[f32; 3]>(
                pages, camera, options, textures, statistics, threads,
            );
            (QuadTable::Fast(quads), translucent)
        }
    }
}

fn project_pages_typed<P: QuadPoint>(
    pages: &[MeshPage],
    camera: &Camera,
    options: &RenderOptions,
    textures: Option<&TextureSet>,
    statistics: &mut RenderStatistics,
    threads: usize,
) -> (Vec<QuadRender<P>>, Vec<Triangle>) {
    let project = |pages: &[MeshPage], statistics: &mut RenderStatistics| {
        let mut quads = Vec::new();
        let mut translucent = Vec::new();
        for page in pages {
            push_page_quads::<P>(
                page,
                &page.quads,
                &Projection {
                    camera,
                    options,
                    textures,
                },
                statistics,
                &mut quads,
                &mut translucent,
                None,
            );
        }
        (quads, translucent)
    };
    if threads <= 1 || pages.len() <= 1 {
        return project(pages, statistics);
    }

    let workers = threads.clamp(1, pages.len());
    let chunk_size = pages.len().div_ceil(workers);
    let chunk_results: Vec<(Vec<QuadRender<P>>, Vec<Triangle>, RenderStatistics)> =
        std::thread::scope(|scope| {
            let handles: Vec<_> = pages
                .chunks(chunk_size)
                .map(|chunk| {
                    scope.spawn(move || {
                        let mut stats = RenderStatistics::default();
                        let (quads, translucent) = project(chunk, &mut stats);
                        (quads, translucent, stats)
                    })
                })
                .collect();

            handles
                .into_iter()
                .map(|handle| handle.join().expect("page projection worker panicked"))
                .collect()
        });

    let total_quads: usize = chunk_results.iter().map(|(q, _, _)| q.len()).sum();
    let total_translucent: usize = chunk_results.iter().map(|(_, t, _)| t.len()).sum();
    let mut quads = Vec::with_capacity(total_quads);
    let mut translucent = Vec::with_capacity(total_translucent);

    for (chunk_quads, chunk_translucent, chunk_stats) in chunk_results {
        quads.extend(chunk_quads);
        translucent.extend(chunk_translucent);
        merge_page_statistics(statistics, &chunk_stats);
    }

    (quads, translucent)
}

pub(super) fn merge_page_statistics(target: &mut RenderStatistics, source: &RenderStatistics) {
    target.culled_backfaces += source.culled_backfaces;
    target.triangles += source.triangles;
    target.opaque_triangles += source.opaque_triangles;
    target.cutout_triangles += source.cutout_triangles;
    target.translucent_triangles += source.translucent_triangles;
    target.textured_triangles += source.textured_triangles;
}

pub(crate) fn visible_normal(
    camera: &Camera,
    normal: [f32; 3],
    textures: Option<&TextureSet>,
    texture: u16,
) -> Option<[f32; 3]> {
    if dot3(normal.map(f64::from), camera.forward()) >= 0.0 {
        textures?.entity_backface_normal(texture, normal)
    } else {
        Some(normal)
    }
}

pub(super) struct Projection<'a> {
    pub(super) camera: &'a Camera,
    pub(super) options: &'a RenderOptions,
    pub(super) textures: Option<&'a TextureSet>,
}

pub(super) fn push_page_quads<P: QuadPoint>(
    page: &MeshPage,
    faces: &[blockscope_mesh::Quad],
    projection: &Projection<'_>,
    statistics: &mut RenderStatistics,
    quads: &mut Vec<QuadRender<P>>,
    translucent: &mut Vec<Triangle>,
    bins: Option<&mut super::bin::BinSet>,
) {
    push_page_quads_with_depth(
        page,
        faces,
        projection,
        statistics,
        quads,
        translucent,
        bins,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_page_quads_with_depth<P: QuadPoint>(
    page: &MeshPage,
    faces: &[blockscope_mesh::Quad],
    projection: &Projection<'_>,
    statistics: &mut RenderStatistics,
    quads: &mut impl planar::Store<P>,
    translucent: &mut Vec<Triangle>,
    mut bins: Option<&mut super::bin::BinSet>,
    mut rejected: Option<(
        &occlusion::CompletedDepth<'_>,
        &mut occlusion::RejectedCoverage,
    )>,
) {
    let Projection {
        camera,
        options,
        textures,
    } = *projection;
    let textures = textures.filter(|set| set.has_entity_texture_passes());
    for quad in faces {
        let Some((world, normal)) = visible_quad(page, quad, camera, textures) else {
            statistics.culled_backfaces += 1;
            continue;
        };
        let texture = quad.texture;
        let layer = quad.layer;
        let pass = textures.and_then(|set| set.entity_texture_pass(texture));
        let mut projected = world.map(|p| camera.project(p));
        let sampling = Sampling::for_quad(quad, camera);
        let aligned = sampling.align(quad, camera, &world, &mut projected);
        let shared_projection = aligned || pass.is_some() || layer == RenderLayer::Translucent;
        let local = if !aligned && shared_projection && options.precision == RenderPrecision::Exact
        {
            lossless_points(world, camera)
        } else {
            None
        };
        // Test sample centers in the same precision that tile replay will use.
        // Coincident entity passes must use the same depth and coverage even
        // when the translucent record can only store projected f32 vertices.
        let raster_points = if shared_projection && local.is_none() {
            projected.map(|p| p.map(|v| f64::from(v as f32)))
        } else {
            projected.map(|p| P::from_f64(p).to_f64())
        };
        let Some(coverage) = coverage::classify(&raster_points, layer, texture, statistics) else {
            continue;
        };
        // Glass stays on the existing post-opaque, pre-spill filter: removing
        // it here could change the spill threshold or stable submission order
        // when this batch has no opaque tiles. Special passes keep their own
        // tie, edge and depth semantics in tile replay.
        if layer != RenderLayer::Translucent
            && pass.is_none()
            && projection
                .textures
                .is_none_or(|set| !set.has_effects() || set.portal_effect(texture).is_none())
            && let Some((depth, rejected)) = rejected.as_mut()
            && let Some(count) = depth.hidden_count(camera, &world, &raster_points)
        {
            rejected.samples[layer.index()] += count;
            rejected.quads += 1;
            continue;
        }
        let (shade, ao) = lighting(quad, normal, options.lighting);
        if let coverage::Coverage::Translucent(keep) = coverage {
            let large = spans_blocks(&world);
            for (indices, keep) in coverage::TRIANGLES.into_iter().zip(keep) {
                if !keep {
                    continue;
                }
                let points = indices.map(|i| raster_points[i]);
                let [a, b, c] = indices;
                // Vanilla sorts the two triangles of an eye quad together.
                let depth_key = if matches!(pass, Some(EntityTexturePass::DragonEyes { .. })) {
                    eye_sort_depth(&projected)
                } else {
                    (projected[a][2] + projected[b][2] + projected[c][2]) / 3.0
                };
                let (plane, points) =
                    compact::encode(local.as_ref(), indices, &world, points, camera);
                translucent.push(Triangle {
                    sampling,
                    large,
                    plane,
                    points,
                    color: quad.color,
                    shade,
                    ao: indices.map(|i| ao[i]),
                    uvs: indices.map(|i| quad.uvs[i]),
                    texture,
                    depth_key,
                });
            }
        } else {
            // Bin while the XY values are hot. Packing replaces only depth;
            // it cannot affect this precision-specific bounding box.
            if let Some(bins) = bins.as_deref_mut() {
                bins.push_bounds(
                    super::geometry::quad_bounds(&raster_points),
                    quads.len() as u32,
                );
            }
            if pass.is_some() || aligned {
                projected = raster_points;
            }
            let plane = crate::depth::Plane::pack(&world, camera, &mut projected);
            quads.push(QuadRender {
                plane: plane | ((sampling as u8) << 2),
                points: projected.map(P::from_f64),
                color: quad.color,
                shade,
                ao,
                uvs: quad.uvs,
                texture,
                layer,
            });
        }
    }
}

fn lighting(
    quad: &blockscope_mesh::Quad,
    normal: [f32; 3],
    profile: LightingProfile,
) -> (f32, [u8; 4]) {
    let shade = if quad.shade {
        profile.face_shade(normal)
    } else {
        1.0
    };
    let ao = match profile {
        LightingProfile::FlatV1 => [3; 4],
        LightingProfile::SimpleAoV1 => quad.ao,
    };
    (shade, ao)
}

pub(crate) fn eye_sort_depth(projected: &[[f64; 3]; 4]) -> f64 {
    projected.iter().map(|pos| pos[2]).sum::<f64>() / 4.0
}

// Test the whole face before splitting or dropping a triangle. A rotated
// rectangle can have its extrema on either diagonal.
pub(super) fn spans_blocks(world: &[[f64; 3]; 4]) -> bool {
    (0..3).any(|axis| {
        let [a, b, c, d] = world.map(|p| p[axis]);
        a.max(b).max(c).max(d) - a.min(b).min(c).min(d) > 1.
    })
}

/// Project only translucent quads into the retained triangle list.
///
/// The instanced opaque/cutout path no longer projects those quads on the CPU.
/// This companion keeps the translucent path unchanged without paying for
/// opaque projection.
#[cfg(feature = "gpu")]
pub(super) fn push_page_translucent(
    page: &MeshPage,
    camera: &Camera,
    options: &RenderOptions,
    statistics: &mut RenderStatistics,
    translucent: &mut Vec<Triangle>,
    mut parallel: Option<&mut super::gpu::ParallelOrder>,
) {
    for quad in &page.quads {
        if quad.layer != RenderLayer::Translucent {
            continue;
        }

        let Some((world, normal)) = visible_quad(page, quad, camera, None) else {
            statistics.culled_backfaces += 1;
            continue;
        };

        let projected = world.map(|p| camera.project(p));
        let (shade, ao) = lighting(quad, normal, options.lighting);
        for indices in coverage::TRIANGLES {
            let points = indices.map(|i| projected[i]);
            let bbox = bounds(&points);
            if bbox[0] > bbox[2] || bbox[1] > bbox[3] {
                continue;
            }

            statistics.translucent_triangles += 1;
            if quad.texture != NO_TEXTURE {
                statistics.textured_triangles += 1;
            }
            statistics.triangles += 1;
            if let Some(order) = parallel.as_deref_mut() {
                order.record(&world, camera);
            }
            let depth_key = (points[0][2] + points[1][2] + points[2][2]) / 3.0;
            translucent.push(Triangle {
                sampling: Sampling::Regular,
                large: spans_blocks(&world),
                plane: 0,
                points: points.map(|point| point.map(|value| value as f32)),
                color: quad.color,
                shade,
                ao: indices.map(|i| ao[i]),
                uvs: indices.map(|i| quad.uvs[i]),
                texture: quad.texture,
                depth_key,
            });
        }
    }
}

#[inline]
fn visible_quad(
    page: &MeshPage,
    quad: &blockscope_mesh::Quad,
    camera: &Camera,
    textures: Option<&TextureSet>,
) -> Option<([[f64; 3]; 4], [f32; 3])> {
    if quad.billboard == BillboardMode::None {
        let normal = visible_normal(camera, page.quad_normal(quad), textures, quad.texture)?;
        // Ordinary backfaces never need their vertex payload decoded.
        return Some((world_positions(page, quad), normal));
    }

    if quad.billboard == BillboardMode::Center
        && quad.model_billboard(page).is_none()
        && edge_on_billboard(page.quad_positions(quad))
    {
        return None;
    }
    // Billboard orientation (including degenerate fallbacks) determines its normal.
    let (world, normal) = quad_world_positions(page, quad, camera);
    let normal = visible_normal(camera, normal, textures, quad.texture)?;
    Some((world, normal))
}

// A center billboard looks along local Z. Check both triangles in XY before
// the flat rectangle reconstruction turns depth into width or height.
pub(super) fn edge_on_billboard(points: [[f32; 3]; 4]) -> bool {
    let [a, b, c, d] = points.map(|p| p.map(f64::from));
    super::geometry::edge(a, b, c) == 0. && super::geometry::edge(a, c, d) == 0.
}

fn world_positions(page: &MeshPage, quad: &blockscope_mesh::Quad) -> [[f64; 3]; 4] {
    // Keep the mesh decoder's f32 division, but expose the constant scale
    // of exact model geometry instead of dividing by a runtime value.
    let positions = match quad.positions {
        QuadPositions::Grid {
            scale: 16,
            positions,
        } => positions.map(|p| p.map(|v| f32::from(v) / 16.0)),
        _ => page.quad_positions(quad),
    };
    positions.map(|position| {
        [
            f64::from(page.origin[0]) + f64::from(position[0]),
            f64::from(page.origin[1]) + f64::from(position[1]),
            f64::from(page.origin[2]) + f64::from(position[2]),
        ]
    })
}

/// World-space positions and normal for one quad. Billboard quads are
/// re-oriented from the camera basis; all other quads keep their mesh data.
pub(crate) fn quad_world_positions(
    page: &MeshPage,
    quad: &blockscope_mesh::Quad,
    camera: &Camera,
) -> ([[f64; 3]; 4], [f32; 3]) {
    if quad.billboard == BillboardMode::Center
        && let Some(model) = quad.model_billboard(page)
    {
        let right = camera.right();
        let up = camera.up();
        let forward = camera.forward();
        let rotate = |v: [f32; 3]| -> [f64; 3] {
            let [x, y, z] = v.map(f64::from);
            std::array::from_fn(|a| right[a] * x + up[a] * y - forward[a] * z)
        };
        let world = model.offsets.map(|offset| {
            let delta = rotate(offset);
            std::array::from_fn(|a| {
                f64::from(page.origin[a]) + f64::from(model.pivot[a]) + delta[a]
            })
        });
        return (world, rotate(model.normal).map(|v| v as f32));
    }
    let mut world = world_positions(page, quad);
    if quad.billboard == BillboardMode::None {
        return (world, page.quad_normal(quad));
    }

    let width = distance(world[1], world[0]);
    let height = distance(world[3], world[0]);
    if !width.is_finite() || !height.is_finite() || width <= 1e-9 || height <= 1e-9 {
        return (world, page.quad_normal(quad));
    }

    let center = [
        (world[0][0] + world[1][0] + world[2][0] + world[3][0]) * 0.25,
        (world[0][1] + world[1][1] + world[2][1] + world[3][1]) * 0.25,
        (world[0][2] + world[1][2] + world[2][2] + world[3][2]) * 0.25,
    ];
    let (right, up) = billboard_basis(quad.billboard, camera);
    let half_width = width * 0.5;
    let half_height = height * 0.5;
    world = [
        [
            center[0] - right[0] * half_width - up[0] * half_height,
            center[1] - right[1] * half_width - up[1] * half_height,
            center[2] - right[2] * half_width - up[2] * half_height,
        ],
        [
            center[0] + right[0] * half_width - up[0] * half_height,
            center[1] + right[1] * half_width - up[1] * half_height,
            center[2] + right[2] * half_width - up[2] * half_height,
        ],
        [
            center[0] + right[0] * half_width + up[0] * half_height,
            center[1] + right[1] * half_width + up[1] * half_height,
            center[2] + right[2] * half_width + up[2] * half_height,
        ],
        [
            center[0] - right[0] * half_width + up[0] * half_height,
            center[1] - right[1] * half_width + up[1] * half_height,
            center[2] - right[2] * half_width + up[2] * half_height,
        ],
    ];
    let normal = normalize(cross(right, up));
    (
        world,
        [normal[0] as f32, normal[1] as f32, normal[2] as f32],
    )
}

fn billboard_basis(mode: BillboardMode, camera: &Camera) -> ([f64; 3], [f64; 3]) {
    let forward = camera.forward();
    let center = (camera.right(), camera.up());
    match mode {
        BillboardMode::None | BillboardMode::Center => center,
        BillboardMode::Vertical => {
            let normal = normalize([-forward[0], 0.0, -forward[2]]);
            if !finite3(normal) || length(normal) <= 1e-9 {
                return center;
            }
            let right = normalize(cross([0.0, 1.0, 0.0], normal));
            if !finite3(right) || length(right) <= 1e-9 {
                center
            } else {
                (right, [0.0, 1.0, 0.0])
            }
        }
        BillboardMode::Horizontal => {
            let right = normalize(cross(forward, [0.0, 1.0, 0.0]));
            if !finite3(right) || length(right) <= 1e-9 {
                return center;
            }
            let up = cross([0.0, 1.0, 0.0], right);
            (right, normalize(up))
        }
    }
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    length([a[0] - b[0], a[1] - b[1], a[2] - b[2]])
}

fn length(value: [f64; 3]) -> f64 {
    (value[0] * value[0] + value[1] * value[1] + value[2] * value[2]).sqrt()
}

fn normalize(value: [f64; 3]) -> [f64; 3] {
    let length = length(value);
    if length <= 1e-9 || !length.is_finite() {
        [0.0; 3]
    } else {
        [value[0] / length, value[1] / length, value[2] / length]
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn finite3(value: [f64; 3]) -> bool {
    value.iter().all(|component| component.is_finite())
}

/// A projected screen point stored in the requested precision.
pub(super) trait QuadPoint: Copy + Send {
    fn from_f64(value: [f64; 3]) -> Self;
    fn to_f64(self) -> [f64; 3];
}

impl QuadPoint for [f64; 3] {
    #[inline]
    fn from_f64(value: [f64; 3]) -> Self {
        value
    }

    #[inline]
    fn to_f64(self) -> [f64; 3] {
        self
    }
}

impl QuadPoint for [f32; 3] {
    #[inline]
    fn from_f64(value: [f64; 3]) -> Self {
        value.map(|component| component as f32)
    }

    #[inline]
    fn to_f64(self) -> [f64; 3] {
        self.map(f64::from)
    }
}

/// An opaque or cutout quad, projected once and split into triangles per tile.
/// Colors and texture coordinates are stored compactly; the exact float values
/// are reconstructed when the quad is rasterized into a tile.
#[derive(Debug, Clone)]
pub(super) struct QuadRender<P> {
    /// Low two bits: depth plane (zero for vertex depths). Next two: sampling.
    pub(super) plane: u8,
    pub(super) points: [P; 4],
    pub(super) color: [u8; 4],
    pub(super) shade: f32,
    pub(super) ao: [u8; 4],
    pub(super) uvs: [[i16; 2]; 4],
    pub(super) texture: u16,
    pub(super) layer: RenderLayer,
}

/// One projected table whose point storage follows `RenderPrecision`.
pub(super) enum QuadTable {
    Planar(planar::Planar),
    Exact(Vec<QuadRender<[f64; 3]>>),
    Fast(Vec<QuadRender<[f32; 3]>>),
}

/// A translucent triangle. Only translucent geometry needs sorting, so this is
/// kept separate from the quad table.
#[derive(Debug, Clone)]
pub(super) struct Triangle {
    pub(super) sampling: Sampling,
    pub(super) large: bool,
    /// CPU geometry tag. The GPU always uses projected vertex depths.
    pub(super) plane: u8,
    /// Lossless camera-local positions or compact projected vertices.
    pub(super) points: [[f32; 3]; 3],
    pub(super) color: [u8; 4],
    pub(super) shade: f32,
    pub(super) ao: [u8; 3],
    pub(super) uvs: [[i16; 2]; 3],
    pub(super) texture: u16,
    /// The average depth is kept as f64 so the sort order is independent of the
    /// compact point representation.
    pub(super) depth_key: f64,
}

/// Reconstruct the per-vertex color exactly as the previous float path did.
pub(super) fn vertex_color(color: [u8; 4], shade: f32, ao: u8) -> [f32; 4] {
    let shade = f64::from(shade);
    let ao = f64::from(ambient_occlusion_level(ao));
    [
        (f64::from(color[0]) / 255.0 * shade * ao) as f32,
        (f64::from(color[1]) / 255.0 * shade * ao) as f32,
        (f64::from(color[2]) / 255.0 * shade * ao) as f32,
        f32::from(color[3]) / 255.0,
    ]
}

impl Triangle {
    /// Fixed record size used by the translucent spill files.
    pub(super) const RECORD_BYTES: usize = 76;

    /// Serialize one spill record, including its destination tile.
    pub(super) fn encode_record(&self, tile_index: u32) -> [u8; Self::RECORD_BYTES] {
        let mut out = [0u8; Self::RECORD_BYTES];
        out[0..4].copy_from_slice(&tile_index.to_le_bytes());
        let mut offset = 4;
        for point in &self.points {
            for value in point {
                out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
                offset += 4;
            }
        }
        out[offset..offset + 4].copy_from_slice(&self.color);
        offset += 4;
        out[offset..offset + 4].copy_from_slice(&self.shade.to_le_bytes());
        offset += 4;
        out[offset..offset + 3].copy_from_slice(&self.ao);
        offset += 3;
        for uv in &self.uvs {
            for value in uv {
                out[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
                offset += 2;
            }
        }
        out[offset..offset + 2].copy_from_slice(&self.texture.to_le_bytes());
        offset += 2;
        out[offset..offset + 8].copy_from_slice(&self.depth_key.to_le_bytes());
        offset += 8;
        debug_assert_eq!(offset, 73);
        out[offset] = self.plane;
        out[offset + 1] = u8::from(self.large);
        out[offset + 2] = self.sampling as u8;
        out
    }

    /// Parse a spill record. The remaining bytes are padding.
    pub(super) fn decode_record(bytes: &[u8]) -> (u32, Self) {
        assert_eq!(bytes.len(), Self::RECORD_BYTES);
        let tile_index = u32::from_le_bytes(bytes[0..4].try_into().expect("tile index"));
        let mut offset = 4;
        let mut points = [[0.0f32; 3]; 3];
        for point in &mut points {
            for value in point {
                *value = f32::from_le_bytes(
                    bytes[offset..offset + 4]
                        .try_into()
                        .expect("point component"),
                );
                offset += 4;
            }
        }
        let color = bytes[offset..offset + 4].try_into().expect("color");
        offset += 4;
        let shade = f32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("shade"));
        offset += 4;
        let ao = bytes[offset..offset + 3].try_into().expect("ao");
        offset += 3;
        let mut uvs = [[0i16; 2]; 3];
        for uv in &mut uvs {
            for value in uv {
                *value = i16::from_le_bytes(bytes[offset..offset + 2].try_into().expect("uv"));
                offset += 2;
            }
        }
        let texture = u16::from_le_bytes(bytes[offset..offset + 2].try_into().expect("texture"));
        offset += 2;
        let depth_key = f64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("depth"));
        (
            tile_index,
            Self {
                plane: bytes[73],
                large: bytes[74] != 0,
                sampling: Sampling::decode(bytes[75]),
                points,
                color,
                shade,
                ao,
                uvs,
                texture,
                depth_key,
            },
        )
    }

    /// Encode a depth-bucket record. The tile field is unused by the GPU
    /// translucent spill and kept for the shared record layout.
    #[cfg(feature = "gpu")]
    pub(super) fn encode_depth_record(&self) -> [u8; Self::RECORD_BYTES] {
        self.encode_record(0)
    }

    #[cfg(feature = "gpu")]
    pub(super) fn decode_depth_record(bytes: &[u8]) -> Self {
        Self::decode_record(bytes).1
    }

    #[cfg(test)]
    pub(super) fn for_test(depth_key: f64) -> Self {
        Self {
            large: false,
            sampling: Sampling::Regular,
            plane: 0,
            points: [[0.0; 3]; 3],
            color: [255; 4],
            shade: 1.0,
            ao: [3; 3],
            uvs: [[0; 2]; 3],
            texture: NO_TEXTURE,
            depth_key,
        }
    }

    /// Widen the stored components without interpreting the CPU geometry tag.
    pub(super) fn points_f64(&self) -> [[f64; 3]; 3] {
        self.points.map(|point| point.map(f64::from))
    }

    pub(super) fn colors(&self) -> [[f32; 4]; 3] {
        let first = vertex_color(self.color, self.shade, self.ao[0]);
        if self.ao[0] == self.ao[1] && self.ao[0] == self.ao[2] {
            return [first; 3];
        }
        [
            first,
            vertex_color(self.color, self.shade, self.ao[1]),
            vertex_color(self.color, self.shade, self.ao[2]),
        ]
    }

    pub(super) fn uvs(&self) -> [[f32; 2]; 3] {
        [
            decode_uv(self.uvs[0]),
            decode_uv(self.uvs[1]),
            decode_uv(self.uvs[2]),
        ]
    }
}

#[cfg(test)]
mod tests;
