use super::*;

impl<'a> Face<'a> {
    // A one-sample replay uses the original sample window without the
    // screen-bin clipping or alpha restrictions of the plane index.
    pub(in crate::rasterizer::stream) fn replay(
        t: &Triangle,
        set: &'a TextureSet,
        camera: &Camera,
        filter: TextureFilter,
    ) -> Option<Self> {
        let texture = set.get(t.texture)?;
        if texture.width == 0
            || texture.height == 0
            || set.entity_texture_pass(t.texture).is_some()
            || set.portal_effect(t.texture).is_some()
        {
            return None;
        }
        let (points, plane) = t.cpu_geometry(camera);
        let [a, b, c] = points;
        let area = edge(a, b, c);
        if area.abs() < 1e-12 {
            return None;
        }
        let uvs = t.uvs();
        let texture = if t.sampling.filtered() {
            Sampler::display(
                set,
                t.texture,
                filter,
                &points,
                &uvs,
                camera.supersample,
                t.sampling,
            )?
        } else {
            Sampler::new(set, t.texture, filter)?
        };
        Some(Self {
            source: 0,
            large: t.large,
            depth_key: t.depth_key,
            points,
            plane,
            rect: sample_rect(bounds(&points), area),
            open: open_edges(points, area > 0.),
            inv: area.recip(),
            colors: t.colors(),
            uvs,
            texture,
        })
    }
}

// A bin can contain many parallel faces. Their plane order is valid at
// every pixel, unlike a triangle's average depth. Store subtree roots in
// the same screen hierarchy as the other primitives.
#[derive(Default)]
pub(in crate::rasterizer::stream) struct Planes<'a> {
    faces: Vec<Face<'a>>,
    ids: Vec<usize>,
    nodes: Vec<Node>,
    strips: Strips,
}
impl<'a> Planes<'a> {
    pub(in crate::rasterizer::stream) fn new(
        triangles: &[Triangle],
        textures: &'a TextureSet,
        camera: &Camera,
        options: &RenderOptions,
        regular: &mut Vec<usize>,
        mut root: impl FnMut([f64; 4], u32),
    ) -> Self {
        let (w, h) = (options.internal_width(), options.internal_height());
        let size = super::super::effective_tile_size(w, h, options.tile_size);
        if options.texture_filter != TextureFilter::Nearest {
            regular.extend(0..triangles.len());
            return Self::default();
        }
        let Some(faces) = prepare_faces(triangles, textures, camera, size, w, h, Some(regular))
        else {
            regular.clear();
            regular.extend(0..triangles.len());
            return Self::default();
        };
        let mut strips = Strips::default();
        let mut bound = [w as i32, h as i32, 0, 0];
        let mut ids = Vec::new();
        for (i, f) in faces.iter().enumerate() {
            if index_strip(f, camera, &mut strips, i) {
                for j in 0..2 {
                    bound[j] = bound[j].min(f.rect[j]);
                    bound[j + 2] = bound[j + 2].max(f.rect[j + 2]);
                }
            } else {
                ids.push(i);
            }
        }
        if bound[0] <= bound[2] {
            root(bound.map(f64::from), STRIP);
        }

        // Build local trees so unrelated faces on the same axis cannot
        // stretch the root across an entire drawing.
        let mut groups = std::collections::BTreeMap::<_, Vec<usize>>::new();
        for i in ids.drain(..) {
            let [x, y, u, v] = faces[i].rect;
            let stride = (u.abs_diff(x).max(v.abs_diff(y)) + 1).next_power_of_two() as i64;
            let bin = |lo: i32, hi: i32, width: u32| {
                (i64::from(lo) + i64::from(hi) - i64::from(width) + stride).div_euclid(2 * stride)
            };
            groups
                .entry((
                    faces[i].plane.map(|p| p.axis()),
                    stride,
                    bin(x, u, w),
                    bin(y, v, h),
                ))
                .or_default()
                .push(i);
        }
        let mut nodes = Vec::new();
        let mut start = 0;
        let depth = |i: usize| {
            faces[i]
                .plane
                .map_or(faces[i].depth_key, |p| p.order(camera))
        };
        for mut group in groups.into_values() {
            group.sort_unstable_by(|&a, &b| depth(a).total_cmp(&depth(b)).then(b.cmp(&a)));
            ids.append(&mut group);
            let run = &ids[start..];
            let id = nodes.len();
            let env = build(&mut nodes, &faces, run, start, camera);
            root(env.rect.map(f64::from), id as u32);
            start += run.len();
        }
        Self {
            faces,
            ids,
            nodes,
            strips,
        }
    }
    pub(in crate::rasterizer::stream) fn nearest(
        &self,
        roots: &[u32],
        camera: &Camera,
        min: [i32; 2],
        max: [i32; 2],
    ) -> f64 {
        let mut depth = f64::INFINITY;
        for &id in roots {
            if id == STRIP {
                return f64::NEG_INFINITY;
            }
            let bounds = &self.nodes[id as usize].envelope;
            if bounds.interpolated {
                return f64::NEG_INFINITY;
            }
            for plane in bounds.nearest.iter().flatten() {
                depth = depth.min(plane.nearest_depth(camera, min, max));
            }
        }
        depth
    }
    #[inline]
    pub(in crate::rasterizer::stream) fn visit(
        &self,
        roots: &[u32],
        camera: &Camera,
        p: [f64; 3],
        mut limit: f64,
        mut emit: impl FnMut(usize, f64, [f32; 4]) -> f64,
    ) {
        let distances = projections(p, camera);
        for &root in roots {
            if root == STRIP {
                for (map, d) in self.strips.iter().zip(distances) {
                    if let Some(ids) = map.get(&bin(d)) {
                        for &i in ids {
                            let f = &self.faces[i];
                            if let Some((d, c)) = f.sample(p, camera, limit) {
                                limit = limit.min(emit(f.source, d, c));
                            }
                        }
                    }
                }
                continue;
            }
            let mut i = root as usize;
            let end = self.nodes[i].end;
            while i < end {
                let node = &self.nodes[i];
                if !node.envelope.possible(p, distances, camera, limit) {
                    i = node.end;
                    continue;
                }
                for &j in &self.ids[node.range.clone()] {
                    let f = &self.faces[j];
                    if let Some((d, c)) = f.sample(p, camera, limit) {
                        limit = limit.min(emit(f.source, d, c));
                    }
                }
                i += 1;
            }
        }
    }
}

const STRIP: u32 = (1 << 29) - 1;
