use super::*;
use blockscope_mesh::SurfaceScratch;

// Only neighborhood-dependent cells need the page mesher. Cache its visible
// faces across adjacent packets, retaining their original submission order.
pub(super) struct Cache<'a> {
    scratch: Option<SurfaceScratch>,
    entries: Vec<(Pos, Vec<Face<'a>>, [u64; 3])>,
    water: Vec<(Pos, Vec<Face<'a>>, [u64; 3])>,
}

impl<'a> Cache<'a> {
    // Water depends on the four adjacent columns, the diagonals used
    // for corner heights, and the block below. A flowing level needs
    // the position cache; sources share geometry across model types.
    pub(super) fn water_key(g: &Grid, p: Pos) -> Option<usize> {
        let mut key = 1;
        let mut column = |[x, y, z]: Pos| {
            let q = [p[0] + x, p[1] + y, p[2] + z];
            let m = g.lookup(q).map(|id| &g.models[id]);
            if m.is_some_and(|m| m.pure_water == Some(true)) {
                return None;
            }
            let wet = m.is_some_and(|m| m.waterlogged);
            let full = wet
                && y == 0
                && g.lookup([q[0], q[1] + 1, q[2]]).is_some_and(|id| {
                    let m = &g.models[id];
                    m.waterlogged || m.pure_water == Some(true)
                });
            key = key * 4
                + if wet {
                    2 + usize::from(full)
                } else {
                    usize::from(m.is_some_and(|m| m.solid))
                };
            Some(wet)
        };
        column([0, -1, 0])?;
        let full = column([0, 1, 0])?;
        let mut adjacent = false;
        for d in [[-1, 0, 0], [1, 0, 0], [0, 0, -1], [0, 0, 1]] {
            adjacent |= column(d)?;
        }
        if adjacent && !full {
            for d in [[-1, 0, -1], [1, 0, -1], [-1, 0, 1], [1, 0, 1]] {
                column(d)?;
            }
        }
        Some(key)
    }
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
            water: Vec::new(),
        })
    }

    pub(super) fn faces(
        &mut self,
        g: &Grid<'a>,
        p: Pos,
        shell: Option<usize>,
    ) -> (&[Face<'a>], [u64; 3]) {
        // Page-local Y determines the rounding of corner heights.
        let (entries, tag) = if let Some(edges) = shell {
            (&mut self.water, [edges as i64, p[1] & 15, 0])
        } else {
            (&mut self.entries, p)
        };
        if entries.is_empty() {
            entries.resize_with(128, || ([i64::MIN; 3], Vec::new(), [0; 3]));
        }
        let index = (tag[0] ^ (tag[1] * 37) ^ (tag[2] * 71)) as usize & 127;
        let (key, faces, rejected) = &mut entries[index];
        if *key == tag {
            return (faces, *rejected);
        }
        *key = tag;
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
        let push = |(q, positions, normal): (&blockscope_mesh::Quad, [[f32; 3]; 4], [f32; 3])| {
            let Some(normal) = crate::rasterizer::project::visible_normal(
                &g.camera, normal, g.textures, q.texture,
            ) else {
                rejected[q.layer.index()] += 1;
                return;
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
        };
        let world = p.map(|x| x as i32);
        let scratch = self.scratch.as_mut().unwrap();
        if shell.is_some() || g.lookup(p).is_some_and(|id| g.models[id].waterlogged) {
            scratch.water_layer(catalog, world, lookup).for_each(push);
        } else {
            scratch.faces(catalog, world, lookup).for_each(push);
        }
        (faces, *rejected)
    }
}
