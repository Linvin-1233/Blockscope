use super::*;
use blockscope_mesh::ResolvedBlock;

impl Footprint {
    pub(super) fn new(g: &Grid, offsets: [u64; PHASES], extent: f64) -> Self {
        let mut rows = [0u32; N];
        let mut stripes = [0; 2];
        for (phase, &bits) in offsets.iter().enumerate() {
            if bits != 0 {
                rows[phase / N] |= 1 << (phase % N);
                stripes[0] |= 1 << (phase % N);
                stripes[1] |= 1 << (phase / N);
            }
        }
        // Translate the occupied bins back along the ray. A translated
        // bin can straddle its neighbors, including across phase zero.
        // Include rounding of both evaluations of the sheared ray.
        let mut table = offsets.to_vec();
        let mut pending = rows.map(|r| !r);
        let step = g.camera.forward()[g.axis].signum();
        let drift = [1, 2].map(|j| g.slope[(g.axis + j) % 3] * step * N as f64);
        let canvas = g.options.internal_width().max(g.options.internal_height());
        let error =
            128. * f64::EPSILON * N as f64 * (1. + extent + f64::from(canvas) / g.camera.scale());
        for n in 1..=N {
            let [xs, ys] = drift.map(|v| {
                let d = n as f64 * v;
                (d - error).floor() as i64..=(d + error).ceil() as i64
            });
            for (y, unseen) in pending.iter_mut().enumerate() {
                if *unseen == 0 {
                    continue;
                }
                let mut hits = 0;
                for dy in ys.clone() {
                    let row = rows[(y as i64 + dy).rem_euclid(N as i64) as usize];
                    for dx in xs.clone() {
                        hits |= row.rotate_right(dx as u32);
                    }
                }
                // Slot masks occupy only 49 bits. Negative entries in
                // empty bins encode the next possible occupied layer.
                let mut write = if n == N { *unseen } else { *unseen & hits };
                *unseen &= !write;
                while write != 0 {
                    table[y * N + write.trailing_zeros() as usize] = (-(n as i64)) as u64;
                    write &= write - 1;
                }
            }
        }
        Self {
            offsets: table,
            stripes,
        }
    }
}

pub(super) enum Ids<'a> {
    Single(HashMap<&'a BlockStateKey, usize>),
    Shared(&'a HashMap<BlockStateKey, usize>),
}

impl<'a> Ids<'a> {
    pub(super) fn new(shared: Option<&'a HashMap<BlockStateKey, usize>>) -> Self {
        shared.map_or_else(|| Self::Single(HashMap::new()), Self::Shared)
    }

    pub(super) fn insert(&mut self, key: &'a BlockStateKey, id: usize) -> bool {
        let Self::Single(ids) = self else {
            unreachable!()
        };
        if let std::collections::hash_map::Entry::Vacant(entry) = ids.entry(key) {
            entry.insert(id);
            true
        } else {
            false
        }
    }

    #[inline]
    pub(super) fn get(&self, key: &BlockStateKey) -> Option<&usize> {
        match self {
            Self::Single(ids) => ids.get(key),
            Self::Shared(ids) => ids.get(key),
        }
    }
}

impl std::ops::Index<&BlockStateKey> for Ids<'_> {
    type Output = usize;

    #[inline]
    fn index(&self, key: &BlockStateKey) -> &usize {
        self.get(key).unwrap()
    }
}

impl<'a> Model<'a> {
    pub(super) fn prepare(
        &mut self,
        r: &Grid<'a>,
        block: &ResolvedBlock,
        axis: usize,
        offsets: &mut [u64; PHASES],
        masks: &mut bins::Masks,
    ) {
        let camera = &r.camera;
        let d = camera.forward();
        let slope = d.map(|v| v / d[axis]);
        let visible = |q: &blockscope_mesh::ModelQuad| {
            crate::rasterizer::project::visible_normal(camera, q.normal, r.textures, q.texture)
                .is_some()
        };
        for q in &block.model.quads {
            let layer = q.layer.unwrap_or(block.layer);
            if !visible(q) {
                self.backfaces.push((q.cullface, layer));
                continue;
            }
            let uv = q.uv.map(|uv| decode_uv(encode_uv(uv)));
            let alpha = r
                .textures
                .filter(|_| {
                    layer == RenderLayer::Cutout
                        && r.options.texture_filter == blockscope_material::TextureFilter::Nearest
                        && camera.scale() >= 0.001
                })
                .and_then(|t| t.nearest16(q.texture));
            let vertices = q.vertices.map(|v| v.map(|x| x / 16.));
            let points = vertices.map(|p| {
                let h = f64::from(p[axis]) - 0.5;
                let shear = |a: usize| f64::from(p[a]) - slope[a] * h;
                [shear((axis + 1) % 3), shear((axis + 2) % 3), 0.]
            });
            for p in vertices {
                for j in 0..3 {
                    self.radius[j] = self.radius[j].max((f64::from(p[j]) - 0.5).abs());
                }
            }
            if self.radius.iter().any(|&v| v > 0.50001) {
                self.masked = false;
            }
            if self.masked {
                for ix in [[0, 1, 2], [0, 2, 3]] {
                    // Coincident vertices remain identical after page packing
                    // and projection; their triangle always has zero area.
                    let [p, q, s] = ix.map(|i| vertices[i]);
                    if p == q || q == s || s == p {
                        continue;
                    }
                    let tri = ix.map(|i| points[i]);
                    let mask = alpha.and_then(|texels| Cutout::new(tri, ix.map(|i| uv[i]), texels));
                    let error = if layer == RenderLayer::Translucent
                        || r.options.precision == RenderPrecision::Fast
                    {
                        r.margin * 3.
                    } else {
                        0.00001
                    };
                    self.add(tri, offsets, mask, error, masks);
                }
            }
            let color = if q.texture == NO_TEXTURE {
                block.color
            } else {
                q.tint
            };
            let shade = if q.shade {
                r.options.lighting.face_shade(q.normal)
            } else {
                1.
            };
            let zero = camera.project([0.; 3]);
            let projected = vertices.map(|v| {
                let p = camera.project(v.map(f64::from));
                [p[0] - zero[0], p[1] - zero[1], 0.]
            });
            let bounds = crate::rasterizer::geometry::quad_bounds(&projected);
            self.faces.push(Face {
                bounds,
                portal: r.textures.and_then(|t| t.portal_effect(q.texture)),
                vertices,
                uv,
                colors: std::array::from_fn(|i| vertex_color(color.to_array(), shade, i as u8)),
                texture: r
                    .textures
                    .filter(|_| q.texture != NO_TEXTURE)
                    .and_then(|t| Sampler::new(t, q.texture, r.options.texture_filter)),
                cutout: layer == RenderLayer::Cutout,
                glass: layer == RenderLayer::Translucent,
                cull: q.cullface,
                ao: block.model.ambient_occlusion
                    && r.options.lighting == crate::LightingProfile::SimpleAoV1,
            });
        }
    }
}
impl Model<'_> {
    // Sloped tops can cover any part of the projected unit cube.
    pub(super) fn include_cell(
        &mut self,
        g: &Grid,
        radius: Point,
        offsets: &mut [u64; PHASES],
        masks: &mut bins::Masks,
    ) {
        // The sheared box is a rectangle swept along the slope. Its two
        // diagonal edges are parallel to that slope, so the perpendicular
        // projection is independent of the depth within the cell.
        let u = (g.axis + 1) % 3;
        let v = (g.axis + 2) % 3;
        let [du, dv] = [g.slope[u], g.slope[v]];
        let pad = 3. * g.margin + 0.5 / N as f64 + 0.00001;
        let x = radius[u] + pad;
        let y = radius[v] + pad;
        let half = |r: f64, d: f64| (r + d.abs() * radius[g.axis]) * N as f64;
        let range =
            |h: f64| (N as f64 * 0.5 - h).floor() as i32..=(N as f64 * 0.5 + h).floor() as i32;
        for j in range(half(y, dv)) {
            for i in range(half(x, du)) {
                let a = (i as f64 + 0.5) / N as f64 - 0.5;
                let b = (j as f64 + 0.5) / N as f64 - 0.5;
                if a.abs() > x + du.abs() * radius[g.axis]
                    || b.abs() > y + dv.abs() * radius[g.axis]
                    || (a * dv - b * du).abs() > x * dv.abs() + y * du.abs()
                {
                    continue;
                }
                self.mark(i, j, offsets, masks);
            }
        }
    }
    fn add(
        &mut self,
        [a, b, c]: [Point; 3],
        offsets: &mut [u64; PHASES],
        cutout: Option<Cutout<'_>>,
        error: f64,
        masks: &mut bins::Masks,
    ) {
        // A one-cell overhang shears to at most three cells on either side.
        // Page-local f32 addition costs <= 2^-20 blocks per component;
        // after shear and world rounding each endpoint moves < 3e-6.
        // With spans < 3 the determinant error is below 1e-4. Include
        // the entire phase bin, and both windings for a thin triangle.
        let area = edge(a, b, c);
        let edges = [(a, b), (b, c), (c, a)].map(|(p, q)| {
            let span = (p[0] - q[0]).abs() + (p[1] - q[1]).abs();
            (p, q, span * (0.5 / N as f64 + error) + 0.0001)
        });
        let range = |axis: usize| {
            let v = [a, b, c].map(|p| p[axis] * N as f64);
            let pad = 0.01 + error * N as f64;
            (v[0].min(v[1]).min(v[2]) - pad).floor() as i32
                ..=(v[0].max(v[1]).max(v[2]) + pad).floor() as i32
        };
        for y in range(1) {
            for x in range(0) {
                let p = [(x as f64 + 0.5) / N as f64, (y as f64 + 0.5) / N as f64, 0.];
                if area.abs() > 0.0001 + 10. * error
                    && edges
                        .iter()
                        .any(|&(u, v, e)| edge(u, v, p) * area.signum() < -e)
                {
                    continue;
                }
                if error <= 0.00001 && cutout.as_ref().is_some_and(|m| m.empty(p)) {
                    continue;
                }
                self.mark(x, y, offsets, masks);
            }
        }
    }
    fn mark(&mut self, x: i32, y: i32, offsets: &mut [u64; PHASES], masks: &mut bins::Masks) {
        let n = N as i32;
        let slot = (3 - x.div_euclid(n) + 7 * (3 - y.div_euclid(n))) as usize;
        let phase = (x.rem_euclid(n) + n * y.rem_euclid(n)) as usize;
        offsets[phase] |= 1 << slot;
        if self.masked {
            masks.mark(slot, phase, self.faces.len());
        }
    }
}

// An affine UV box over a whole phase bin. This is rejection only: every
// retained sample still uses the ordinary texture and exact interpolation.
struct Cutout<'a> {
    texels: &'a [[f32; 4]; 256],
    axes: [[f64; 4]; 2],
}
impl<'a> Cutout<'a> {
    fn new([a, b, c]: [Point; 3], uv: [[f32; 2]; 3], texels: &'a [[f32; 4]; 256]) -> Option<Self> {
        let area = edge(a, b, c);
        if area.abs() <= 0.0001 {
            return None;
        }
        let axes = std::array::from_fn(|j| {
            let [u, v, w] = uv.map(|p| f64::from(p[j]) * 16.);
            let dx = ((v - u) * (c[1] - a[1]) - (w - u) * (b[1] - a[1])) / area;
            let dy = ((w - u) * (b[0] - a[0]) - (v - u) * (c[0] - a[0])) / area;
            // A covered point is a convex combination of the rounded
            // corners. Moving those corners back shifts it by < 3e-6
            // blocks. Include that shift and final f32 UV conversion.
            let radius = (dx.abs() + dy.abs()) * (0.5 / N as f64 + 0.00001) + 0.0001;
            [dx, dy, u - dx * a[0] - dy * a[1], radius]
        });
        Some(Self { texels, axes })
    }
    fn empty(&self, p: Point) -> bool {
        let [(x0, x1), (y0, y1)] = self.axes.map(|[dx, dy, base, radius]| {
            let mid = base + p[0] * dx + p[1] * dy;
            ((mid - radius).floor() as i32, (mid + radius).floor() as i32)
        });
        if x0 < 0 || y0 < 0 || x1 >= 16 || y1 >= 16 {
            return false;
        }
        (y0..=y1).all(|y| (x0..=x1).all(|x| self.texels[(16 * y + x) as usize][3] == 0.))
    }
}
