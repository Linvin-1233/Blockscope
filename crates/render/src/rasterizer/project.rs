mod compact;
pub(crate) use compact::lossless_points;

use super::RenderStatistics;
use super::geometry::{bounds, dot3, misses_sample_grid};
use crate::camera::Camera;
use crate::{LightingProfile, RenderOptions, RenderPrecision};
use blockscope_material::{EntityTexturePass, TextureSet};
use blockscope_mesh::{
    BillboardMode, Mesh, MeshPage, NO_TEXTURE, RenderLayer, ambient_occlusion_level, decode_uv,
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
    if threads <= 1 || pages.len() <= 1 {
        let mut quads = Vec::new();
        let mut translucent = Vec::new();
        for page in pages {
            push_page_quads::<P>(
                page,
                camera,
                options,
                textures,
                statistics,
                &mut quads,
                &mut translucent,
            );
        }
        return (quads, translucent);
    }

    let workers = threads.clamp(1, pages.len());
    let chunk_size = pages.len().div_ceil(workers);
    let chunk_results: Vec<(Vec<QuadRender<P>>, Vec<Triangle>, RenderStatistics)> =
        std::thread::scope(|scope| {
            let handles: Vec<_> = pages
                .chunks(chunk_size)
                .map(|chunk| {
                    scope.spawn(move || {
                        let mut local_quads = Vec::new();
                        let mut local_translucent = Vec::new();
                        let mut local_stats = RenderStatistics::default();
                        for page in chunk {
                            push_page_quads::<P>(
                                page,
                                camera,
                                options,
                                textures,
                                &mut local_stats,
                                &mut local_quads,
                                &mut local_translucent,
                            );
                        }
                        (local_quads, local_translucent, local_stats)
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

pub(super) fn push_page_quads<P: QuadPoint>(
    page: &MeshPage,
    camera: &Camera,
    options: &RenderOptions,
    textures: Option<&TextureSet>,
    statistics: &mut RenderStatistics,
    quads: &mut Vec<QuadRender<P>>,
    translucent: &mut Vec<Triangle>,
) {
    for quad in &page.quads {
        let Some((world, normal)) = visible_quad(page, quad, camera, textures) else {
            statistics.culled_backfaces += 1;
            continue;
        };
        let pass = textures.and_then(|textures| textures.entity_texture_pass(quad.texture));

        let mut projected = [[0.0f64; 3]; 4];
        for (index, position) in world.iter().enumerate() {
            projected[index] = camera.project(*position);
        }

        let shade = if quad.shade {
            options.lighting.face_shade(normal)
        } else {
            1.0
        };
        let color = quad.color;
        let ao = match options.lighting {
            LightingProfile::FlatV1 => [3u8; 4],
            LightingProfile::SimpleAoV1 => quad.ao,
        };
        let uvs = quad.uvs();
        let texture = quad.texture;
        let layer = quad.layer;
        let shared_projection = pass.is_some() || layer == RenderLayer::Translucent;
        let local = if shared_projection && options.precision == RenderPrecision::Exact {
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
        let mut keep = false;

        for indices in [[0usize, 1, 2], [0, 2, 3]] {
            let points = indices.map(|i| raster_points[i]);
            let bbox = bounds(&points);
            if bbox[0] > bbox[2] || bbox[1] > bbox[3] {
                continue;
            }

            match layer {
                RenderLayer::Opaque => statistics.opaque_triangles += 1,
                RenderLayer::Cutout => statistics.cutout_triangles += 1,
                RenderLayer::Translucent => statistics.translucent_triangles += 1,
            }
            if texture != NO_TEXTURE {
                statistics.textured_triangles += 1;
            }
            statistics.triangles += 1;

            // Statistics count projected geometry, including subpixel misses.
            if misses_sample_grid(&points, bbox) {
                continue;
            }
            keep = true;
            if layer == RenderLayer::Translucent {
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
                    plane,
                    points,
                    color,
                    shade,
                    ao: [ao[indices[0]], ao[indices[1]], ao[indices[2]]],
                    uvs: [uvs[indices[0]], uvs[indices[1]], uvs[indices[2]]],
                    texture,
                    depth_key,
                });
            }
        }

        if keep && layer != RenderLayer::Translucent {
            if pass.is_some() {
                projected = raster_points;
            }
            let plane = crate::depth::Plane::pack(&world, camera, &mut projected);
            quads.push(QuadRender {
                plane,
                points: projected.map(P::from_f64),
                color,
                shade,
                ao,
                uvs,
                texture,
                layer,
            });
        }
    }
}

pub(crate) fn eye_sort_depth(projected: &[[f64; 3]; 4]) -> f64 {
    projected.iter().map(|pos| pos[2]).sum::<f64>() / 4.0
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
) {
    for quad in &page.quads {
        if quad.layer != RenderLayer::Translucent {
            continue;
        }

        let Some((world, normal)) = visible_quad(page, quad, camera, None) else {
            statistics.culled_backfaces += 1;
            continue;
        };

        let mut projected = [[0.0f64; 3]; 4];
        for (index, position) in world.iter().enumerate() {
            projected[index] = camera.project(*position);
        }

        let shade = if quad.shade {
            options.lighting.face_shade(normal)
        } else {
            1.0
        };
        let color = quad.color;
        let ao = match options.lighting {
            LightingProfile::FlatV1 => [3u8; 4],
            LightingProfile::SimpleAoV1 => quad.ao,
        };
        let uvs = quad.uvs();

        for indices in [[0usize, 1, 2], [0, 2, 3]] {
            let points = [
                projected[indices[0]],
                projected[indices[1]],
                projected[indices[2]],
            ];
            let bbox = bounds(&points);
            if bbox[0] > bbox[2] || bbox[1] > bbox[3] {
                continue;
            }

            statistics.translucent_triangles += 1;
            if quad.texture != NO_TEXTURE {
                statistics.textured_triangles += 1;
            }
            statistics.triangles += 1;
            let depth_key = (points[0][2] + points[1][2] + points[2][2]) / 3.0;
            translucent.push(Triangle {
                plane: 0,
                points: points.map(|point| point.map(|value| value as f32)),
                color,
                shade,
                ao: [ao[indices[0]], ao[indices[1]], ao[indices[2]]],
                uvs: [uvs[indices[0]], uvs[indices[1]], uvs[indices[2]]],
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

    // Billboard orientation (including degenerate fallbacks) determines its normal.
    let (world, normal) = quad_world_positions(page, quad, camera);
    let normal = visible_normal(camera, normal, textures, quad.texture)?;
    Some((world, normal))
}

fn world_positions(page: &MeshPage, quad: &blockscope_mesh::Quad) -> [[f64; 3]; 4] {
    page.quad_positions(quad).map(|position| {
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
    /// Zero for vertex depths, otherwise the packed world-plane tag.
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
    Exact(Vec<QuadRender<[f64; 3]>>),
    Fast(Vec<QuadRender<[f32; 3]>>),
}

/// A translucent triangle. Only translucent geometry needs sorting, so this is
/// kept separate from the quad table.
#[derive(Debug, Clone)]
pub(super) struct Triangle {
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
        [
            vertex_color(self.color, self.shade, self.ao[0]),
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
mod tests {
    use super::{QuadRender, Triangle};

    #[test]
    fn translucent_triangle_stays_compact() {
        // Twelve million retained triangles are the dominant textured path
        // cost; keep a regression from silently widening this struct.
        assert!(std::mem::size_of::<Triangle>() <= 72);
    }

    #[test]
    fn fast_quad_table_is_compact() {
        assert_eq!(std::mem::size_of::<QuadRender<[f64; 3]>>(), 128);
        assert_eq!(std::mem::size_of::<QuadRender<[f32; 3]>>(), 80);
    }

    #[test]
    fn billboard_quads_are_kept_and_face_the_camera() {
        use crate::{RenderOptions, RenderPrecision};
        use blockscope_mesh::{BillboardMode, MeshPage, Quad, RenderLayer, Vertex};
        use blockscope_scene::Bounds;

        let page = MeshPage {
            origin: [0, 0, 0],
            quads: vec![
                Quad::new(
                    [
                        Vertex {
                            position: [-0.5, -0.5, 0.0],
                            uv: [0, 0],
                        },
                        Vertex {
                            position: [0.5, -0.5, 0.0],
                            uv: [4096, 0],
                        },
                        Vertex {
                            position: [0.5, 0.5, 0.0],
                            uv: [4096, 4096],
                        },
                        Vertex {
                            position: [-0.5, 0.5, 0.0],
                            uv: [0, 4096],
                        },
                    ],
                    [0.0, 0.0, 1.0],
                    [255; 4],
                    [3; 4],
                    blockscope_mesh::NO_TEXTURE,
                    RenderLayer::Opaque,
                    false,
                    &mut Vec::new(),
                    &mut Vec::new(),
                )
                .with_billboard(BillboardMode::Center),
            ],
            float_positions: Vec::new(),
            float_normals: Vec::new(),
            instances: Vec::new(),
        };
        let camera = crate::Camera::new(
            &Bounds {
                min: [-4, -4, -4],
                max_exclusive: [4, 4, 4],
            },
            &RenderOptions {
                yaw: 0.0,
                elevation: 0.0,
                supersample: 1,
                width: 64,
                height: 64,
                precision: RenderPrecision::Exact,
                ..Default::default()
            },
        )
        .unwrap();
        let mut stats = crate::RenderStatistics::default();
        let (quads, _) = super::project_pages(
            &[page],
            &camera,
            &RenderOptions {
                yaw: 0.0,
                elevation: 0.0,
                supersample: 1,
                width: 64,
                height: 64,
                precision: RenderPrecision::Exact,
                ..Default::default()
            },
            None,
            &mut stats,
            1,
        );
        assert_eq!(
            match quads {
                super::QuadTable::Exact(quads) => quads.len(),
                super::QuadTable::Fast(quads) => quads.len(),
            },
            1
        );
        assert_eq!(stats.culled_backfaces, 0);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn depth_record_round_trips() {
        let triangle = Triangle::for_test(1.25);
        let record = triangle.encode_depth_record();
        let decoded = Triangle::decode_depth_record(&record);

        assert_eq!(decoded.depth_key, triangle.depth_key);
        assert_eq!(decoded.points, triangle.points);
        assert_eq!(decoded.color, triangle.color);
        assert_eq!(decoded.shade, triangle.shade);
        assert_eq!(decoded.ao, triangle.ao);
        assert_eq!(decoded.uvs, triangle.uvs);
        assert_eq!(decoded.texture, triangle.texture);
    }
}
