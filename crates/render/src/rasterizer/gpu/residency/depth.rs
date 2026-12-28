use super::super::block_visibility;
use super::super::instance;
use super::stream::{HostPage, StreamBuffer, StreamStats};
use super::*;
use crate::TextureFilter;
use crate::camera::GpuCamera;

pub(super) const TILE: usize = 8;
/// Depth bands the streamed opaque pass is split into. Each band costs one
/// depth probe, which is a queue drain; fewer bands cull less. The 2 to 24
/// band sweep in `docs/depth-bands-sweep-results.md` measured 16 as the
/// optimum for `000001` at 720p, and 16 bands is byte-identical to 12.
const DEPTH_BANDS: usize = 16;
const PROBE_THRESHOLD: u64 = 128 << 20;

// Measurement-only switch. `BLOCKSCOPE_RESIDENCY_PROBES=0` streams every
// candidate page without depth probes, so a run can price the probes by
// difference. Production behaviour is unchanged when the variable is unset.
fn probes_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("BLOCKSCOPE_RESIDENCY_PROBES").map_or(true, |value| value != "0")
    })
}

// Experiment knob: each band costs one queue drain, and fewer bands cull less.
// The default is the value this path has always used.
fn depth_bands() -> usize {
    static BANDS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BANDS.get_or_init(|| {
        std::env::var("BLOCKSCOPE_RESIDENCY_DEPTH_BANDS")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(DEPTH_BANDS)
            .max(1)
    })
}

// Each cell stores the farthest opaque depth of every pixel in its tile. A
// cutout hole or untouched pixel contributes clear depth (1.0). A single such
// pixel prevents the tile from hiding a page. Translucency never writes depth.
pub(in super::super) struct DepthTiles {
    columns: usize,
    values: Vec<f32>,
    // Half-open tile span per row. Only the initial probe includes the
    // resident draws; later probes refresh the footprints of new draws.
    dirty: Vec<std::ops::Range<usize>>,
}

impl DepthTiles {
    fn new(width: usize, height: usize) -> Self {
        let columns = width.div_ceil(TILE);
        let rows = height.div_ceil(TILE);
        Self {
            columns,
            values: vec![0.0; columns * rows],
            dirty: vec![0..columns; rows],
        }
    }

    fn mark_draw(&mut self, bounds: &Footprint) {
        for span in &mut self.dirty[bounds.top..=bounds.bottom] {
            span.start = span.start.min(bounds.left);
            span.end = span.end.max(bounds.right + 1);
        }
    }

    // Only finite depths can pass the Less test against the clear value.
    // Reduce fixed-size rows without a NaN check or a partial-tile branch per pixel.
    fn reduce(&mut self, depths: &[f32], width: usize, stride: usize) {
        let farther = |a: f32, b: f32| if a > b { a } else { b };
        for ((out, rows), span) in self
            .values
            .chunks_exact_mut(self.columns)
            .zip(depths.chunks(TILE * stride))
            .zip(&mut self.dirty)
        {
            if span.start >= span.end {
                continue;
            }
            let left = span.start * TILE;
            let right = (span.end * TILE).min(width);
            let out = &mut out[span.clone()];
            span.start = self.columns;
            span.end = 0;
            out.fill(0.0);
            for row in rows.chunks_exact(stride) {
                let (tiles, tail) = row[left..right].as_chunks::<TILE>();
                for (far, tile) in out.iter_mut().zip(tiles) {
                    *far = tile.iter().copied().fold(*far, farther);
                }
                if !tail.is_empty() {
                    let far = &mut out[tiles.len()];
                    *far = tail.iter().copied().fold(*far, farther);
                }
            }
        }
    }

    // Reuse the same map for every depth band. Report the GPU wait and host
    // reduction separately so CPU work is not attributed to synchronization.
    fn read(
        &mut self,
        session: &PageResidencySession<'_>,
        reducer: Option<&tiles::Reducer>,
    ) -> Result<(u64, u64), RenderError> {
        let started = Instant::now();
        let mut reduce_us = 0;
        if let Some(reducer) = reducer {
            reducer.read(session, &mut self.values)?;
        } else {
            backend::read_back(
                &session.context.device,
                &session.context.queue,
                &session.targets.depth,
                &session.readback_buffer,
                session.width,
                session.height,
                session.row_stride,
                |bytes| {
                    let reduce_started = Instant::now();
                    let stride = session.row_stride as usize / size_of::<f32>();
                    self.reduce(bytemuck::cast_slice(bytes), session.width as usize, stride);
                    reduce_us = elapsed_us(reduce_started);
                },
            )
            .map_err(GpuFailure::into_error)?;
        }
        // The mapped copy follows all prior writes on the same queue.
        // Do not drain it again for staging bytes already retired by this probe.
        if let Some(stream) = &session.stream {
            stream.retire_uploads();
        }
        let wait_us = elapsed_us(started).saturating_sub(reduce_us);
        Ok((wait_us, reduce_us))
    }

    // An oblique page's nearest corner and its screen rectangle are a loose
    // combination. Test the eight closed sub-boxes without splitting or
    // reordering geometry. A single uncertain box keeps the entire page.
    fn hides_parts(
        &self,
        offset: [f32; 3],
        min: [f32; 3],
        max: [f32; 3],
        camera: &GpuCamera,
    ) -> bool {
        // A triangle may span several boxes. Bound the rounding of all its
        // vertices by the whole page, not just the box being tested.
        let error = projection_error(offset, min, max, camera);
        let halves = |axis: usize| {
            let lo = min[axis];
            let hi = max[axis];
            let mid = (lo + hi) * 0.5;
            [[lo, mid], [mid, hi]]
        };
        for [x0, x1] in halves(0) {
            for [y0, y1] in halves(1) {
                for [z0, z1] in halves(2) {
                    let bounds = Footprint::project_padded(
                        offset,
                        [x0, y0, z0],
                        [x1, y1, z1],
                        camera,
                        error,
                    );
                    if !self.hides(&bounds) {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub(in super::super) fn hides(&self, bounds: &Footprint) -> bool {
        (bounds.top..=bounds.bottom).all(|y| {
            let start = y * self.columns;
            self.values[start + bounds.left..=start + bounds.right]
                .iter()
                .all(|&far| far < bounds.near)
        })
    }
}

#[derive(Clone, Copy)]
pub(in super::super) struct Footprint {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
    pub(super) near: f32,
}

fn projection_error(offset: [f32; 3], min: [f32; 3], max: [f32; 3], camera: &GpuCamera) -> f32 {
    let mut magnitude = 1.0;
    for (a, value) in offset.iter().enumerate() {
        magnitude += value.abs() + camera.center[a].abs() + min[a].abs().max(max[a].abs());
    }
    32.0 * f32::EPSILON * magnitude
}

impl Footprint {
    fn project(page: HostPage<'_>, camera: &GpuCamera, frame_origin: [i32; 3]) -> Self {
        let (origin, geometry) = page;
        Self::project_bounds(
            instance::page_offset(origin, frame_origin),
            geometry.min,
            geometry.max,
            camera,
        )
    }

    /// The same rule for an arbitrary page-local box, so the block-visibility
    /// diagnostic tests a block cube with production's own margins.
    pub(in super::super) fn project_bounds(
        offset: [f32; 3],
        local_min: [f32; 3],
        local_max: [f32; 3],
        camera: &GpuCamera,
    ) -> Self {
        let error = projection_error(offset, local_min, local_max, camera);
        Self::project_padded(offset, local_min, local_max, camera, error)
    }

    fn project_padded(
        offset: [f32; 3],
        local_min: [f32; 3],
        local_max: [f32; 3],
        camera: &GpuCamera,
        error: f32,
    ) -> Self {
        // Orthographic dot products are monotone in each coordinate. Use
        // their supporting corners, preserving the order of f32 operations.
        let project = |axis: [f32; 4], positive: bool, component: usize| {
            let corner = std::array::from_fn(|i| {
                if (axis[i] >= 0.0) == positive {
                    local_max[i]
                } else {
                    local_min[i]
                }
            });
            camera.project(offset, corner)[component]
        };
        // Screen Y increases in the opposite direction to the up vector.
        let min = [
            project(camera.right, false, 0),
            project(camera.up, true, 1),
            project(camera.forward, false, 2),
        ];
        let max = [project(camera.right, true, 0), project(camera.up, false, 1)];
        // Include rasterization rounding and the CPU/GPU difference in the
        // f32 dot products and camera-relative arithmetic. Near the precision
        // limit the larger rectangle and lower near depth simply cull less.
        let pad = 2.0 + error * camera.right[3];
        let tile = |p: f32, size: f32| (p.clamp(0.0, size - 1.0) as usize) / TILE;
        Self {
            left: tile(min[0] - pad, camera.size[0]),
            right: tile(max[0] + pad, camera.size[0]),
            top: tile(min[1] - pad, camera.size[1]),
            bottom: tile(max[1] + pad, camera.size[1]),
            near: min[2].clamp(0.0, 0.999999) - error / camera.size[3] - 1e-5,
        }
    }
}

impl PageResidencySession<'_> {
    pub(super) fn seed_visibility(&mut self, camera: &GpuCamera, forward: [f64; 3], missing: u64) {
        let shared = self.store().is_some();
        let Some(v) = &mut self.visibility else {
            return;
        };
        v.submitted = None;
        let selection = &self.page_cull.as_ref().unwrap().visible;
        let max = self.context.device.limits().max_storage_buffer_binding_size;
        if missing == 0
            || !self.direct_geometry_upload
            || !self.draw_bundles_enabled
            || !probes_enabled()
            // A view parallel to a grid plane can follow a seam for the
            // entire ray. Use the actual opaque depth instead of a sparse hint.
            || camera.forward[..3].iter().any(|d| d.abs() < 1e-5)
            || camera.right[3] > 5.0
            || camera.size[3] < 32.0
            || camera.center[..3].iter().any(|v| v.abs() >= 512.0)
            || selection.len() != self.drawable.len()
            || self.region_uniforms._buffer.size() > max
            || (!shared && self
                .retained
                .as_ref()
                .is_none_or(|pool| pool.buffer.size() > max))
            || self.compact_arena.buffer().size() > max
            || self.fallback_arena.buffer().size() > max
            || self.translucent_arenas.as_ref().is_some_and(|a| {
                a.compact.buffer().size() > max || a.fallback.buffer().size() > max
            })
        {
            return;
        }
        if block_visibility::enabled() {
            return;
        }
        // `visible` is the complete drawable set and the immutable host
        // index follows that same order. Resolve missing pages and sort once.
        let ram = self.ram.as_ref().unwrap();
        v.ordered.clear();
        v.resolved = 0;
        v.candidate_bytes = 0;
        for index in 0..ram.len() {
            let (origin, page) = ram.page(index);
            if self.pages.contains_key(&origin) {
                continue;
            }
            v.resolved += 1;
            if has_draws(page, forward) {
                v.ordered.push((
                    Footprint::project((origin, page), camera, self.frame_origin),
                    index,
                ));
                v.candidate_bytes += page.opaque.logical_bytes();
            }
        }
        if v.candidate_bytes < PROBE_THRESHOLD {
            return;
        }
        let step = v.ordered.len().div_ceil(depth_bands());
        let snapshots = v.ordered.len().div_ceil(step) + 1;
        let Some(reducer) = self
            .depth_reducer
            .get_or_init(|| tiles::Reducer::new(self))
            .as_ref()
        else {
            return;
        };
        if snapshots as u64 * reducer.size > self.readback_buffer.size() {
            return;
        }
        let v = self.visibility.as_mut().unwrap();
        v.ordered
            .sort_unstable_by(|a, b| a.0.near.total_cmp(&b.0.near).then_with(|| a.1.cmp(&b.1)));
        v.assign_limits(ram, step);
        v.seed(
            &self.context,
            &self.targets.depth_view,
            camera,
            &self.readback_buffer,
        );
    }
}

pub(super) fn has_draws(records: &PageRecords, forward: [f64; 3]) -> bool {
    [&records.opaque, &records.translucent].iter().any(|l| {
        l.compact_ranges
            .iter()
            .enumerate()
            .chain(l.fallback_ranges.iter().enumerate())
            .any(|(group, &(_, count))| count != 0 && instance::face_visible(group, forward))
    })
}

// On a bandwidth-heavy frame, draw near depth bands first. Only geometry that
// is strictly hidden by this same camera's completed opaque draws is skipped.
// Keep survivors for the translucent pass, which runs after all opaque bands.
pub(super) fn draw_opaque<'pages>(
    session: &'pages PageResidencySession<'_>,
    stream: &StreamBuffer,
    pages: &mut Vec<HostPage<'pages>>,
    camera: &GpuCamera,
    forward: [f64; 3],
    filter: TextureFilter,
    cold: &mut BTreeSet<[i32; 3]>,
) -> Result<StreamStats, RenderError> {
    let visibility = session.active_visibility();
    let candidate_bytes;
    let ordered: Vec<_>;
    if let Some(v) = visibility {
        let ram = session.ram.as_ref().unwrap();
        candidate_bytes = v.candidate_bytes;
        ordered = v
            .ordered
            .iter()
            .map(|&(bounds, i)| (bounds, ram.page(i)))
            .collect();
    } else {
        candidate_bytes = pages.iter().map(|(_, p)| p.opaque.logical_bytes()).sum();
        if !probes_enabled() || candidate_bytes < PROBE_THRESHOLD {
            return stream.draw_layer(session, pages, forward, filter, false, None);
        }
        let mut by_depth: Vec<_> = pages
            .drain(..)
            .map(|page| (Footprint::project(page, camera, session.frame_origin), page))
            .collect();
        by_depth.sort_by(|a, b| a.0.near.total_cmp(&b.0.near));
        ordered = by_depth;
    }
    let trace = stream.trace();
    let mut stats = StreamStats::default();
    let probe_started = Instant::now();
    let mut depth = DepthTiles::new(session.width as usize, session.height as usize);
    let reducer = session
        .depth_reducer
        .get_or_init(|| tiles::Reducer::new(session))
        .as_ref();
    // A verified prepass lets the CPU schedule bands without draining the
    // queue after each one. The real prefix depths are still needed to keep
    // next-frame admissions identical; collect those snapshots together.
    let mut prefixes = Vec::new();
    let mask = visibility
        .map(|v| v.mask(session).map(|mask| (v, mask)))
        .transpose()?
        // The directory can miss surfaces. If most pages passed, keep
        // refining with actual depth instead of flooding the upload cache.
        .filter(|(_, mask)| mask.iter().filter(|&&flag| flag != 0).count() * 3 < ordered.len() * 2);
    let seeded = mask.is_some();
    if let Some(reducer) = reducer {
        reducer.submit(session);
    }
    let (mut probe_wait_us, mut probe_reduce_us) = if seeded {
        (elapsed_us(probe_started), 0)
    } else {
        depth.read(session, reducer)?
    };
    let mut probe_us = elapsed_us(probe_started);
    if block_visibility::enabled() {
        let resident: Vec<_> = session
            .pages
            .iter()
            .filter(|(_, page)| page.last_wanted == session.selection.recomputes())
            .map(|(origin, page)| (*origin, page.records.as_ref()))
            .collect();
        block_visibility::sample_unit(
            "resident",
            &resident,
            &depth,
            camera,
            session.frame_origin,
            stream.rows(),
        );
    }
    let mut stream_us = 0;
    let mut probes = 1;
    let mut hidden_pages = 0;
    let mut hidden_bytes = 0;
    let step = ordered.len().div_ceil(depth_bands());
    for (index, band) in ordered.chunks(step).enumerate() {
        let start = pages.len();
        let mut band_hidden_pages = 0;
        let mut band_hidden_bytes = 0;
        for (bounds, page) in band {
            // Only the original whole-page test informs next-frame admission.
            // Refinement removes work from this frame, never changes cache order.
            if let Some((v, flags)) = &mask {
                if !v.hidden(page.0, flags) {
                    pages.push(*page);
                    continue;
                }
            } else if depth.hides(bounds) {
                cold.insert(page.0);
            } else {
                let offset = instance::page_offset(page.0, session.frame_origin);
                if !depth.hides_parts(offset, page.1.min, page.1.max, camera) {
                    if reducer.is_none() {
                        depth.mark_draw(bounds);
                    }
                    pages.push(*page);
                    continue;
                }
            }
            band_hidden_pages += 1;
            band_hidden_bytes += page.1.opaque.logical_bytes();
        }
        hidden_pages += band_hidden_pages;
        hidden_bytes += band_hidden_bytes;
        if block_visibility::enabled() {
            let band_pages: Vec<_> = pages[start..]
                .iter()
                .map(|(origin, geometry)| (*origin, geometry.records.as_ref()))
                .collect();
            block_visibility::sample_unit(
                &format!("band{index}"),
                &band_pages,
                &depth,
                camera,
                session.frame_origin,
                stream.rows(),
            );
        }
        let stream_started = Instant::now();
        let probe = reducer.map(|r| (r, if seeded { r.size * probes } else { 0 }));
        if seeded {
            prefixes.push(probes as usize - 1);
        }
        let drawn = stream.draw_layer(session, &pages[start..], forward, filter, false, probe)?;
        let band_stream_us = elapsed_us(stream_started);
        stream_us += band_stream_us;
        let mut band_probe_us = 0;
        if drawn.quads != 0 && seeded {
            probes += 1;
        } else if drawn.quads != 0 {
            let probe_started = Instant::now();
            let (wait_us, reduce_us) = depth.read(session, reducer)?;
            probe_wait_us += wait_us;
            probe_reduce_us += reduce_us;
            band_probe_us = elapsed_us(probe_started);
            probe_us += band_probe_us;
            probes += 1;
        }
        if trace {
            eprintln!(
                "band: index={index} considered={} hidden_pages={band_hidden_pages} hidden_bytes={band_hidden_bytes} staged_bytes={} staged_quads={} stream_us={band_stream_us} probe_us={band_probe_us}",
                band.len(),
                drawn.bytes,
                drawn.quads
            );
        }
        stats.bytes += drawn.bytes;
        stats.demand += drawn.demand;
        stats.quads += drawn.quads;
        stats.cutout += drawn.cutout;
        stats.binds += drawn.binds;
    }
    if let Some((v, _)) = mask {
        if let (Some(group), Some(retained)) = (v.approaching, &session.retained)
            && stats.bytes < stream.vertex_bytes()
        {
            let at = Instant::now();
            stats.bytes += retained.anticipate(session, pages, group)?;
            stream_us += elapsed_us(at);
        }
        let start = Instant::now();
        let size = reducer.unwrap().size;
        backend::map_readback(
            &session.context.device,
            &session.readback_buffer,
            size * probes,
            |bytes| {
                let mut last = None;
                let mut load = |i: usize, depth: &mut DepthTiles| {
                    if last != Some(i) {
                        let at = i * size as usize;
                        depth
                            .values
                            .copy_from_slice(bytemuck::cast_slice(&bytes[at..at + size as usize]));
                        last = Some(i);
                    }
                };
                for (band, prefix) in ordered.chunks(step).zip(prefixes) {
                    load(prefix, &mut depth);
                    for (bounds, page) in band {
                        if depth.hides(bounds) {
                            cold.insert(page.0);
                        }
                    }
                }
                load(probes as usize - 1, &mut depth);
            },
        )
        .map_err(GpuFailure::into_error)?;
        stream.retire_uploads();
        let us = elapsed_us(start);
        probe_us += us;
        probe_wait_us += us;
    }
    if let Some(ram) = &session.ram {
        for (&origin, page) in &session.pages {
            if page.last_wanted == session.selection.recomputes()
                && page.record_bytes() != 0
                && let Some(geometry) = ram.get(&origin)
                && depth.hides(&Footprint::project(
                    (origin, geometry),
                    camera,
                    session.frame_origin,
                ))
            {
                cold.insert(origin);
            }
        }
    }
    // Half-float blend accumulation is sensitive to summation order. Keep the
    // usual page order for glass even when the opaque pass visits depth bands.
    pages.sort_unstable_by_key(|(origin, _)| *origin);
    if trace {
        let diag = stream.diag();
        eprintln!(
            "overflow: depth_bands={} depth_probes={probes} depth_readback_wait_us={probe_us} depth_gpu_wait_us={probe_wait_us} depth_cpu_reduce_us={probe_reduce_us} stream_submit_wait_us={stream_us} bytes={} quads={} candidate_bytes={candidate_bytes} hidden_pages={hidden_pages} hidden_bytes={hidden_bytes} flushes={} staging_us={} encode_us={} upload_waits={} upload_wait_us={} vertex_bytes={} reserved_bytes={} backlog_bytes={} max_inflight_bytes={} max_outstanding_bytes={}",
            depth_bands(),
            stats.bytes,
            stats.quads,
            diag.flushes.get(),
            diag.staging_us.get(),
            diag.encode_us.get(),
            diag.upload_waits.get(),
            diag.upload_wait_us.get(),
            stream.vertex_bytes(),
            stream.reserved_bytes(),
            stream.backlog_bytes(),
            stream.max_inflight_bytes(),
            stream.max_outstanding_bytes(),
        );
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_tile_maxima_match_full_depth_across_odd_edges_and_reused_frames() {
        use blockscope_mesh::{ColorBlockCatalog, MeshLimits};
        use blockscope_scene::{BlockStateKey, PackedIndices, Region, SceneMetadata};

        let region = Region {
            name: "edges".into(),
            origin: [0; 3],
            size: [1; 3],
            data_version: 3700,
            palette: vec![BlockStateKey::simple("minecraft:stone")],
            states: PackedIndices::from_values(1, &[0]).unwrap(),
            block_entities: vec![],
            entities: vec![],
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        };
        let scene = Scene::new(SceneMetadata::default(), vec![region], vec![]).unwrap();
        let catalog = ColorBlockCatalog::default();
        let mesher =
            PageMesher::new(&scene, &catalog, &MeshLimits::default(), Default::default()).unwrap();
        let mut options = RenderOptions {
            width: 83,
            height: 75,
            padding: 1.0,
            supersample: 1,
            ..Default::default()
        };
        let mut session =
            match PageResidencySession::new(mesher, &scene, &options, None, 1, 16 << 20, 1) {
                Ok(session) => session,
                Err(e) if e.code == crate::RenderErrorCode::BackendUnavailable => return,
                Err(e) => panic!("{e}"),
            };
        session.enable_ram_geometry(1 << 20).unwrap();
        assert!(
            session
                .prepare_ram_geometry(std::time::Duration::ZERO)
                .unwrap()
        );
        let Some(reducer) = tiles::Reducer::new(&session) else {
            return;
        };
        let mut gpu = DepthTiles::new(83, 75);
        for (yaw, zoom) in [(45., 1.), (0., 3.), (225., 1.)] {
            options.yaw = yaw;
            options.camera_zoom = Some(zoom);
            session.render_frame_no_readback(&options).unwrap();
            let mut cpu = DepthTiles::new(83, 75);
            cpu.read(&session, None).unwrap();
            reducer.submit(&session);
            gpu.read(&session, Some(&reducer)).unwrap();
            assert!(gpu.values.iter().any(|&v| v < 1.0));
            assert_eq!(gpu.values.contains(&1.0), zoom == 1.);
            assert_eq!(gpu.values, cpu.values, "yaw {yaw}, zoom {zoom}");
        }
    }

    #[test]
    fn reduction_keeps_holes_at_tile_edges_and_ignores_row_padding() {
        let mut tiles = DepthTiles::new(11, 9);
        let mut pixels = [0.2; 16 * 9];
        for row in pixels.as_chunks_mut::<16>().0 {
            row[11..].fill(1.0);
        }
        pixels[7 * 16 + 7] = 1.0;
        pixels[10] = 0.6;
        pixels[8 * 16] = 0.5;
        pixels[8 * 16 + 10] = 0.7;
        tiles.reduce(&pixels, 11, 16);
        assert_eq!(tiles.values, [1.0, 0.6, 0.5, 0.7]);
        let mut footprint = Footprint {
            left: 1,
            right: 1,
            top: 0,
            bottom: 1,
            near: 0.0,
        };
        // One draw crosses the partial right and bottom tiles. A second
        // draw extends only the top span. The bottom left remains untouched.
        pixels[10] = 0.1;
        pixels[8 * 16 + 10] = 0.1;
        tiles.mark_draw(&footprint);
        footprint.left = 0;
        footprint.right = 0;
        footprint.bottom = 0;
        pixels[7 * 16 + 7] = 0.1;
        tiles.mark_draw(&footprint);
        tiles.reduce(&pixels, 11, 16);
        assert_eq!(tiles.values, [0.2, 0.2, 0.5, 0.2]);

        footprint.right = 1;
        footprint.bottom = 1;
        tiles.mark_draw(&footprint);
        pixels.fill(0.1);
        tiles.reduce(&pixels, 11, 16);
        assert_eq!(tiles.values, [0.1; 4]);
    }

    #[test]
    fn oblique_page_needs_all_sub_boxes_hidden_even_at_a_cutout() {
        let k = std::f32::consts::FRAC_1_SQRT_2;
        let camera = GpuCamera {
            right: [k, 0.0, k, 4.0],
            up: [0.0, 1.0, 0.0, 0.0],
            forward: [k, 0.0, -k, 0.0],
            center: [0.0; 4],
            size: [128.0, 128.0, -32.0, 64.0],
        };
        let mut tiles = DepthTiles::new(128, 128);
        let page = Footprint::project_bounds([-8.0; 3], [0.0; 3], [16.0; 3], &camera);
        // Only the left tip projects here, further away than the nearest corner.
        let tip = 7 * tiles.columns + 2;
        tiles.values[tip] = 0.39;
        assert!(!tiles.hides(&page));
        assert!(tiles.hides_parts([-8.0; 3], [0.0; 3], [16.0; 3], &camera));
        tiles.values[tip] = 1.0;
        assert!(!tiles.hides_parts([-8.0; 3], [0.0; 3], [16.0; 3], &camera));
    }

    #[test]
    fn a_clear_tile_or_equal_depth_keeps_geometry_visible() {
        let mut tiles = DepthTiles::new(16, 16);
        tiles.values.copy_from_slice(&[0.1, 0.3, 0.4, 1.0]);
        let box_ = Footprint {
            left: 0,
            right: 1,
            top: 0,
            bottom: 1,
            near: 0.5,
        };
        assert!(!tiles.hides(&box_));
        tiles.values[3] = 0.5;
        assert!(!tiles.hides(&box_));
        tiles.values[3] = 0.49;
        assert!(tiles.hides(&box_));
    }
}
