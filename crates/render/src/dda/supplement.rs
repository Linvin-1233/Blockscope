//! Entity and text surfaces share DDA's per-sample depth and transparency resolve.
use super::{
    budget::Budget,
    hit::{Order, Sample},
};
use crate::{Camera, RenderOptions};
use blockscope_mesh::{MeshError, MeshPage, Quad};

struct Surface {
    quad: Quad,
    projected: [[f64; 3]; 4],
    normal: [f32; 3],
    order: Order,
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
        budget: &mut Budget,
    ) -> Result<Self, MeshError> {
        let w = options.internal_width() as usize;
        let h = options.internal_height() as usize;
        let tile_size = w.max(h).div_ceil(256).next_power_of_two();
        let columns = w.div_ceil(tile_size);
        let count = columns
            .checked_mul(h.div_ceil(tile_size))
            .ok_or_else(super::budget::limit)?;
        let mut bins = Vec::new();
        if !pages.is_empty() {
            budget.reserve(&mut bins, count)?;
            bins.resize_with(count, Vec::new);
        }
        let mut out = Self {
            surfaces: vec![],
            bins,
            columns,
            tile_size,
        };
        for (pi, page) in pages.iter().enumerate() {
            for (qi, quad) in page.quads.iter().enumerate() {
                let (world, normal) =
                    crate::rasterizer::project::quad_world_positions(page, quad, camera);
                if world.iter().flatten().any(|v| !v.is_finite())
                    || normal.iter().any(|v| !v.is_finite())
                {
                    return Err(MeshError::coordinate("nonfinite supplemental geometry"));
                }
                if normal
                    .iter()
                    .zip(camera.forward())
                    .map(|(a, b)| f64::from(*a) * b)
                    .sum::<f64>()
                    >= 0.0
                {
                    continue;
                }
                let projected = world.map(|p| camera.project(p));
                let mut lo = [f64::INFINITY; 2];
                let mut hi = [f64::NEG_INFINITY; 2];
                for p in projected {
                    for a in 0..2 {
                        lo[a] = lo[a].min(p[a]);
                        hi[a] = hi[a].max(p[a]);
                    }
                }
                if hi[0] < 0.0 || hi[1] < 0.0 || lo[0] >= w as f64 || lo[1] >= h as f64 {
                    continue;
                }
                let x0 = lo[0].floor().max(0.0) as usize / tile_size;
                let x1 = (hi[0].ceil().max(0.0) as usize).min(w - 1) / tile_size;
                let y0 = lo[1].floor().max(0.0) as usize / tile_size;
                let y1 = (hi[1].ceil().max(0.0) as usize).min(h - 1) / tile_size;
                let index = out.surfaces.len();
                let order: Order = ([i32::MAX; 3], pi as u32, 0, qi, 0);
                budget.push(
                    &mut out.surfaces,
                    Surface {
                        quad: quad.clone(),
                        projected,
                        normal,
                        order,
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
                .hit_projected(s.order, &s.quad, s.projected, s.normal)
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
