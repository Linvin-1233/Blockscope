//! Entity and text surfaces share DDA's per-sample depth and transparency resolve.
use super::{
    budget::Budget,
    hit::{Order, Sample},
};
use crate::rasterizer::{
    project::{eye_sort_depth, lossless_points},
    quad_bounds, quad_misses_sample_grid,
};
use crate::{Camera, RenderOptions, RenderPrecision};
use blockscope_material::{EntityTexturePass, TextureSet};
use blockscope_mesh::{MeshError, MeshPage, Quad};

struct Surface {
    quad: Quad,
    plane: u8,
    projected: [[f64; 3]; 4],
    normal: [f32; 3],
    order: Order,
    eye_order_depth: f64,
}
pub(super) struct Supplement {
    surfaces: Vec<Surface>,
    bins: Vec<Vec<usize>>,
    columns: usize,
    tile_size: usize,
}
impl Supplement {
    pub fn new(
        pages: &[MeshPage],
        camera: &Camera,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
        budget: &mut Budget,
    ) -> Result<Self, MeshError> {
        let w = options.internal_width() as usize;
        let h = options.internal_height() as usize;
        let tile_size = w.max(h).div_ceil(256).next_power_of_two();
        let columns = w.div_ceil(tile_size);
        let count = columns
            .checked_mul(h.div_ceil(tile_size))
            .ok_or_else(super::budget::limit)?;
        let mut out = Self {
            surfaces: vec![],
            bins: vec![],
            columns,
            tile_size,
        };
        for (pi, page) in pages.iter().enumerate() {
            for (qi, quad) in page.quads.iter().enumerate() {
                let (world, normal) =
                    crate::rasterizer::project::quad_world_positions(page, quad, camera);
                let pass = textures.and_then(|set| set.entity_texture_pass(quad.texture));
                if world.iter().flatten().any(|v| !v.is_finite())
                    || normal.iter().any(|v| !v.is_finite())
                {
                    return Err(MeshError::coordinate("nonfinite supplemental geometry"));
                }
                if pass.is_none_or(EntityTexturePass::culls_backfaces)
                    && normal
                        .iter()
                        .zip(camera.forward())
                        .map(|(a, b)| f64::from(*a) * b)
                        .sum::<f64>()
                        >= 0.0
                {
                    continue;
                }
                let mut projected = world.map(|p| camera.project(p));
                let eye_order_depth = if matches!(pass, Some(EntityTexturePass::DragonEyes { .. }))
                {
                    eye_sort_depth(&projected)
                } else {
                    0.0
                };
                if pass.is_some()
                    && (options.precision == RenderPrecision::Fast
                        || lossless_points(world, camera).is_none())
                {
                    projected = projected.map(|point| point.map(|value| f64::from(value as f32)));
                }
                let bbox @ [xmin, ymin, xmax, ymax] = quad_bounds(&projected);
                if xmax < 0.
                    || ymax < 0.
                    || xmin >= w as f64
                    || ymin >= h as f64
                    || quad_misses_sample_grid(&projected, bbox, tile_size)
                {
                    continue;
                }
                if out.bins.is_empty() {
                    budget.reserve(&mut out.bins, count)?;
                    out.bins.resize_with(count, Vec::new);
                }
                let x0 = xmin.floor().max(0.0) as usize / tile_size;
                let x1 = (xmax.ceil().max(0.0) as usize).min(w - 1) / tile_size;
                let y0 = ymin.floor().max(0.0) as usize / tile_size;
                let y1 = (ymax.ceil().max(0.0) as usize).min(h - 1) / tile_size;
                let index = out.surfaces.len();
                let plane = crate::depth::Plane::pack(&world, camera, &mut projected);
                let order: Order = ([i32::MAX; 3], pi as u32, 0, qi, 0);
                budget.push(
                    &mut out.surfaces,
                    Surface {
                        quad: quad.clone(),
                        plane,
                        projected,
                        normal,
                        order,
                        eye_order_depth,
                    },
                )?;
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        budget.push(&mut out.bins[y * columns + x], index)?;
                    }
                }
            }
        }
        Ok(out)
    }
    pub fn hits(
        &self,
        sample: &Sample<'_>,
        x: u32,
        y: u32,
        mut emit: impl FnMut(super::hit::Hit) -> Result<(), MeshError>,
    ) -> Result<(), MeshError> {
        if self.bins.is_empty() {
            return Ok(());
        }
        for &i in
            &self.bins[y as usize / self.tile_size * self.columns + x as usize / self.tile_size]
        {
            let s = &self.surfaces[i];
            for hit in sample
                .hit_projected(
                    s.order,
                    &s.quad,
                    s.projected,
                    s.normal,
                    s.eye_order_depth,
                    |_| crate::depth::Plane::unpack(s.plane, &s.projected),
                )
                .into_iter()
                .flatten()
            {
                emit(hit)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dda::{DdaLimits, DdaRenderer, render::Worker};
    use crate::{RenderBackend, RenderOptions};
    use blockscope_mesh::{ColorBlockCatalog, NO_TEXTURE, RenderLayer, Vertex};
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene};
    use std::sync::Mutex;
    fn page(z: f32, alpha: u8) -> MeshPage {
        let mut p = MeshPage {
            origin: [0; 3],
            quads: vec![],
            float_positions: vec![],
            float_normals: vec![],
            instances: vec![],
        };
        p.quads.push(Quad::new(
            [[0.0, 0.0, z], [1.0, 0.0, z], [1.0, 1.0, z], [0.0, 1.0, z]].map(|position| Vertex {
                position,
                uv: [0; 2],
            }),
            [0.0, 0.0, 1.0],
            [255, 0, 0, alpha],
            [3; 4],
            NO_TEXTURE,
            if alpha == 255 {
                RenderLayer::Opaque
            } else {
                RenderLayer::Translucent
            },
            false,
            &mut p.float_positions,
            &mut p.float_normals,
        ));
        p
    }
    #[test]
    fn subpixel_supplements_need_no_bins_but_a_supersampled_edge_still_hits() {
        for width in [64, 512] {
            let bounds = blockscope_scene::Bounds {
                min: [0; 3],
                max_exclusive: [i64::from(width) * 4, i64::from(width) * 4, 1],
            };
            let mut o = RenderOptions {
                width,
                height: width,
                padding: 0.,
                supersample: 1,
                yaw: 0.,
                elevation: 0.,
                backend: RenderBackend::Cpu,
                ..Default::default()
            };
            let pages = [page(1., 255)];
            // The face spans [0, 0.25] from the bottom-left corner, between samples.
            let camera = Camera::new(&bounds, &o).unwrap();
            let mut zero = Budget::new(Some(0));
            let _ = Supplement::new(&pages, &camera, &o, None, &mut zero).unwrap();
            assert_eq!(zero.peak(), 0);

            // With double sampling its far corner is exactly a sample center.
            o.supersample = 2;
            let camera = Camera::new(&bounds, &o).unwrap();
            let geometry =
                Supplement::new(&pages, &camera, &o, None, &mut Budget::new(None)).unwrap();
            let y = o.internal_height() - 1;
            let sample = Sample {
                camera: &camera,
                options: &o,
                textures: None,
                xy: [0.5, f64::from(y) + 0.5],
            };
            let mut hits = Vec::new();
            geometry
                .hits(&sample, 0, y, |hit| {
                    hits.push(hit);
                    Ok(())
                })
                .unwrap();
            assert_eq!(hits.len(), 1);
            assert!(hits[0].opaque);
        }
    }

    #[test]
    fn supplemental_faces_share_block_occlusion_and_transparency() {
        let scene = Scene::new(
            Default::default(),
            vec![Region {
                name: "one".into(),
                origin: [0; 3],
                size: [1; 3],
                data_version: 3700,
                palette: vec![BlockStateKey::simple("minecraft:stone")],
                states: PackedIndices::from_values(2, &[0]).unwrap(),
                entities: vec![],
                block_entities: vec![],
                pending_block_tick_count: 0,
                pending_fluid_tick_count: 0,
            }],
            vec![],
        )
        .unwrap();
        let o = RenderOptions {
            width: 33,
            height: 33,
            supersample: 1,
            yaw: 0.0,
            elevation: 0.0,
            threads: 1,
            backend: RenderBackend::Cpu,
            lighting: crate::LightingProfile::FlatV1,
            ..Default::default()
        };
        let sample = |pages: &[MeshPage]| {
            let r = DdaRenderer::new_with_supplement(
                &scene,
                &ColorBlockCatalog::default(),
                None,
                &o,
                DdaLimits::default(),
                pages,
            )
            .unwrap();
            let b = Mutex::new(r.budget.clone());
            Worker::new(&r, &b).unwrap().sample(&r, 16, 16, &b).unwrap()
        };
        let original = sample(&[]);
        assert_ne!(original, [0; 4]);
        assert_eq!(sample(&[page(1.0, 128)]), original, "coplanar supplement");
        assert_ne!(
            sample(&[page(1.0 + f32::EPSILON, 128)]),
            original,
            "nearer supplement"
        );
        assert_eq!(
            sample(&[page(-1.0, 255)]),
            original,
            "behind block must be hidden"
        );
        let red = sample(&[page(2.0, 255)]);
        assert!(red[0] > 0 && red[1] == 0 && red[2] == 0);
        let blended = sample(&[page(2.0, 128)]);
        assert_ne!(blended, red);
        assert_ne!(blended, original);
        assert_eq!(blended[3], 255);
    }
}
