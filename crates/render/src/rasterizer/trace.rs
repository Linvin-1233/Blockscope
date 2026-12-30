//! Test-only replay of CPU sample coverage, interpolants and sort keys.
use super::project::vertex_color;
use super::tile::{TileBuffer, TileCounters};
use crate::{Camera, LightingProfile, RenderOptions};
use blockscope_material::TextureSet;
use blockscope_mesh::{Mesh, NO_TEXTURE, RenderLayer, decode_uv};

#[derive(Clone, Debug)]
pub(crate) struct Fragment {
    pub id: (usize, usize, usize),
    pub depth: f64,
    pub key: f64,
    pub rgba: [f32; 4],
    pub solid: bool,
    pub diagonal: bool,
}

// Reuse the actual CPU interpolator at a single pixel. Capture source colors
// before blending by temporarily treating the transparent layer as depth-writing.
pub(crate) fn fragments(
    mesh: &Mesh,
    c: &Camera,
    o: &RenderOptions,
    textures: Option<&TextureSet>,
    x: u32,
    y: u32,
    round: bool,
) -> Vec<Fragment> {
    let mut hits = vec![];
    for (pi, page) in mesh.pages.iter().enumerate() {
        for (qi, q) in page.quads.iter().enumerate() {
            let n = q.normal(page);
            if (0..3).map(|i| n[i] as f64 * c.forward()[i]).sum::<f64>() >= 0. {
                continue;
            }
            let p = q
                .positions(page)
                .map(|v| c.project(std::array::from_fn(|i| v[i] as f64 + page.origin[i] as f64)));
            let shade = if q.shade {
                o.lighting.face_shade(n)
            } else {
                1.
            };
            let solid = q.layer != RenderLayer::Translucent;
            for (ti, ix) in [[0, 1, 2], [0, 2, 3]].into_iter().enumerate() {
                let mut pts = ix.map(|i| p[i]);
                let key = (pts[0][2] + pts[1][2] + pts[2][2]) / 3.;
                if round && !solid {
                    pts = pts.map(|v| v.map(|x| x as f32 as f64));
                }
                let colors = ix.map(|i| {
                    vertex_color(
                        q.color,
                        shade,
                        if o.lighting == LightingProfile::FlatV1 {
                            3
                        } else {
                            q.ao[i]
                        },
                    )
                });
                let uv = ix.map(|i| decode_uv(q.uvs[i]));
                let mut rgba = [[0.; 4]];
                let mut depths = [f64::INFINITY];
                let mut counters = TileCounters::default();
                let mut buffer = TileBuffer {
                    camera: c,
                    x0: x,
                    y0: y,
                    width: 1,
                    height: 1,
                    colors: &mut rgba,
                    depths: &mut depths,
                    counters: &mut counters,
                    textures,
                    filter: o.texture_filter,
                };
                let layer = if solid { q.layer } else { RenderLayer::Opaque };
                let world = q
                    .positions(page)
                    .map(|v| std::array::from_fn(|i| v[i] as f64 + page.origin[i] as f64));
                let plane = if solid {
                    crate::depth::Plane::through(&world, c)
                } else {
                    crate::depth::Plane::through(&ix.map(|i| world[i]), c)
                };
                if q.texture == NO_TEXTURE {
                    buffer.rasterize_triangle::<false>(
                        &pts,
                        &colors,
                        &uv,
                        q.texture,
                        layer,
                        plane,
                        super::project::Sampling::for_quad(q, c),
                    );
                } else {
                    buffer.rasterize_triangle::<true>(
                        &pts,
                        &colors,
                        &uv,
                        q.texture,
                        layer,
                        plane,
                        super::project::Sampling::for_quad(q, c),
                    );
                }
                if depths[0].is_finite() {
                    hits.push(Fragment {
                        diagonal: ti == 0
                            && super::geometry::edge(
                                pts[0],
                                pts[2],
                                [x as f64 + 0.5, y as f64 + 0.5, 0.],
                            ) == 0.,
                        id: (pi, qi, ti),
                        depth: depths[0],
                        key,
                        rgba: rgba[0],
                        solid,
                    });
                }
            }
        }
    }
    hits
}
