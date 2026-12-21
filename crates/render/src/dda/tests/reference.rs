use super::*;
use crate::LightingProfile;
use blockscope_material::TextureSet;
use blockscope_mesh::{Mesh, RenderLayer, decode_uv};
type V = [f64; 3];
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Sample {
    pub depth: f64,
    pub rgba: [f64; 4],
    pub opaque: bool,
    pub order: (usize, usize, usize),
    pub uv: [f32; 2],
}

// Brute-force world-space intersection. No projected bins or voxel traversal.
pub(super) fn trace(
    mesh: &Mesh,
    c: &Camera,
    o: &RenderOptions,
    textures: Option<&TextureSet>,
    x: u32,
    y: u32,
) -> Vec<Sample> {
    let dx = (x as f64 + 0.5 - f64::from(o.internal_width()) / 2.) / c.scale();
    let dy = (f64::from(o.internal_height()) / 2. - y as f64 - 0.5) / c.scale();
    let origin = std::array::from_fn(|i| c.center()[i] + c.right()[i] * dx + c.up()[i] * dy);
    let dir = c.forward();
    let mut hits = Vec::new();
    for (pi, page) in mesh.pages.iter().enumerate() {
        for (qi, q) in page.quads.iter().enumerate() {
            let n = q.normal(page);
            if dot(n.map(f64::from), dir) >= 0. {
                continue;
            }
            let v: [V; 4] = q
                .positions(page)
                .map(|p| std::array::from_fn(|i| p[i] as f64 + page.origin[i] as f64));
            for (ti, ix) in [[0, 1, 2], [0, 2, 3]].into_iter().enumerate() {
                let [a, b, d] = ix.map(|i| v[i]);
                let ab = sub(b, a);
                let ad = sub(d, a);
                let h = cross(dir, ad);
                let det = dot(ab, h);
                if det.abs() * c.scale() * c.scale() < 1e-12 {
                    continue;
                }
                let s = sub(origin, a);
                let u = dot(s, h) / det;
                let k = cross(s, ab);
                let w = dot(dir, k) / det;
                if u < -1e-12 || w < -1e-12 || u + w > 1. + 1e-12 {
                    continue;
                }
                let weights = [1. - u - w, u, w];
                let interp = |f: &dyn Fn(usize) -> f64| {
                    ix.into_iter()
                        .zip(weights)
                        .map(|(i, b)| f(i) * b)
                        .sum::<f64>()
                };
                let uv = std::array::from_fn(|axis| {
                    interp(&|i| decode_uv(q.uvs[i])[axis] as f64) as f32
                });
                let mut rgba = q.color.map(|b| b as f64 / 255.);
                let shade = if q.shade {
                    o.lighting.face_shade(n)
                } else {
                    1.
                };
                let ao = if o.lighting == LightingProfile::FlatV1 {
                    1.
                } else {
                    interp(&|i| q.ambient_occlusion(i) as f64)
                };
                for ch in &mut rgba[..3] {
                    *ch *= shade as f64 * ao;
                }
                if let Some(tex) = textures.and_then(|t| t.sample(q.texture, uv, o.texture_filter))
                {
                    for (v, t) in rgba.iter_mut().zip(tex) {
                        *v *= f64::from(t);
                    }
                }
                if q.layer != RenderLayer::Cutout || rgba[3] >= 0.5 {
                    hits.push(Sample {
                        depth: dot(ad, k) / det,
                        rgba,
                        opaque: q.layer != RenderLayer::Translucent,
                        order: (pi, qi, ti),
                        uv,
                    });
                }
                if ti == 0 && u.abs() <= 1e-12 {
                    break;
                }
            }
        }
    }
    hits.sort_by(|a, b| {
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
    if let Some(i) = hits.iter().position(|s| s.opaque) {
        hits.truncate(i + 1);
    }
    hits
}

pub(super) fn compose(samples: &[Sample], mut dst: [f64; 4]) -> [u8; 4] {
    for sample in samples.iter().rev() {
        let src = sample.rgba;
        if sample.opaque {
            dst = src;
            continue;
        }
        let behind = dst[3] * (1. - src[3]);
        let alpha = src[3] + behind;
        if alpha > 0. {
            for i in 0..3 {
                dst[i] = (src[i] * src[3] + dst[i] * behind) / alpha;
            }
        }
        dst[3] = alpha;
    }
    let bytes = dst.map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
    if bytes[3] == 0 { [0; 4] } else { bytes }
}

#[test]
fn independent_reference_detects_missing_and_reordered_surfaces() {
    let s = scene(vec![region(
        "cube",
        [0; 3],
        [1, 1, 2],
        &["minecraft:stone", "minecraft:glass"],
        &[0, 1],
    )]);
    let m = build_mesh(&s, &ColorBlockCatalog::default(), &MeshLimits::default()).unwrap();
    let o = RenderOptions {
        yaw: 0.,
        elevation: 0.,
        lighting: crate::LightingProfile::FlatV1,
        ..options()
    };
    let c = Camera::new(&s.bounds, &o).unwrap();
    let hits = trace(&m, &c, &o, None, 30, 26);
    assert_eq!(hits.len(), 2);
    assert!(hits[0].depth < hits[1].depth);
    assert_ne!(compose(&hits, [0.; 4]), compose(&hits[1..], [0.; 4]));
    assert_ne!(
        compose(&hits, [0.; 4]),
        compose(&[hits[1], hits[0]], [0.; 4])
    );
    assert!(trace(&m, &c, &o, None, 0, 0).is_empty());
}
