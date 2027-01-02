use super::*;

impl Index<'_> {
    pub(in crate::rasterizer::stream::pull::packet) fn deferred(
        &self,
        set: &TextureSet,
        scratch: &Scratch,
    ) -> bool {
        let special = |texture| set.entity_texture_pass(texture).is_some();
        set.has_entity_texture_passes()
            && scratch.ids.iter().any(|&(_, id)| {
                if id & INSTANCE != 0 {
                    let p = &self.placements[(id ^ INSTANCE) as usize];
                    self.templates[p.template as usize]
                        .page
                        .quads
                        .iter()
                        .any(|q| special(q.texture))
                } else if id & RUN != 0 {
                    let (_, page, range) = &self.runs[(id ^ RUN) as usize];
                    self.pages[*page as usize][range.start as usize..range.end as usize]
                        .iter()
                        .any(|q| special(q.texture))
                } else {
                    special(self.solid[id as usize].texture)
                }
            })
    }
    pub(in crate::rasterizer::stream::pull::packet) fn opaque(
        &self,
        g: &Grid,
        p: &mut Packet,
        s: &mut Stats,
    ) {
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
                    && self.templates[placement.template as usize]
                        .page
                        .quads
                        .iter()
                        .all(|q| g.textures.unwrap().entity_texture_pass(q.texture).is_none())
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
                        self.regular.len() + scratch.local.len(),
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
                    && g.textures.unwrap().entity_texture_pass(q.texture).is_none()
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
}
