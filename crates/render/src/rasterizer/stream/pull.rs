//! Block renderer. A packet walks dominant-axis slices in depth
//! order. Projection, AO and culling are shared by the samples in the packet.
use super::*;
use crate::rasterizer::{
    geometry::{edge, on_open_edge, open_edges},
    project::{spans_blocks, vertex_color},
    tile::{blend, sampler::Sampler},
};
use blockscope_mesh::{BlockCatalog, NO_TEXTURE, decode_uv, encode_uv, owner_index::RegionIndex};
use blockscope_mesh::{MeshStatistics, PageProgress};
use blockscope_scene::BlockStateKey;
use std::collections::HashMap;
use std::sync::Arc;
mod address;
mod count;
use packet::entities;
mod model;
mod packet;
mod pyramid;
mod space;
mod surfaces;
const N: usize = 32;
const PHASES: usize = N * N;
type Pos = [i64; 3];
type Point = [f64; 3];
type Color = [f32; 4];
struct Face<'a> {
    bounds: [f64; 4],
    portal: Option<blockscope_material::PortalEffect<'a>>,
    vertices: [[f32; 3]; 4],
    uv: [[f32; 2]; 4],
    colors: [Color; 4],
    texture: Option<Sampler<'a>>,
    cutout: bool,
    glass: bool,
    cull: Option<blockscope_mesh::FaceDirection>,
    ao: bool,
}
struct Model<'a> {
    shape: u16,
    repeatable: bool,
    backfaces: Vec<(Option<blockscope_mesh::FaceDirection>, RenderLayer)>,
    local: bool,
    masked: bool,
    known: bool,
    dynamic: bool,
    pure_water: Option<bool>,
    faces: Vec<Face<'a>>,
    masks: Arc<[Option<Box<[u64; PHASES]>>; 49]>,
    solid: bool,
    radius: Point,
}
struct Footprint {
    offsets: Box<[u64; PHASES]>,
    stripes: [u32; 2],
}
struct Grid<'a> {
    columns: Option<packet::columns::Columns>,
    entities: Option<Arc<entities::Index<'a>>>,
    suppressed: Option<&'a std::collections::BTreeSet<Pos>>,
    overhangs: Option<pyramid::Overhangs>,
    margin: f64,
    depth_pad: f64,
    seen: count::Seen,
    surfaces: Option<blockscope_mesh::SurfaceCatalog>,
    scene: &'a Scene,
    index: RegionIndex<'a>,
    address: Option<address::Address>,
    space: space::Space,
    camera: Camera,
    options: &'a RenderOptions,
    textures: Option<&'a TextureSet>,
    models: Vec<Model<'a>>,
    ids: model::Ids<'a>,
    palette: Vec<usize>,
    single_fraction: f64,
    offsets: [u64; PHASES],
    footprints: Vec<Footprint>,
    extended: Option<Box<[u64; PHASES]>>,
    axis: usize,
    slope: Point,
    radius: Point,
    background: Color,
    large_glass: bool,
}
#[derive(Default)]
struct Stats {
    cache: count::Cache,
    entities: RenderStatistics,
    backfaces: [u64; 3],
    mesh: MeshStatistics,
    textured: u64,
    layers: u64,
    cells: u64,
    faces: u64,
    tests: u64,
    hits: u64,
    cert: u64,
    #[cfg(test)]
    projections: u64,
    #[cfg(test)]
    reverse_cells: u64,
}
impl StreamingRenderer<'_> {
    #[cfg(test)]
    pub(crate) fn pull(
        scene: &Scene,
        options: &RenderOptions,
        catalog: &dyn BlockCatalog,
        textures: &TextureSet,
        progress: Option<PageProgress<'_>>,
    ) -> Result<(RenderOutput, MeshStatistics), RenderError> {
        Self::walk(scene, options, catalog, textures, progress, None, None)
    }

    /// Render the source scene using the remaining geometry budget from preparation.
    pub fn pull_prepared(
        options: &RenderOptions,
        prepared: &blockscope_entity_mesh::PreparedSceneStream,
        progress: Option<PageProgress<'_>>,
    ) -> Result<(RenderOutput, MeshStatistics), RenderError> {
        Self::walk(
            prepared.scene(),
            options,
            &prepared.block_catalog(),
            &prepared.textures,
            progress,
            Some(prepared),
            None,
        )
    }

    /// Repeat a fixed camera with its immutable projection. The closure
    /// binds the options and scene together; counters and pixels stay local.
    pub fn fixed_view<'a>(
        options: &'a RenderOptions,
        prepared: &'a blockscope_entity_mesh::PreparedSceneStream<'_>,
    ) -> impl FnMut(Option<PageProgress<'_>>) -> Result<(RenderOutput, MeshStatistics), RenderError> + 'a
    {
        let mut index = None;
        move |progress| {
            Self::walk(
                prepared.scene(),
                options,
                &prepared.block_catalog(),
                &prepared.textures,
                progress,
                Some(prepared),
                Some(&mut index),
            )
        }
    }

    fn walk<'a>(
        scene: &'a Scene,
        options: &'a RenderOptions,
        catalog: &dyn BlockCatalog,
        textures: &'a TextureSet,
        progress: Option<PageProgress<'_>>,
        prepared: Option<&'a blockscope_entity_mesh::PreparedSceneStream>,
        fixed_index: Option<&mut Option<Arc<entities::Index<'a>>>>,
    ) -> Result<(RenderOutput, MeshStatistics), RenderError> {
        let limits = prepared
            .map(|p| {
                p.pull_limits().ok_or_else(|| {
                    RenderError::invalid(
                        "pull requires unmerged, unquantized, unstructured geometry",
                    )
                })
            })
            .transpose()?;
        let start = timer();
        let mipmaps = crate::rasterizer::MipmapCheck::new(Some(textures));
        options.validate()?;
        let camera = Camera::new(&scene.bounds, options)?;
        let factor = options.supersample as usize;
        let scale = camera.scale();
        let d = camera.forward();
        let axis = (0..3)
            .max_by(|&i, &j| d[i].abs().total_cmp(&d[j].abs()))
            .unwrap();
        let axial = options.yaw % 90. == 0. && options.elevation == 0. && d[axis].abs() == 1.;
        // Approximate a projected cell, aligned to whole output pixels.
        // The lower bound keeps entity binning independent of subpixel rays.
        let side = factor
            * ((scale * 0.85 / factor as f64).round() as usize).clamp(8 / factor, 32 / factor);
        // Round fractional sample coverage across tiles instead of rounding
        // the grouping of the entire view in the same direction.
        let coverage = if axial {
            scale
        } else {
            scale * scale / side as f64
        };
        let single_fraction = (2. - coverage).clamp(0., 1.);
        let use_phases = single_fraction > 0. && !axial;
        let supplement =
            prepared.filter(|p| p.supplement_statistics().is_some_and(|s| s.quads != 0));
        let margin = 0.00001
            + f64::from(options.internal_width().max(options.internal_height()))
                * f64::from(f32::EPSILON)
                / scale;
        // The depth plane subtracts a world-space ray origin. Near a
        // parallel view its rounding error is divided by the small normal
        // component, even when coverage uses exact projected vertices.
        let extent = scene
            .bounds
            .min
            .into_iter()
            .chain(scene.bounds.max_exclusive)
            .map(|v| (v as f64).abs())
            .fold(1., f64::max);
        let error = if options.precision == RenderPrecision::Fast {
            2. * margin
        } else {
            8. * f64::EPSILON * extent
        };
        let depth_pad = d
            .into_iter()
            .map(f64::abs)
            .filter(|&v| v > 8. * f64::EPSILON)
            .map(|v| error / v)
            .fold(0., f64::max);
        let mut g = Grid {
            columns: None,
            entities: None,
            suppressed: prepared
                .map(|p| p.suppressed_blocks())
                .filter(|s| !s.is_empty()),
            overhangs: None,
            margin,
            depth_pad,
            seen: count::Seen::new(),
            surfaces: None,
            scene,
            index: RegionIndex::new(scene),
            address: None,
            space: Default::default(),
            camera,
            options,
            textures: Some(textures),
            models: vec![],
            ids: model::Ids::new(prepared.and_then(|p| p.model_ids())),
            palette: vec![],
            single_fraction,
            offsets: [0; PHASES],
            footprints: vec![],
            extended: None,
            axis,
            slope: d.map(|v| v / d[axis]),
            radius: [0.5; 3],
            large_glass: false,
            background: match options.background {
                Background::Solid(c) => c.to_array().map(|v| v as f32 / 255.),
                _ => [0.; 4],
            },
        };
        let mut offsets = [0; PHASES];
        let mut mask_bytes = 0;
        let mut cube_cached = false;
        let mut fallback = [0.; 3];
        let mut ordinary = [0.; 3];
        let mut extended = None;
        let mut shapes = HashMap::<_, usize>::new();
        let empty_masks = Arc::new(std::array::from_fn(|_| None));
        let cached = prepared.and_then(|p| p.view_models());
        let shared = cached
            .into_iter()
            .flatten()
            .map(|(r, slot, b)| (&scene.regions[*r].palette[*slot], Some(b)));
        let single = scene
            .regions
            .iter()
            .take(if cached.is_some() {
                0
            } else {
                scene.regions.len()
            })
            .flat_map(|r| r.used_palette().map(|(_, s)| (s, None)));
        for (s, resolved) in shared.chain(single) {
            let owned;
            let b = if let Some(b) = resolved {
                b
            } else {
                if !g.ids.insert(s, g.models.len()) {
                    continue;
                }
                owned = catalog.resolve(s);
                &owned
            };
            let dynamic = blockscope_mesh::is_pure_fluid(s)
                || (!b.occludes() && blockscope_mesh::needs_water_style(s))
                || blockscope_mesh::EndPortalSurface::from_state(s)
                    == Some(blockscope_mesh::EndPortalSurface::Gateway);
            // A small, free-standing surface can leave an open ray through
            // every slice even when the projected cell fills the packet.
            // No extra masks when the packet already traces individual
            // rays, or a projected unit face spans the entire packet.
            let porous = !axial
                && single_fraction < 1.
                && scale < side as f64
                && !dynamic
                && !b.model.is_full_cube
                && b.model.quads.iter().any(|q| q.cullface.is_none())
                && b.model.quads.iter().all(|q| {
                    q.layer.unwrap_or(b.layer) != RenderLayer::Translucent
                        && q.vertices
                            .iter()
                            .all(|p| p.iter().all(|v| (0.0..=16.).contains(v)))
                });
            let phases = use_phases || porous;
            let shape = phases.then(|| {
                (
                    dynamic,
                    porous,
                    b.model
                        .quads
                        .iter()
                        .map(|q| {
                            let layer = q.layer.unwrap_or(b.layer);
                            (
                                q.vertices.map(|v| v.map(f32::to_bits)),
                                q.normal.map(f32::to_bits),
                                layer.index(),
                                (layer == RenderLayer::Cutout)
                                    .then(|| (q.texture, q.uv.map(|v| v.map(f32::to_bits)))),
                            )
                        })
                        .collect::<Vec<_>>(),
                )
            });
            let prior = shape.as_ref().and_then(|key| shapes.get(key)).copied();
            let mut m = Model {
                shape: 0,
                repeatable: false,
                backfaces: vec![],
                local: false,
                masked: phases
                    && prior.is_none()
                    && (mask_bytes < 4 << 20 || b.model.is_full_cube && !cube_cached)
                    && g.margin < 0.01,
                known: b.known,
                dynamic,
                pure_water: blockscope_mesh::is_pure_fluid(s)
                    .then(|| blockscope_mesh::needs_water_style(s)),
                faces: vec![],
                masks: if phases && prior.is_none() {
                    Arc::new(std::array::from_fn(|_| None))
                } else {
                    Arc::clone(&empty_masks)
                },
                solid: !s.is_air() && b.occludes(),
                radius: [0.5; 3],
            };
            let mut own = [0; PHASES];
            if !s.is_air() {
                m.prepare(&g, b, axis, &mut own);
            }
            if dynamic && m.masked {
                m.include_cell(&g, m.radius, &mut own);
            }
            m.local = m.radius.iter().any(|&r| r > 1.5);
            m.repeatable = !dynamic
                && m.radius.iter().all(|&r| r <= 0.50001)
                && !m.faces.is_empty()
                && m.faces.len() <= u64::BITS as usize
                && m.faces.iter().all(|f| !f.glass && f.portal.is_none());
            if let Some(i) = prior {
                let shared: &Model = g.models.get(i).unwrap();
                if m.repeatable {
                    m.shape = shared.shape;
                }
                m.masks = Arc::clone(&shared.masks);
                m.masked = true;
            } else if m.masked && !m.local {
                cube_cached |= b.model.is_full_cube && !m.faces.is_empty();
                mask_bytes += m.masks.iter().flatten().count() * PHASES * 8;
                if let Some(key) = shape {
                    shapes.insert(key, g.models.len());
                }
                // Only split a packet if the conservative projection has
                // actual gaps. Fast cutouts can cover every phase even
                // when much of the texture is transparent.
                if porous && m.repeatable && own.contains(&0) {
                    let mut stripes = [0; 2];
                    for (phase, &bits) in own.iter().enumerate() {
                        if bits != 0 {
                            stripes[0] |= 1 << (phase % N);
                            stripes[1] |= 1 << (phase / N);
                        }
                    }
                    mask_bytes += PHASES * 8;
                    g.footprints.push(Footprint {
                        offsets: Box::new(own),
                        stripes,
                    });
                    m.shape = g.footprints.len() as u16;
                }
                for (dst, bits) in offsets.iter_mut().zip(own) {
                    *dst |= bits;
                }
            } else if use_phases && g.margin < 0.01 && !m.local && (dynamic || !m.faces.is_empty())
            {
                // Widen the search only in packets covered by protruding bricks.
                let (radius, bits) = if m.radius.iter().any(|&r| r > 0.50001) {
                    let wide = extended.get_or_insert_with(|| Box::new([0; PHASES]));
                    (&mut fallback, wide.as_mut())
                } else {
                    (&mut ordinary, &mut offsets)
                };
                if (0..3).any(|j| m.radius[j] > radius[j]) {
                    for (r, old) in m.radius.iter().zip(&mut *radius) {
                        *old = r.max(*old);
                    }
                    m.include_cell(&g, *radius, bits);
                }
            }
            g.large_glass |= m
                .faces
                .iter()
                .any(|f| f.glass && spans_blocks(&f.vertices.map(|v| v.map(f64::from))));
            for j in 0..3 {
                g.radius[j] = g.radius[j].max(m.radius[j]);
            }
            g.models.push(m);
        }
        if let Some(wide) = &mut extended {
            for (bits, ordinary) in wide.iter_mut().zip(offsets) {
                *bits |= ordinary;
            }
        }
        g.extended = extended;
        g.offsets = offsets;
        if axial {
            g.columns = Some(packet::columns::Columns::new(&g));
        }
        if g.models.iter().any(|m| m.dynamic) {
            g.surfaces = Some(blockscope_mesh::SurfaceCatalog::new(scene, catalog));
        }
        if let [r] = scene.regions.as_slice() {
            g.palette = r
                .palette
                .iter()
                .map(|s| g.ids.get(s).copied().unwrap_or(0))
                .collect();
        } else {
            g.address = address::Address::new(&g);
        }
        g.space = if let Some(cached) = prepared.and_then(|p| p.occupancy()) {
            space::Space::new(&g, side, cached)
        } else {
            let workers = Workers::new(if BARE_WASM {
                1
            } else {
                worker_count(options.threads, usize::MAX)
            });
            let owned = blockscope_mesh::occupancy::Occupancy::build(scene, &workers, |s| {
                let m = &g.models[g.ids[s]];
                !m.local && m.radius.iter().any(|&r| r > 0.50001)
            });
            space::Space::new(&g, side, &owned)
        };
        g.overhangs = pyramid::Overhangs::new(&g, side);
        if let Some(p) = supplement {
            g.entities = Some(match fixed_index {
                Some(Some(index)) => index.clone(),
                slot => {
                    let index = Arc::new(entities::Index::new(&g, p, side)?);
                    if let Some(slot) = slot {
                        *slot = Some(index.clone());
                    }
                    index
                }
            });
        }
        let build = ResolveTiming::elapsed(start);
        let (w, h) = (options.width as usize, options.height as usize);
        let mut rgba = vec![0; w * h * 4];
        let rows = (side / factor).max(1);
        let strips = h.div_ceil(rows);
        let threads = if BARE_WASM {
            1
        } else {
            worker_count(options.threads, strips)
        };
        let workers = Workers::new(threads);
        let completed = Mutex::new(0);
        if let Some(report) = progress {
            report(0, strips as u64);
        }
        let alloc = ResolveTiming::elapsed(start);
        // Claim one strip at a time. Unequal core speeds and uneven
        // projected coverage should not leave a long tail on one worker.
        let queue = Mutex::new(rgba.chunks_mut(rows * w * 4).enumerate());
        let result = workers.map(vec![(); threads], |_, ()| {
            let mut surfaces = surfaces::Cache::new(&g)?;
            let mut stats = Stats::default();
            let mut packet = packet::Packet::new(side);
            let mut buf = vec![0u8; side.max(factor).pow(2) * 4];
            let mut resolved = vec![0u8; rows * rows * 4];
            loop {
                let Some((strip, out)) = queue.lock().unwrap().next() else {
                    break;
                };
                let y = strip * rows;
                for x in (0..w).step_by(rows) {
                    (packet.span, packet.radius, packet.sky, packet.shape) =
                        g.space.at(x / rows, strip);
                    if packet.span[0] >= packet.span[1]
                        && g.entities.is_none()
                        && g.overhangs.is_none()
                        && g.background[3] == 0.
                    {
                        continue;
                    }
                    let prior = stats.hits;
                    let tw = rows.min(w - x);
                    let th = rows.min(h - y);
                    let sw = tw * factor;
                    let sh = th * factor;
                    packet.trace(
                        &g,
                        [(x * factor) as f64 + 0.5, (y * factor) as f64 + 0.5],
                        sw,
                        sh,
                        &mut stats,
                        &mut surfaces,
                    );
                    if stats.hits == prior && g.background[3] == 0. {
                        continue;
                    }
                    packet.write(&mut buf);
                    let pixels = if factor == 1 {
                        &buf[..]
                    } else {
                        let pixels = &mut resolved[..tw * th * 4];
                        pixels.fill(0);
                        crate::rasterizer::downsample::downsample_rows(
                            &buf,
                            sw as u32,
                            sh as u32,
                            tw as u32,
                            factor as u32,
                            0,
                            th as u32,
                            pixels,
                        );
                        &pixels[..]
                    };
                    for (dst, src) in out.chunks_mut(w * 4).zip(pixels.chunks(tw * 4)) {
                        dst[x * 4..(x + tw) * 4].copy_from_slice(src);
                    }
                }
                if let Some(report) = progress {
                    let mut done = completed.lock().unwrap();
                    *done += 1;
                    if *done < strips as u64 {
                        report(*done, strips as u64);
                    }
                }
            }
            Ok::<_, RenderError>(stats)
        });
        let mut totals = Stats::default();
        for s in result {
            let s = s?;
            merge_page_statistics(&mut totals.entities, &s.entities);
            totals.layers += s.layers;
            totals.cells += s.cells;
            totals.faces += s.faces;
            totals.tests += s.tests;
            totals.hits += s.hits;
            totals.cert += s.cert;
            #[cfg(test)]
            {
                totals.projections += s.projections;
                totals.reverse_cells += s.reverse_cells;
            }
            for (total, n) in totals.backfaces.iter_mut().zip(s.backfaces) {
                *total += n;
            }
            totals.textured += s.textured;
            totals.mesh.pages += s.mesh.pages;
            totals.mesh.quads += s.mesh.quads;
            totals.mesh.vertices += s.mesh.vertices;
            totals.mesh.opaque_quads += s.mesh.opaque_quads;
            totals.mesh.cutout_quads += s.mesh.cutout_quads;
            totals.mesh.translucent_quads += s.mesh.translucent_quads;
        }
        if std::env::var_os("BLOCKSCOPE_STREAM_TIMING").is_some() {
            eprintln!(
                "pull scale={} side={} models={} regions={} radius={:?} build={:?} alloc={:?} walk={:?} layers={} cells={} faces={} tests={} hits={} cert={}",
                g.camera.scale(),
                side,
                g.models.len(),
                scene.regions.len(),
                g.radius,
                build,
                alloc - build,
                ResolveTiming::elapsed(start) - alloc,
                totals.layers,
                totals.cells,
                totals.faces,
                totals.tests,
                totals.hits,
                totals.cert
            );
        }
        #[cfg(test)]
        crate::pull_tests::work::INDEX_BYTES.set(g.seen.index_bytes());
        #[cfg(test)]
        crate::pull_tests::WORK.set([
            totals.cells,
            totals.faces,
            totals.tests,
            totals.projections,
            totals.reverse_cells,
            mask_bytes as u64,
        ]);
        let tile = effective_tile_size(
            options.internal_width(),
            options.internal_height(),
            options.tile_size,
        );
        // Mesh reports include backfaces; render triangles exclude them.
        let mut mesh = totals.mesh;
        mipmaps.check()?;
        g.inventory(&mut mesh);
        let [opaque, cutout, glass] = totals.backfaces;
        let culled = opaque + cutout + glass;
        mesh.opaque_quads += opaque;
        mesh.cutout_quads += cutout;
        mesh.translucent_quads += glass;
        mesh.quads += culled;
        mesh.vertices += 4 * culled;
        let mut output = RenderOutput {
            width: options.width,
            height: options.height,
            rgba,
            statistics: RenderStatistics {
                width: options.width,
                height: options.height,
                internal_width: options.internal_width(),
                internal_height: options.internal_height(),
                supersample: options.supersample,
                backend_used: crate::RenderBackend::Cpu,
                tiles: u64::from(options.internal_width().div_ceil(tile))
                    * u64::from(options.internal_height().div_ceil(tile)),
                triangles: (mesh.quads - culled) * 2,
                culled_backfaces: culled,
                opaque_triangles: (mesh.opaque_quads - opaque) * 2,
                cutout_triangles: (mesh.cutout_quads - cutout) * 2,
                translucent_triangles: (mesh.translucent_quads - glass) * 2,
                textured_triangles: totals.textured * 2,
                pixels_tested: totals.tests,
                pixels_written: totals.hits,
                ..Default::default()
            },
        };
        if let Some(index) = &g.entities {
            merge_page_statistics(&mut output.statistics, &index.stats);
            merge_page_statistics(&mut output.statistics, &totals.entities);
        }
        if let Some(limits) = limits {
            for (n, max, unit) in [
                (mesh.quads, limits.max_quads, "quads"),
                (mesh.vertices, limits.max_vertices, "vertices"),
            ] {
                if n > max as u64 {
                    return Err(RenderError::new(
                        crate::RenderErrorCode::MeshLimitExceeded,
                        format!("mesh exceeds {max} {unit}"),
                    ));
                }
            }
        }
        if let Some(prepared) = prepared {
            prepared.add_supplement_statistics(&mut mesh);
        }
        count::finish(&mut mesh, progress, strips as u64);
        Ok((output, mesh))
    }
}
impl Grid<'_> {
    #[inline]
    fn lookup(&self, p: Pos) -> Option<usize> {
        if let [r] = self.scene.regions.as_slice() {
            let slot = blockscope_mesh::region_palette_id(r, p)?;
            return Some(self.palette[slot as usize]);
        }
        if let Some(a) = &self.address {
            return a.get(self, p);
        }
        let (id, slot) = self.index.cell(p)?;
        Some(self.ids[&self.scene.regions[id].palette[slot as usize]])
    }
    fn order(&self, p @ [x, y, z]: Pos, face: usize) -> [i64; 8] {
        if x == i64::MAX {
            return [x, 0, 0, 0, 0, 0, 0, face as i64];
        }
        let region = if self.scene.regions.len() == 1 {
            0
        } else {
            self.index.cell(p).unwrap().0 as i64
        };
        [
            x >> 4,
            y >> 4,
            z >> 4,
            region,
            y & 15,
            z & 15,
            x & 15,
            face as i64,
        ]
    }
    fn colors(&self, f: &Face, p: Pos) -> [Color; 4] {
        let Some(face) = f.cull.filter(|_| f.ao) else {
            return [f.colors[3]; 4];
        };
        let (s, t) = face.tangents();
        let solid = |p| self.lookup(p).is_some_and(|id| self.models[id].solid);
        f.vertices.map(|q| {
            if ![0., 1.].contains(&q[s]) || ![0., 1.].contains(&q[t]) {
                return f.colors[3];
            }
            let mut center: Pos = std::array::from_fn(|j| p[j] + face.offset()[j]);
            let mut side = center;
            side[s] += if q[s] == 0. { -1 } else { 1 };
            let first = solid(side);
            center[t] += if q[t] == 0. { -1 } else { 1 };
            let second = solid(center);
            side[t] = center[t];
            let ao = if first && second {
                0
            } else {
                3 - first as usize - second as usize - solid(side) as usize
            };
            f.colors[ao]
        })
    }
}
