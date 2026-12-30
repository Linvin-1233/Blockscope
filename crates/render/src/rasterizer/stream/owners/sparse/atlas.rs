//! A view-space atlas in block units. Translating a model moves the sample
//! relative to its centre. Rays and mesh admission query the same texel.
use super::*;
use crate::rasterizer::geometry::{bounds, edge};
use blockscope_material::{Texture, TextureFilter};
use blockscope_mesh::{decode_uv, encode_uv};

// At most 20 MiB of texels, 2 MiB of region slots and headers.
pub(super) struct Palette {
    regions: Vec<Vec<u8>>,
    tables: Vec<Table>,
    wide: Vec<phase::Table>,
}

#[derive(Clone, Copy)]
pub(super) struct Sample {
    pub faces: u64,
    // A cullable witness is valid only after checking the actual neighbour.
    pub blocker: Option<Option<FaceDirection>>,
    pub near: i8,
    pub far: i8,
}

pub(super) struct Table {
    samples: Vec<Sample>,
    n: usize,
    pub extent: f64,
    pub blocks: bool,
}

impl Palette {
    pub(super) fn new(
        renderer: &StreamingRenderer<'_>,
        scene: &Scene,
        snapshot: &MaterialSnapshot,
    ) -> Option<Self> {
        let camera = &renderer.camera;
        if !(0.001..=5.).contains(&camera.scale())
            || (0..3).any(|a| {
                [scene.bounds.min[a], scene.bounds.max_exclusive[a]]
                    .into_iter()
                    .any(|v| {
                        v.unsigned_abs() > 100_000_000
                            || (v as f64 - camera.rounded_center()[a]).abs() >= 1048576.
                    })
            })
        {
            return None;
        }
        // Wide footprints can span dozens of samples. Amortize admission
        // across those samples with a single union per subpixel translation.
        let wide_view = camera.scale() >= 3.;
        let minimum = if wide_view { 65536 } else { 4096 };
        let count = scene
            .statistics
            .blocks
            .values()
            .filter(|&&c| c >= minimum)
            .count();
        let n = if count <= 20 {
            256
        } else if count <= 80 {
            128
        } else {
            64
        };
        let limit = if wide_view {
            255
        } else {
            ((20 << 20) / (n * n * size_of::<Sample>())).min(255)
        };
        let mut ids = std::collections::HashMap::new();
        let mut tables = Vec::new();
        let mut wide = Vec::new();
        let mut regions = Vec::new();
        let mut budget = 2usize << 20;
        for r in &scene.regions {
            budget = budget.checked_sub(r.palette.len() + 64)?;
            let mut slots = vec![u8::MAX; r.palette.len()];
            for (i, key) in r.used_palette() {
                if key.is_air()
                    || is_pure_fluid(key)
                    || needs_water_style(key)
                    || scene.statistics.blocks.get(key).copied().unwrap_or(0) < minimum
                {
                    continue;
                }
                if let Some(&id) = ids.get(key) {
                    slots[i] = id;
                } else if ids.len() < limit {
                    let block = snapshot.resolve(key);
                    if wide_view {
                        if let Some(t) = phase::Table::build(camera, &block, true) {
                            slots[i] = wide.len() as u8;
                            wide.push(t);
                        }
                    } else if let Some(table) = Table::build(renderer, &block, n) {
                        slots[i] = tables.len() as u8;
                        tables.push(table);
                    }
                    ids.insert(key, slots[i]);
                }
            }
            regions.push(slots);
        }
        (!tables.is_empty() || !wide.is_empty()).then_some(Self {
            regions,
            tables,
            wide,
        })
    }
    pub(super) fn wide(&self, region: usize, palette: usize) -> Option<&phase::Table> {
        self.wide.get(self.regions[region][palette] as usize)
    }
    pub(super) fn get(&self, region: usize, palette: usize) -> Option<&Table> {
        self.tables.get(self.regions[region][palette] as usize)
    }
}

// Every nearest-neighbour texel in the interval must pass. Allow wrapping
// only when the interval stays strictly within a single texture period.
fn opaque(texture: &Texture, uv: [[f32; 2]; 3], weights: [(f64, f64); 3]) -> bool {
    let mut ranges = [0..0, 0..0];
    for (axis, size) in [texture.width, texture.height].into_iter().enumerate() {
        if !size.is_power_of_two() {
            return false;
        }
        let mut value = f64::from(uv[0][axis]);
        let mut error = 0.000002;
        for i in 1..3 {
            let delta = f64::from(uv[i][axis]) - f64::from(uv[0][axis]);
            value += delta * weights[i].0;
            error += delta.abs() * weights[i].1;
        }
        if value - error < 0. || value + error >= 1. {
            return false;
        }
        ranges[axis] = ((value - error) * f64::from(size)) as usize
            ..((value + error) * f64::from(size)) as usize + 1;
    }
    let [x, mut y] = ranges;
    x.len() * y.len() <= 64
        && y.all(|j| {
            x.clone()
                .all(|i| texture.rgba[(j * texture.width as usize + i) * 4 + 3] == 255)
        })
}

impl Table {
    #[inline]
    pub(super) fn sample(&self, x: f64, y: f64) -> &Sample {
        let bin =
            |v: f64| (((v / self.extent + 1.) * (self.n as f64 * 0.5)) as usize).min(self.n - 1);
        &self.samples[bin(y) * self.n + bin(x)]
    }
    fn empty(n: usize) -> Self {
        Self {
            n,
            extent: 1.,
            samples: vec![
                Sample {
                    faces: 0,
                    blocker: None,
                    near: 127,
                    far: 127
                };
                n * n
            ],
            blocks: false,
        }
    }
    fn build(renderer: &StreamingRenderer<'_>, b: &ResolvedBlock, n: usize) -> Option<Self> {
        let camera = &renderer.camera;
        let visible = renderer.model_face_filter();
        if b.model.quads.len() > 128 {
            return None;
        }
        let mut table = Self::empty(n);
        // Normalize overhangs to the same atlas square and depth interval.
        // A ray missing the owner cell can still hit one during replay.
        for &v in b
            .model
            .quads
            .iter()
            .flat_map(|q| q.vertices.iter().flatten())
        {
            if !(-16.0..=32.).contains(&v) {
                return None;
            }
            table.extent = table.extent.max((f64::from(v) / 8. - 1.).abs());
        }
        for (i, q) in b.model.quads.iter().enumerate().filter(|(_, q)| visible(q)) {
            let layer = q.layer.unwrap_or(b.layer);
            let glass = layer == RenderLayer::Translucent;
            if q.vertices
                .iter()
                .flatten()
                .any(|&v| glass && v.fract() != 0.)
            {
                return None;
            }
            let points = q.vertices.map(|p| {
                let dot = |axis: [f64; 3]| {
                    (0..3)
                        .map(|a| (f64::from(p[a]) / 16. - 0.5) * axis[a])
                        .sum::<f64>()
                        / table.extent
                };
                [
                    dot(camera.right()),
                    -dot(camera.up()),
                    dot(camera.forward()),
                ]
            });
            let texture = renderer.textures.and_then(|set| set.get(q.texture));
            let cutout = layer == RenderLayer::Cutout
                && q.tint.a == 255
                && renderer.options.texture_filter == TextureFilter::Nearest;
            let bit = if b.model.quads.len() > 64 {
                u64::MAX
            } else {
                1 << i
            };
            for indices in [[0, 1, 2], [0, 2, 3]] {
                let uv = indices.map(|i| decode_uv(encode_uv(q.uv[i])));
                table.add(indices.map(|i| points[i]), bit, q.cullface, |weights| {
                    layer == RenderLayer::Opaque
                        || (cutout && texture.is_some_and(|t| opaque(t, uv, weights)))
                })?;
            }
        }
        Some(table)
    }
    fn add(
        &mut self,
        points: [[f64; 3]; 3],
        bit: u64,
        cull: Option<FaceDirection>,
        opaque: impl Fn([(f64, f64); 3]) -> bool,
    ) -> Option<()> {
        let step = 2. / self.n as f64;
        let bin = |x: f64| ((x + 1.) / step) as usize;
        let [a, b, c] = points;
        let area = edge(a, b, c);
        // Local f32 translation moves each vertex < 2e-6 blocks per
        // projected axis. Allow 2e-5 for perturbed determinants, including
        // projection and ray inversion. Unstable triangles stay on replay.
        const ERR: f64 = 0.00002;
        if area.abs() < 2. * ERR {
            return None;
        }
        let [x0, y0, x1, y1] = bounds(&points);
        let edges = [(b, c), (c, a), (a, b)].map(|(p, q)| {
            let span = (p[0] - q[0]).abs() + (p[1] - q[1]).abs();
            (p, q, span * step * 0.5 + ERR)
        });
        for j in bin(y0 - ERR)..=bin(y1 + ERR) {
            for i in bin(x0 - ERR)..=bin(x1 + ERR) {
                let coord = |v: usize| (v as f64 + 0.5) * step - 1.;
                let p = [coord(i), coord(j), 0.];
                let edges = edges.map(|(u, v, e)| (edge(u, v, p) * area.signum(), e));
                if edges.iter().any(|&(w, e)| w < -e) {
                    continue;
                }
                let weights = edges.map(|(w, e)| {
                    let value = w / area.abs();
                    (value, (e + value.abs() * ERR) / (area.abs() - ERR))
                });
                let mut z = a[2];
                let mut dz = 0.002;
                for k in 1..3 {
                    let delta = points[k][2] - a[2];
                    z += weights[k].0 * delta;
                    dz += weights[k].1 * delta.abs();
                }
                let sample = &mut self.samples[j * self.n + i];
                sample.faces |= bit;
                sample.near = sample.near.min(((z - dz) * 128.).floor() as i8);
                if edges.iter().all(|&(w, e)| w > e) && opaque(weights) {
                    let far = ((z + dz) * 128.).ceil();
                    if far <= 127.
                        && (sample.blocker.is_none()
                            || (cull.is_none()
                                && (sample.blocker != Some(None) || (far as i8) < sample.far)))
                    {
                        sample.blocker = Some(cull);
                        sample.far = far as i8;
                        self.blocks = true;
                    }
                }
            }
        }
        Some(())
    }
}
#[test]
fn sample_bounds_are_closed_for_both_windings() {
    let mut table = Table::empty(256);
    let corners = [[0., 0., 0.], [0.5, 0., 0.], [0.5, 0.5, 0.], [0., 0.5, 0.]];
    for (q, bit) in [
        (corners, 1),
        ([corners[0], corners[3], corners[2], corners[1]], 2),
    ] {
        for indices in [[0, 1, 2], [0, 2, 3]] {
            table
                .add(indices.map(|i| q[i]), bit, None, |_| true)
                .unwrap();
        }
    }
    // Both outside bins touch the square only at a corner.
    assert_eq!(table.sample(0.5, 0.5).faces, 3);
    assert_eq!(table.sample(-1. / 128., -1. / 128.).faces, 3);
    assert_eq!(table.sample(-0.25, -0.25).faces, 0);
}

#[test]
fn cutout_requires_every_reachable_texel_to_be_opaque() {
    let texture = Texture {
        width: 2,
        height: 1,
        rgba: vec![255, 255, 255, 255, 255, 255, 255, 0],
    };
    let uv = [[0., 0.], [1., 0.], [0., 1.]];
    let covers = |x| opaque(&texture, uv, [(0.75 - x, 0.01), (x, 0.01), (0.25, 0.01)]);
    assert!(covers(0.25));
    assert!(!covers(0.495));
    assert!(!covers(0.625));
}
