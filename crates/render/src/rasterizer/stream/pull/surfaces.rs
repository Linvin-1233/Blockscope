use super::*;
use blockscope_mesh::SurfaceScratch;

impl Grid<'_> {
    // Levels change vertex heights but leave the six axis normals fixed.
    #[inline(always)]
    pub(super) fn covered(&self, p: Pos, kind: bool) -> bool {
        self.camera
            .forward()
            .into_iter()
            .enumerate()
            .all(|(axis, d)| {
                if d == 0. {
                    return true;
                }
                let mut q = p;
                q[axis] -= d.signum() as i64;
                self.lookup(q)
                    .is_some_and(|id| self.models[id].fluid == Some(kind))
            })
    }
}

// Only neighborhood-dependent cells need the page mesher. Cache its visible
// faces across adjacent packets, retaining their original submission order.
pub(super) struct Cache<'a> {
    scratch: Option<SurfaceScratch>,
    entries: Vec<(Pos, Vec<Face<'a>>, [u64; 3])>,
}

impl<'a> Cache<'a> {
    pub(super) fn new(g: &Grid) -> Result<Self, RenderError> {
        let scratch = g
            .surfaces
            .as_ref()
            .map(|c| c.scratch())
            .transpose()
            .map_err(|e| RenderError::invalid(e.to_string()))?;
        Ok(Self {
            scratch,
            entries: Vec::new(),
        })
    }

    pub(super) fn faces(&mut self, g: &Grid<'a>, p: Pos) -> (&[Face<'a>], [u64; 3]) {
        if self.entries.is_empty() {
            self.entries
                .resize_with(128, || ([i64::MIN; 3], Vec::new(), [0; 3]));
        }
        let index = (p[0] ^ (p[1] * 37) ^ (p[2] * 71)) as usize & 127;
        let (key, faces, rejected) = &mut self.entries[index];
        if *key == p {
            return (faces, *rejected);
        }
        *key = p;
        faces.clear();
        *rejected = [0; 3];
        let catalog = g.surfaces.as_ref().unwrap();
        let lookup = |pos: [i32; 3]| {
            let pos = pos.map(i64::from);
            if let [region] = g.scene.regions.as_slice() {
                blockscope_mesh::region_palette_id(region, pos).map(|i| [0, i])
            } else if let Some(address) = &g.address {
                address.cell(g, pos).map(|[r, i, _]| [r, i])
            } else {
                g.index.cell(pos).map(|(r, i)| [r as u32, i])
            }
        };
        let center = g.camera.project(p.map(|x| x as f64));
        for (q, positions, normal) in
            self.scratch
                .as_mut()
                .unwrap()
                .neighborhood_faces(catalog, p.map(|x| x as i32), lookup)
        {
            let Some(normal) = crate::rasterizer::project::visible_normal(
                &g.camera, normal, g.textures, q.texture,
            ) else {
                rejected[q.layer.index()] += 1;
                continue;
            };
            let shade = if q.shade {
                g.options.lighting.face_shade(normal)
            } else {
                1.
            };
            let vertices = positions.map(|v| std::array::from_fn(|j| v[j] - (p[j] & 15) as f32));
            let colors = q.ao.map(|ao| {
                vertex_color(
                    q.color,
                    shade,
                    if g.options.lighting == crate::LightingProfile::SimpleAoV1 {
                        ao
                    } else {
                        3
                    },
                )
            });
            let projected = positions.map(|v| {
                let pt = g.camera.project(std::array::from_fn(|j| {
                    (p[j] & !15) as f64 + f64::from(v[j])
                }));
                [pt[0] - center[0], pt[1] - center[1], 0.]
            });
            faces.push(Face {
                bounds: crate::rasterizer::geometry::quad_bounds(&projected),
                portal: g.textures.and_then(|t| t.portal_effect(q.texture)),
                vertices,
                uv: q.uvs.map(decode_uv),
                colors,
                texture: g
                    .textures
                    .filter(|_| q.texture != NO_TEXTURE)
                    .and_then(|t| Sampler::new(t, q.texture, g.options.texture_filter)),
                cutout: q.layer == RenderLayer::Cutout,
                glass: q.layer == RenderLayer::Translucent,
                cull: None,
                ao: false,
            });
        }
        (faces, *rejected)
    }
}
