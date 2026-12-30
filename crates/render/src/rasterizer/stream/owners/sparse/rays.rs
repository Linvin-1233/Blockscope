//! At subpixel scales walk the few samples above a page, avoiding 4096
//! projections. Clip each segment to the page and the opaque depth, then
//! enumerate the Y and Z slabs it meets, including both sides of ties.
use super::Sparse;

impl Sparse {
    pub(super) fn segments(&self, origin: [i32; 3], mut rows: Option<&mut [u16; 256]>) -> bool {
        let base = origin.map(f64::from);
        let [x, y, z] = self.camera.project(base.map(|v| v + 8.));
        let d = self.camera.forward();
        let [rx, ry, rz] = self.support.map(|s| s * 8.001);
        let scale = self.camera.scale();
        let nearest = self.depth.encode(z - rz);
        let mut hit = false;
        for j in (y - ry * scale - 0.5).ceil() as usize
            ..((y + ry * scale + 0.5) as usize).min(self.height)
        {
            for i in (x - rx * scale - 0.5).ceil() as usize
                ..((x + rx * scale + 0.5) as usize).min(self.width)
            {
                let code = self.tiles[j / 64 * self.columns + i / 64][j % 64 * 64 + i % 64];
                if code < nearest {
                    continue;
                }
                let xy = [i as f64 + 0.5, j as f64 + 0.5];
                let o: [f64; 3] =
                    std::array::from_fn(|a| self.camera.ray_origin_component(a, xy) - base[a]);
                let slab = |a: usize, lo: f64, hi: f64| {
                    let t0 = (lo - 0.001 - o[a]) / d[a];
                    let t1 = (hi + 0.001 - o[a]) / d[a];
                    (t0.min(t1), t0.max(t1))
                };
                let mut near = f64::NEG_INFINITY;
                let mut far = self.depth.decode(code) + 0.001;
                for a in 0..3 {
                    let (lo, hi) = slab(a, 0., 16.);
                    near = near.max(lo);
                    far = far.min(hi);
                }
                if near > far {
                    continue;
                }
                let Some(rows) = rows.as_deref_mut() else {
                    return true;
                };
                hit = true;
                let span = |a: usize, t: f64, u: f64| {
                    let p = o[a] + d[a] * t;
                    let q = o[a] + d[a] * u;
                    (p.min(q) - 0.001) as usize..=((p.max(q) + 0.001) as usize).min(15)
                };
                for y in span(1, near, far) {
                    let (a, b) = slab(1, y as f64, y as f64 + 1.);
                    let (t, u) = (near.max(a), far.min(b));
                    for z in span(2, t, u) {
                        let (c, e) = slab(2, z as f64, z as f64 + 1.);
                        let xs = span(0, t.max(c), u.min(e));
                        rows[y * 16 + z] |=
                            ((1u32 << (*xs.end() + 1)) - (1u32 << *xs.start())) as u16;
                    }
                }
            }
        }
        hit
    }
}
