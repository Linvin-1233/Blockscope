use super::index::Pos;
use crate::rasterizer::{blend, blend_additive, open_edge};
use crate::{Camera, LightingProfile, RenderOptions};
use blockscope_material::{EntityTexturePass, TextureSet};
use blockscope_mesh::{NO_TEXTURE, Quad, RenderLayer, decode_uv};

pub(super) type Order = (Pos, u32, u16, usize, u8);

#[derive(Clone, Copy, Debug)]
pub(super) struct Hit {
    pub depth: f64,
    pub order: Order,
    pub rgba: [f32; 4],
    pub opaque: bool,
    pass: Option<EntityTexturePass>,
    blend_depth: f64,
    #[cfg(test)]
    pub uv: [f32; 2],
}

fn accepted(layer: RenderLayer, alpha: f32) -> bool {
    layer != RenderLayer::Cutout || alpha >= 0.5
}

pub(super) struct Sample<'a> {
    pub camera: &'a Camera,
    pub options: &'a RenderOptions,
    pub textures: Option<&'a TextureSet>,
    pub xy: [f64; 2],
}

fn edge(a: [f64; 3], b: [f64; 3], x: f64, y: f64) -> f64 {
    (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
}
impl Sample<'_> {
    pub fn hit(
        &self,
        order: Order,
        quad: &Quad,
        pos: [[f32; 3]; 4],
        normal: [f32; 3],
    ) -> [Option<Hit>; 2] {
        let hits = [None; 2];
        let forward = self.camera.forward();
        if (0..3).map(|i| normal[i] as f64 * forward[i]).sum::<f64>() >= 0. {
            return hits;
        }
        let world =
            pos.map(|v| std::array::from_fn(|i| f64::from(order.0[i]) * 16. + f64::from(v[i])));
        let projected = world.map(|p| self.camera.project(p));
        self.hit_projected(order, quad, projected, normal, 0.0, |ix| {
            crate::depth::Plane::through(&ix.map(|i| world[i]), self.camera)
        })
    }

    pub(super) fn hit_projected(
        &self,
        mut order: Order,
        quad: &Quad,
        projected: [[f64; 3]; 4],
        normal: [f32; 3],
        eye_order_depth: f64,
        plane_for: impl Fn([usize; 3]) -> Option<crate::depth::Plane>,
    ) -> [Option<Hit>; 2] {
        let mut hits = [None; 2];
        let [x, y] = self.xy;
        let textures = self.textures.filter(|_| quad.texture != NO_TEXTURE);
        let pass = textures.and_then(|set| set.entity_texture_pass(quad.texture));
        for (tri, ix) in [[0, 1, 2], [0, 2, 3]].into_iter().enumerate() {
            let [a, b, c] = ix.map(|i| projected[i]);
            let area = edge(a, b, c[0], c[1]);
            if area.abs() < 1e-12 {
                continue;
            }
            let e = [edge(b, c, x, y), edge(c, a, x, y), edge(a, b, x, y)];
            if e.iter().any(|v| if area > 0. { *v < 0. } else { *v > 0. }) {
                continue;
            }
            if pass.is_some()
                && [(b, c), (c, a), (a, b)]
                    .into_iter()
                    .zip(e)
                    .any(|((a, b), weight)| weight == 0.0 && open_edge(a, b, area > 0.0))
            {
                continue;
            }
            let inv = 1. / area;
            let w = e.map(|v| v * inv);
            let depth = plane_for(ix).map_or_else(
                || w[0] * a[2] + w[1] * b[2] + w[2] * c[2],
                |plane| plane.depth(self.camera, self.xy),
            );
            let interp =
                |v: [f32; 3]| (w[0] * v[0] as f64 + w[1] * v[1] as f64 + w[2] * v[2] as f64) as f32;
            let uv = std::array::from_fn(|axis| interp(ix.map(|i| decode_uv(quad.uvs[i])[axis])));
            let portal = textures
                .filter(|set| set.has_effects())
                .and_then(|set| set.portal_effect(quad.texture));
            let filter = self.options.texture_filter;
            let rgba = if let Some(effect) = portal {
                self.camera.sample_portal(effect, self.xy, filter)
            } else {
                let shade = if quad.shade {
                    self.options.lighting.face_shade(normal)
                } else {
                    1.
                };
                let weight = |j: usize| {
                    let ao = if self.options.lighting == LightingProfile::FlatV1 {
                        1.
                    } else {
                        quad.ambient_occlusion(ix[j])
                    };
                    let base = quad.color;
                    let mut color =
                        base.map(|v| (v as f64 / 255. * shade as f64 * ao as f64) as f32);
                    color[3] = base[3] as f32 / 255.;
                    color
                };
                let colors = [weight(0), weight(1), weight(2)];
                let mut rgba = std::array::from_fn(|j| interp(colors.map(|c| c[j])));
                if let (Some(pass), Some(textures)) = (pass, textures) {
                    let Some(fragment) = pass.sample(textures, quad.texture, uv, filter, rgba)
                    else {
                        continue;
                    };
                    rgba = fragment;
                } else if let Some(t) = textures.and_then(|s| s.sample(quad.texture, uv, filter)) {
                    for (ch, texel) in rgba.iter_mut().zip(t) {
                        *ch *= texel;
                    }
                }
                rgba
            };
            if pass.is_none() && !accepted(quad.layer, rgba[3]) {
                continue;
            }
            order.4 = tri as u8;
            hits[tri] = Some(Hit {
                depth,
                order,
                rgba,
                opaque: portal.is_some() || quad.layer != RenderLayer::Translucent,
                pass,
                blend_depth: if matches!(pass, Some(EntityTexturePass::DragonEyes { .. })) {
                    eye_order_depth
                } else {
                    depth
                },
                #[cfg(test)]
                uv,
            });
            // A folded quad can have two distinct depths. Only the 0-2 edge is shared.
            if tri == 0 && e[1] == 0. {
                break;
            }
        }
        hits
    }
}

pub(super) fn resolve(hits: &mut Vec<Hit>, background: [f32; 4]) -> [u8; 4] {
    if hits.iter().any(|hit| hit.pass.is_some()) {
        return resolve_entity_passes(hits, background);
    }
    hits.sort_unstable_by(|a, b| {
        a.depth
            .total_cmp(&b.depth)
            .then_with(|| b.opaque.cmp(&a.opaque))
            .then_with(|| {
                if a.opaque {
                    a.order.cmp(&b.order)
                } else {
                    b.order.cmp(&a.order)
                }
            })
    });
    if let Some(i) = hits.iter().position(|h| h.opaque) {
        hits.truncate(i + 1);
    }
    let mut rem = 1f64;
    let mut rgb = [0.; 3];
    let mut alpha = 0.;
    for layer in hits
        .iter()
        .map(|h| h.rgba)
        .chain((!hits.last().is_some_and(|h| h.opaque)).then_some(background))
    {
        let opacity = f64::from(layer[3]).clamp(0., 1.);
        let weight = rem * opacity;
        for i in 0..3 {
            rgb[i] += weight * f64::from(layer[i]);
        }
        alpha += weight;
        rem *= 1. - opacity;
        if rem == 0. {
            break;
        }
    }
    let a = (alpha * 255.).round() as u8;
    if a == 0 {
        return [0; 4];
    }
    let [r, g, b] = rgb.map(|v| ((v / alpha).clamp(0., 1.) * 255.).round() as u8);
    [r, g, b, a]
}

fn resolve_entity_passes(hits: &mut [Hit], background: [f32; 4]) -> [u8; 4] {
    hits.sort_unstable_by(|a, b| {
        b.opaque
            .cmp(&a.opaque)
            .then_with(|| a.blend_depth.total_cmp(&b.blend_depth))
            .then_with(|| b.order.cmp(&a.order))
    });
    let mut color = background;
    let mut opaque_depth = f64::INFINITY;
    if let Some(anchor) = hits
        .iter()
        .position(|hit| hit.opaque && hit.pass != Some(EntityTexturePass::DragonDecal))
    {
        opaque_depth = hits[anchor].depth;
        let mut depth_written = false;
        for hit in hits
            .iter()
            .rev()
            .filter(|hit| hit.opaque && hit.depth == opaque_depth)
        {
            let accepted = match hit.pass {
                Some(EntityTexturePass::DragonDecal) => depth_written,
                Some(_) => true,
                None => !depth_written,
            };
            if accepted {
                color = hit.rgba;
                depth_written = true;
            }
        }
    }
    for hit in hits.iter().rev().filter(|hit| !hit.opaque) {
        match hit.pass {
            Some(EntityTexturePass::DragonEyes { additive }) if hit.depth <= opaque_depth => {
                if additive {
                    blend_additive(&mut color, hit.rgba);
                } else {
                    blend(&mut color, hit.rgba);
                }
            }
            None if hit.depth < opaque_depth => blend(&mut color, hit.rgba),
            _ => {}
        }
    }
    let rgba = color.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8);
    if rgba[3] == 0 { [0; 4] } else { rgba }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn layer(depth: f64, index: usize, rgba: [f32; 4], opaque: bool) -> Hit {
        Hit {
            depth,
            order: ([0; 3], 0, 0, index, 0),
            rgba,
            opaque,
            pass: None,
            blend_depth: depth,
            uv: [0.; 2],
        }
    }
    #[test]
    fn actual_depth_ties_and_opaque_termination() {
        let red = layer(1., 0, [1., 0., 0., 0.5], false);
        let blue = layer(2., 1, [0., 0., 1., 0.5], false);
        let green = layer(1.5, 2, [0., 1., 0., 1.], true);
        let mut layers = vec![blue, red];
        assert_eq!(resolve(&mut layers, [0.; 4]), [170, 0, 85, 191]);
        assert_eq!(
            resolve(&mut vec![Hit { depth: 3., ..red }, blue], [0.; 4]),
            [85, 0, 170, 191]
        );
        assert_eq!(
            resolve(&mut vec![Hit { depth: 2., ..red }, blue], [0.; 4]),
            [85, 0, 170, 191]
        );
        assert_eq!(
            resolve(&mut vec![red, blue, green], [0.; 4]),
            [128, 128, 0, 255]
        );
        assert_eq!(
            resolve(&mut vec![red, Hit { depth: 1., ..green }], [0.; 4]),
            [0, 255, 0, 255]
        );
        assert_eq!(
            resolve(&mut vec![layer(1., 0, [1., 0., 0., 0.], false)], [0.; 4]),
            [0; 4]
        );
    }
    #[test]
    fn cutout_accepts_the_threshold() {
        assert!(!accepted(RenderLayer::Cutout, 0.499));
        assert!(accepted(RenderLayer::Cutout, 0.5));
        assert!(accepted(RenderLayer::Cutout, 0.501));
    }
}
