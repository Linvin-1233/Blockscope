#[path = "packet/planes.rs"]
mod planes;
use super::super::pyramid::Pyramid;
use super::*;
use crate::rasterizer::geometry::bounds;
use crate::rasterizer::tile::order::Samples;
use blockscope_entity_mesh::{EntityQuad, PreparedSceneStream};
use blockscope_mesh::{DisplayScale, Quad, QuadPositions, Vertex};
use std::cell::RefCell;

struct Template {
    page: MeshPage,
    corners: Vec<[Point; 4]>,
    bounds: [f64; 4],
}

impl Template {
    fn new(g: &Grid, faces: &[EntityQuad], mode: DisplayScale) -> Self {
        let mut page = MeshPage {
            origin: [0; 3],
            quads: vec![],
            float_normals: vec![],
            float_positions: vec![],
            instances: vec![],
        };
        let mut corners = Vec::new();
        let mut bounds = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let zero = g.camera.project([0.; 3]);
        for f in faces {
            let normal = f.normal.map(|v| v as f32);
            if crate::rasterizer::project::visible_normal(&g.camera, normal, g.textures, f.texture)
                .is_none()
            {
                continue;
            }
            let mut q = Quad::new(
                f.uv.map(|uv| Vertex {
                    position: [0.; 3],
                    uv: encode_uv(uv),
                }),
                normal,
                f.color,
                [3; 4],
                f.texture,
                f.layer,
                f.shade,
                &mut page.float_positions,
                &mut page.float_normals,
            )
            .with_display_scale(mode);
            q.positions = QuadPositions::Float(corners.len() as u32);
            page.quads.push(q);
            corners.push(f.positions);
            for v in f.positions {
                let p = g.camera.project(v);
                for j in 0..2 {
                    bounds[j] = bounds[j].min(p[j] - zero[j]);
                    bounds[j + 2] = bounds[j + 2].max(p[j] - zero[j]);
                }
            }
        }
        Self {
            page,
            corners,
            bounds,
        }
    }
}

struct Placement {
    translation: Point,
    origin: [i32; 3],
    template: u32,
    rect: [u16; 4],
    seq: usize,
}

pub(in crate::rasterizer::stream::pull) struct Index<'a> {
    pub(super) planes: deep::Planes<'a>,
    solid_order: Vec<usize>,
    pages: Vec<Box<[QuadRender<Point>]>>,
    runs: Vec<(usize, u32, std::ops::Range<u32>)>,
    glass_order: Vec<usize>,
    seq: usize,
    pub(in crate::rasterizer::stream::pull) stats: RenderStatistics,
    submitted: u64,
    templates: Vec<Template>,
    placements: Vec<Placement>,
    thin: Vec<(Placement, [f64; 4])>,
    solid: Vec<QuadRender<Point>>,
    glass: Vec<Triangle>,
    bins: Pyramid,
}

const PLANES: u32 = 1 << 29;
const RUN: u32 = 1 << 28;
const INSTANCE: u32 = 1 << 31;
const GLASS: u32 = 1 << 30;

#[derive(Default)]
pub(super) struct Scratch {
    page: Option<MeshPage>,
    template: Option<u32>,
    solid: Vec<QuadRender<Point>>,
    glass: Vec<Triangle>,
    colors: Vec<Color>,
    depths: Vec<f64>,
    samples: Samples,
    local: Vec<Triangle>,
    pub(super) roots: Vec<u32>,
    pub(super) ids: Vec<(usize, u32)>,
    order: Vec<(f64, usize, usize)>,
    pub(super) pending: Vec<(f64, usize, usize)>,
}

fn project(
    g: &Grid,
    page: &MeshPage,
    stats: &mut RenderStatistics,
    solid: &mut Vec<QuadRender<Point>>,
    glass: &mut Vec<Triangle>,
) {
    let projection = Projection {
        camera: &g.camera,
        options: g.options,
        textures: g.textures,
    };
    if g.options.precision == RenderPrecision::Fast {
        let mut fast = Vec::<QuadRender<[f32; 3]>>::new();
        push_page_quads(
            page,
            &page.quads,
            &projection,
            stats,
            &mut fast,
            glass,
            None,
        );
        solid.extend(fast.into_iter().map(|q| QuadRender {
            points: q.points.map(|p| p.map(f64::from)),
            plane: q.plane,
            color: q.color,
            shade: q.shade,
            ao: q.ao,
            uvs: q.uvs,
            texture: q.texture,
            layer: q.layer,
        }));
    } else {
        push_page_quads(page, &page.quads, &projection, stats, solid, glass, None);
    }
}

impl Scratch {
    fn project(&mut self, g: &Grid, index: &Index, id: u32, stats: &mut RenderStatistics) {
        self.project_placement(g, index, &index.placements[id as usize], stats);
    }
    fn project_placement(
        &mut self,
        g: &Grid,
        index: &Index,
        p: &Placement,
        stats: &mut RenderStatistics,
    ) {
        let t = &index.templates[p.template as usize];
        if self.template != Some(p.template) {
            self.page = Some(t.page.clone());
            self.template = Some(p.template);
        }
        let page = self.page.as_mut().unwrap();
        page.origin = p.origin;
        page.float_positions.clear();
        page.float_positions.extend(t.corners.iter().map(|q| {
            q.map(|v| {
                std::array::from_fn(|a| (v[a] + p.translation[a] - f64::from(p.origin[a])) as f32)
            })
        }));
        self.solid.clear();
        self.glass.clear();
        project(g, page, stats, &mut self.solid, &mut self.glass);
    }
}

impl<'a> Index<'a> {
    // Edge-on placements often lie entirely between sample centers. Use
    // the normal projection (including display alignment and page rounding)
    // before retaining them, in bounded batches and submission order.
    fn flush_thin(&mut self, g: &Grid, workers: &Workers) {
        if self.thin.is_empty() {
            return;
        }
        let mut batch = std::mem::take(&mut self.thin);
        let results = workers.map(batch.chunks(512).collect(), |_, chunk| {
            let mut scratch = Scratch::default();
            let mut missed = RenderStatistics::default();
            let active = chunk
                .iter()
                .map(|(p, _)| {
                    let mut stats = RenderStatistics::default();
                    scratch.project_placement(g, self, p, &mut stats);
                    let keep = scratch.solid.iter().any(|q| {
                        let [a, b, c, d] = q.points;
                        edge(a, b, c).abs() >= 1e-12 || edge(a, c, d).abs() >= 1e-12
                    }) || scratch.glass.iter().any(|t| {
                        let [a, b, c] = t.cpu_geometry(&g.camera).0;
                        edge(a, b, c).abs() >= 1e-12
                    });
                    if !keep {
                        merge_page_statistics(&mut missed, &stats);
                    }
                    keep
                })
                .collect::<Vec<_>>();
            (active, missed)
        });
        let mut items = batch.drain(..);
        for (active, missed) in results {
            merge_page_statistics(&mut self.stats, &missed);
            for keep in active {
                let (p, rect) = items.next().unwrap();
                if keep
                    && self
                        .bins
                        .push(rect, INSTANCE | self.placements.len() as u32)
                {
                    self.placements.push(p);
                }
            }
        }
        drop(items);
        self.thin = batch;
    }

    pub(in crate::rasterizer::stream::pull) fn new(
        g: &Grid<'a>,
        prepared: &PreparedSceneStream,
        side: usize,
    ) -> Result<Self, RenderError> {
        let mut transparent = Vec::new();
        let workers = Workers::new(if BARE_WASM {
            1
        } else {
            worker_count(g.options.threads, usize::MAX)
        });
        let index = RefCell::new(Self {
            planes: Default::default(),
            solid_order: vec![],
            pages: vec![],
            runs: vec![],
            glass_order: vec![],
            seq: 0,
            stats: Default::default(),
            submitted: 0,
            templates: vec![],
            placements: vec![],
            thin: vec![],
            solid: vec![],
            glass: vec![],
            bins: Pyramid::new(g, side),
        });
        prepared
            .project_placements(
                |normal, texture| {
                    crate::rasterizer::project::visible_normal(
                        &g.camera, normal, g.textures, texture,
                    )
                    .is_some()
                },
                |faces, mode| {
                    let mut i = index.borrow_mut();
                    i.templates.push(Template::new(g, faces, mode));
                    i.templates.len() - 1
                },
                |id, origin, translation| {
                    let i = &mut *index.borrow_mut();
                    let t = &i.templates[id];
                    i.submitted += t.corners.len() as u64;
                    if t.corners.is_empty() {
                        return;
                    }
                    let p = g.camera.project(translation);
                    let [x, y, u, v] = t.bounds;
                    let pad = g.camera.supersample * 0.5 + g.camera.scale() * g.margin;
                    let rect = [
                        p[0] + x - pad,
                        p[1] + y - pad,
                        p[0] + u + pad,
                        p[1] + v + pad,
                    ];

                    let seq = i.seq;
                    i.seq += 2 * t.corners.len();
                    let placement = Placement {
                        origin,
                        translation,
                        template: id as u32,
                        rect: [
                            rect[0] as u16,
                            rect[1] as u16,
                            rect[2].ceil() as u16,
                            rect[3].ceil() as u16,
                        ],
                        seq,
                    };
                    if (u - x).max(v - y) > side as f64
                        && t.page
                            .quads
                            .iter()
                            .any(|q| q.layer == RenderLayer::Translucent)
                    {
                        transparent.push(placement);
                    } else if (u - x).min(v - y) < 1. {
                        i.thin.push((placement, rect));
                        if i.thin.len() == 32768 {
                            i.flush_thin(g, &workers);
                        }
                    } else if i.bins.push(rect, INSTANCE | i.placements.len() as u32) {
                        i.placements.push(placement);
                    }
                },
                |page| {
                    let mut stats = RenderStatistics::default();
                    let mut solid = vec![];
                    let mut glass = vec![];
                    project(g, &page, &mut stats, &mut solid, &mut glass);
                    // Adjacent glyphs often share the same bins. Publish one
                    // ordered slice per run without moving its quads again.
                    let mut runs = Vec::new();
                    let mut last = None;
                    let mut start = 0;
                    for (k, q) in solid.iter().enumerate() {
                        let rect = Pyramid::rect(
                            g,
                            side,
                            crate::rasterizer::geometry::quad_bounds(&q.points),
                        );
                        if last != rect {
                            if let Some(prev) = last {
                                runs.push((prev, start..k as u32));
                            }
                            start = k as u32;
                            last = rect;
                        }
                    }
                    if let Some(rect) = last {
                        runs.push((rect, start..solid.len() as u32));
                    }
                    (
                        page.quads.len(),
                        stats,
                        solid.into_boxed_slice(),
                        runs,
                        glass,
                    )
                },
                |(submitted, stats, solid, runs, glass)| {
                    let i = &mut *index.borrow_mut();
                    i.submitted += submitted as u64;
                    merge_page_statistics(&mut i.stats, &stats);
                    let seq = i.seq;
                    i.seq += 2 * submitted;
                    if !runs.is_empty() {
                        let page = i.pages.len() as u32;
                        i.pages.push(solid);
                        for (rect, range) in runs {
                            i.bins.push_rect(rect, RUN | i.runs.len() as u32);
                            i.runs.push((seq + range.start as usize, page, range));
                        }
                    }
                    i.extend_glass(Self::triangles(g, seq, glass));
                },
                Some(&|normal| {
                    crate::rasterizer::project::visible_normal(&g.camera, normal, None, NO_TEXTURE)
                        .is_some()
                }),
            )
            .map_err(|e| RenderError::invalid(e.to_string()))?;
        let mut i = index.into_inner();
        i.flush_thin(g, &workers);
        i.thin = Vec::new();
        i.stats.culled_backfaces += prepared.supplement_statistics().unwrap().quads - i.submitted;
        // Project transparent triangles once. Keep their submission keys
        // even when culling thin or opaque placements finishes out of order.
        for batch in transparent.chunks(32768) {
            let chunks = workers.map(batch.chunks(512).collect(), |_, chunk| {
                let mut scratch = Scratch::default();
                let mut stats = RenderStatistics::default();
                let mut faces = Vec::new();
                let mut triangles = Vec::new();
                for p in chunk {
                    scratch.project_placement(g, &i, p, &mut stats);
                    if !scratch.solid.is_empty() {
                        faces.push((p.seq, std::mem::take(&mut scratch.solid)));
                    }
                    triangles.extend(Self::triangles(g, p.seq, scratch.glass.drain(..)));
                }
                (stats, faces, triangles)
            });
            for (stats, faces, triangles) in chunks {
                merge_page_statistics(&mut i.stats, &stats);
                for (seq, solid) in faces {
                    i.insert(seq, solid);
                }
                i.extend_glass(triangles);
            }
        }
        if !i.glass.is_empty() {
            let mut regular = vec![];
            i.planes = deep::Planes::new(
                &i.glass,
                g.textures.unwrap(),
                &g.camera,
                g.options,
                &mut regular,
                |b, id| {
                    i.bins.push(b, PLANES | id);
                },
            );
            for batch in regular.chunks(32768) {
                let rects = workers.map(batch.chunks(512).collect(), |_, ids| {
                    ids.iter()
                        .filter_map(|&id| {
                            let pts = i.glass[id].cpu_geometry(&g.camera).0;
                            let b = bounds(&pts);
                            let area = edge(pts[0], pts[1], pts[2]);
                            let [x, y, u, v] = crate::rasterizer::geometry::sample_rect(b, area);
                            let rect = [
                                b[0].max(x as f64),
                                b[1].max(y as f64),
                                b[2].min(u as f64 + 0.5),
                                b[3].min(v as f64 + 0.5),
                            ];
                            if x > u || y > v {
                                return None;
                            }
                            Pyramid::rect(g, side, rect).map(|r| (r, GLASS | id as u32))
                        })
                        .collect::<Vec<_>>()
                });
                for (rect, id) in rects.into_iter().flatten() {
                    i.bins.push_rect(rect, id);
                }
            }
        }
        Ok(i)
    }
    fn insert(&mut self, seq: usize, solid: Vec<QuadRender<Point>>) {
        for (j, q) in solid.into_iter().enumerate() {
            if self.bins.push(
                crate::rasterizer::geometry::quad_bounds(&q.points),
                self.solid.len() as u32,
            ) {
                self.solid_order.push(seq + j);
                self.solid.push(q);
            }
        }
    }
    fn triangles(
        g: &Grid,
        seq: usize,
        glass: impl IntoIterator<Item = Triangle>,
    ) -> impl Iterator<Item = (usize, Triangle)> {
        glass.into_iter().enumerate().filter_map(move |(j, t)| {
            let [a, b, c] = t.cpu_geometry(&g.camera).0;
            (edge(a, b, c).abs() >= 1e-12).then_some((seq + j, t))
        })
    }
    fn extend_glass(&mut self, triangles: impl IntoIterator<Item = (usize, Triangle)>) {
        let iter = triangles.into_iter();
        let n = iter.size_hint().0;
        self.glass_order.reserve(n);
        self.glass.reserve(n);
        for (order, t) in iter {
            self.glass_order.push(order);
            self.glass.push(t);
        }
    }
    fn triangle<'b>(&'b self, local: &'b [Triangle], i: usize) -> &'b Triangle {
        self.glass
            .get(i)
            .unwrap_or_else(|| &local[i - self.glass.len()])
    }
    pub(super) fn candidates(&self, g: &Grid, p: &mut Packet) {
        let xy = p.origin;
        let overlaps = |[x, y, u, v]: [f64; 4]| {
            x < xy[0] + p.w as f64 && y < xy[1] + p.h as f64 && u >= xy[0] - 0.5 && v >= xy[1] - 0.5
        };
        let scratch = &mut p.scratch;
        scratch.ids.clear();
        scratch.local.clear();
        scratch.roots.clear();
        scratch.pending.clear();
        for id in self.bins.at(xy) {
            if id & INSTANCE != 0 {
                let item = &self.placements[(id ^ INSTANCE) as usize];
                if item.rect.contains(&u16::MAX) || overlaps(item.rect.map(f64::from)) {
                    scratch.ids.push((item.seq, id));
                }
            } else if id & GLASS != 0 {
                let i = (id ^ GLASS) as usize;
                let t = &self.glass[i];
                let (pts, plane) = t.cpu_geometry(&g.camera);
                if !overlaps(bounds(&pts)) {
                    continue;
                }
                let near = plane.map_or_else(
                    || pts.iter().map(|v| v[2]).fold(f64::INFINITY, f64::min) - g.margin,
                    |plane| {
                        plane.nearest_depth(
                            &g.camera,
                            xy.map(|v| v as i32),
                            [xy[0] as i32 + p.w as i32 - 1, xy[1] as i32 + p.h as i32 - 1],
                        )
                    },
                );
                scratch
                    .pending
                    .push((near.min(t.depth_key), self.glass_order[i], i));
            } else if id & PLANES != 0 {
                scratch.roots.push(id ^ PLANES);
            } else if id & RUN != 0 {
                scratch.ids.push((self.runs[(id ^ RUN) as usize].0, id));
            } else if overlaps(crate::rasterizer::geometry::quad_bounds(
                &self.solid[id as usize].points,
            )) {
                scratch.ids.push((self.solid_order[id as usize], id));
            }
        }
        scratch.ids.sort_unstable();
    }
    pub(super) fn opaque(&self, g: &Grid, p: &mut Packet, s: &mut Stats) {
        let mut scratch = std::mem::take(&mut p.scratch);
        scratch.colors.clear();
        scratch.depths.clear();
        scratch.colors.extend(p.hits.iter().map(|h| h.color));
        scratch.depths.extend(p.hits.iter().map(|h| h.depth));
        let mut counters = TileCounters::default();
        let mut prev = None;
        for j in 0..scratch.ids.len() {
            let (_, id) = scratch.ids[j];
            if id & INSTANCE != 0 {
                let placement = &self.placements[(id ^ INSTANCE) as usize];
                let key = (placement.template, placement.origin, placement.translation);
                if prev == Some(key)
                    && self.templates[placement.template as usize]
                        .page
                        .quads
                        .iter()
                        .all(|q| q.layer == RenderLayer::Opaque)
                    && !g.textures.unwrap().has_entity_texture_passes()
                {
                    continue;
                }
                prev = Some(key);
                #[cfg(test)]
                {
                    s.projections += 1;
                }
                let mut stats = RenderStatistics::default();
                scratch.project(g, self, id ^ INSTANCE, &mut stats);
                for (i, t) in scratch.glass.drain(..).enumerate() {
                    let (pts, plane) = t.cpu_geometry(&g.camera);
                    let near = plane.map_or_else(
                        || pts.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min) - g.margin,
                        |plane| {
                            plane.nearest_depth(
                                &g.camera,
                                p.origin.map(|v| v as i32),
                                [
                                    p.origin[0] as i32 + p.w as i32 - 1,
                                    p.origin[1] as i32 + p.h as i32 - 1,
                                ],
                            )
                        },
                    );
                    scratch.pending.push((
                        near.min(t.depth_key),
                        placement.seq + i,
                        self.glass.len() + scratch.local.len(),
                    ));
                    scratch.local.push(t);
                }
                let [x, y] = p.origin.map(|v| v as usize);
                if x <= placement.rect[0] as usize && y <= placement.rect[1] as usize {
                    merge_page_statistics(&mut s.entities, &stats);
                }
            }
            let mut tile = TileBuffer {
                camera: &g.camera,
                x0: p.origin[0] as u32,
                y0: p.origin[1] as u32,
                width: p.w as u32,
                height: p.h as u32,
                colors: &mut scratch.colors,
                depths: &mut scratch.depths,
                counters: &mut counters,
                textures: g.textures,
                filter: g.options.texture_filter,
            };
            if id & INSTANCE != 0 {
                for q in &scratch.solid {
                    tile.rasterize_quad(q);
                }
            } else if id & RUN != 0 {
                let (_, page, range) = &self.runs[(id ^ RUN) as usize];
                for q in &self.pages[*page as usize][range.start as usize..range.end as usize] {
                    tile.rasterize_quad(q);
                }
            } else {
                let q = &self.solid[id as usize];
                if j != 0
                    && q.layer == RenderLayer::Opaque
                    && !g.textures.unwrap().has_entity_texture_passes()
                {
                    let last = scratch.ids[j - 1].1;
                    if last & (INSTANCE | RUN) == 0
                        && self.solid[last as usize].layer == RenderLayer::Opaque
                        && self.solid[last as usize].points == q.points
                        && self.solid[last as usize].plane == q.plane
                    {
                        continue;
                    }
                }
                tile.rasterize_quad(q);
            }
        }
        for (k, h) in p.hits.iter_mut().enumerate() {
            h.color = scratch.colors[k];
            h.depth = scratch.depths[k];
            p.glass[k].retain(|l| l.depth < h.depth);
        }
        s.tests += counters.pixels_tested;
        s.hits += counters.pixels_written;
        p.scratch = scratch;
    }
    pub(super) fn glass(&self, g: &Grid, p: &mut Packet, s: &mut Stats) {
        let mut scratch = std::mem::take(&mut p.scratch);
        scratch.colors.resize(p.hits.len(), [0.; 4]);
        scratch.depths.clear();
        scratch.depths.extend(p.hits.iter().map(|h| h.depth));
        let mut counters = TileCounters::default();
        scratch
            .pending
            .sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        let mut next = 24;
        for (j, &(_, seq, i)) in scratch.pending.iter().enumerate() {
            let t = self.triangle(&scratch.local, i);
            let mut tile = TileBuffer {
                camera: &g.camera,
                x0: p.origin[0] as u32,
                y0: p.origin[1] as u32,
                width: p.w as u32,
                height: p.h as u32,
                colors: &mut scratch.colors,
                depths: &mut scratch.depths,
                counters: &mut counters,
                textures: g.textures,
                filter: g.options.texture_filter,
            };
            let owner = p.owners.len();
            let mut attempt = false;
            scratch
                .samples
                .collect_pass(&mut tile, t, |k, depth, color, additive| {
                    if t.large {
                        p.tail[k].large = p.tail[k].large.min(depth);
                    }
                    let list = &mut p.glass[k];
                    if list.len() > PREFIX {
                        return;
                    }
                    if list.len() == PREFIX {
                        p.overflow.push(k);
                    }
                    if owner == p.owners.len() {
                        p.owners.push(([i64::MAX; 3], seq));
                    }
                    list.push(Layer {
                        depth,
                        color,
                        additive,
                        owner,
                        key: t.depth_key,
                        large: t.large,
                    });
                    attempt |= list.len() == next;
                });
            if attempt
                && scratch.roots.is_empty()
                && !g.textures.unwrap().has_entity_texture_passes()
            {
                let Some(&(near, order, _)) = scratch.pending.get(j + 1) else {
                    break;
                };
                p.prove(g, near, order, s, true);
                next += 12;
                for (d, h) in scratch.depths.iter_mut().zip(&p.hits) {
                    *d = h.depth;
                }
                if scratch.depths.iter().all(|&d| d <= near) {
                    break;
                }
            }
        }
        if !scratch.roots.is_empty() {
            self.planes(g, p, s, &scratch.roots);
        }
        s.tests += counters.pixels_tested;
        s.hits += counters.pixels_written;
        p.scratch = scratch;
    }
}

impl Scratch {
    // Reuse one ordering of triangle references for the whole worker. The
    // reverse walk never allocates an entity fragment list per pixel.
    pub(super) fn merge(
        &mut self,
        g: &Grid,
        xy: [f64; 2],
        hit: &mut Hit,
        terrain: &[(f64, Hit)],
        limits: [f64; 2],
        large: bool,
    ) {
        let index = g.entities.as_ref().unwrap();
        let mut counters = TileCounters::default();
        let mut colors = [[0.; 4]];
        let mut depths = [hit.depth];
        let mut tile = TileBuffer {
            camera: &g.camera,
            x0: xy[0] as u32,
            y0: xy[1] as u32,
            width: 1,
            height: 1,
            colors: &mut colors,
            depths: &mut depths,
            counters: &mut counters,
            textures: g.textures,
            filter: g.options.texture_filter,
        };
        let [lo, hi] = limits;
        self.order.clear();
        index.planes.visit(
            &self.roots,
            &g.camera,
            [xy[0], xy[1], 0.],
            hit.depth,
            |id, d, _| {
                if d > lo && d <= hi {
                    self.order.push((d, index.glass_order[id], id));
                }
                hit.depth
            },
        );
        for &(near, seq, id) in &self.pending {
            if near > hi {
                break;
            }
            let t = index.triangle(&self.local, id);
            if large {
                self.samples.collect_pass(&mut tile, t, |_, d, _, _| {
                    if d > lo && d <= hi {
                        self.order.push((d, seq, id));
                    }
                });
            } else if t.depth_key > lo && t.depth_key <= hi {
                self.order.push((t.depth_key, seq, id));
            }
        }
        self.order
            .sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut blocks = terrain.iter().peekable();
        for &(key, _, id) in &self.order {
            while let Some(&(_, b)) = blocks.next_if(|(d, _)| d.total_cmp(&key).is_ge()) {
                composite(&mut hit.color, b.color, b.additive);
            }
            self.samples.collect_pass(
                &mut tile,
                index.triangle(&self.local, id),
                |_, _, c, add| composite(&mut hit.color, c, add),
            );
        }
        for (_, b) in blocks {
            composite(&mut hit.color, b.color, b.additive);
        }
    }
}
