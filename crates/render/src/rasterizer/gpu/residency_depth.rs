use super::super::block_visibility;
use super::super::instance;
use super::stream::{HostPage, StreamBuffer, StreamStats};
use super::*;
use crate::TextureFilter;
use crate::camera::GpuCamera;

const TILE: usize = 8;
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
}

impl DepthTiles {
    /// Returns the tiles plus the GPU wait (submit, map, poll) and the CPU
    /// reduction separately, so a trace can tell a transfer cost from a
    /// synchronization point.
    fn read(session: &PageResidencySession<'_>) -> Result<(Self, u64, u64), RenderError> {
        let started = Instant::now();
        let mut reduce_us = 0;
        let tiles = backend::read_back(
            &session.context.device,
            &session.context.queue,
            &session.targets.depth,
            &session.readback_buffer,
            session.width,
            session.height,
            session.row_stride,
            |bytes| {
                let reduce_started = Instant::now();
                let columns = (session.width as usize).div_ceil(TILE);
                let mut values = vec![0.0f32; columns * (session.height as usize).div_ceil(TILE)];
                for (y, row) in bytes
                    .chunks_exact(session.row_stride as usize)
                    .take(session.height as usize)
                    .enumerate()
                {
                    let depths: &[f32] = bytemuck::cast_slice(&row[..session.width as usize * 4]);
                    for (x, chunk) in depths.chunks(TILE).enumerate() {
                        let i = y / TILE * columns + x;
                        values[i] = chunk.iter().copied().fold(values[i], f32::max);
                    }
                }
                reduce_us = elapsed_us(reduce_started);
                Self { columns, values }
            },
        )
        .map_err(GpuFailure::into_error)?;
        let wait_us = elapsed_us(started).saturating_sub(reduce_us);
        Ok((tiles, wait_us, reduce_us))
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

pub(in super::super) struct Footprint {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
    near: f32,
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
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        let mut magnitude = 1.0;
        for (a, value) in offset.iter().enumerate() {
            magnitude +=
                value.abs() + camera.center[a].abs() + local_min[a].abs().max(local_max[a].abs());
        }
        for x in [local_min[0], local_max[0]] {
            for y in [local_min[1], local_max[1]] {
                for z in [local_min[2], local_max[2]] {
                    let point = camera.project(offset, [x, y, z]);
                    for a in 0..3 {
                        min[a] = min[a].min(point[a]);
                        max[a] = max[a].max(point[a]);
                    }
                }
            }
        }
        // Include rasterization rounding and the CPU/GPU difference in the
        // f32 dot products and camera-relative arithmetic. Near the precision
        // limit the larger rectangle and lower near depth simply cull less.
        let error = 32.0 * f32::EPSILON * magnitude;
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

// On a bandwidth-heavy frame, draw near depth bands first. Only geometry that
// is strictly hidden by this same camera's completed opaque draws is skipped.
// Keep survivors for the translucent pass, which runs after all opaque bands.
pub(super) fn draw_opaque(
    session: &PageResidencySession<'_>,
    stream: &StreamBuffer,
    pages: &mut Vec<HostPage<'_>>,
    camera: &GpuCamera,
    forward: [f64; 3],
    filter: TextureFilter,
    cold: &mut BTreeSet<[i32; 3]>,
) -> Result<StreamStats, RenderError> {
    let candidate_bytes: u64 = pages.iter().map(|(_, p)| p.opaque.record_bytes()).sum();
    if !probes_enabled() || candidate_bytes < PROBE_THRESHOLD {
        return stream.draw_layer(session, pages, forward, filter, false);
    }
    let trace = stream.trace();
    let mut ordered: Vec<_> = pages
        .iter()
        .map(|&page| (Footprint::project(page, camera, session.frame_origin), page))
        .collect();
    ordered.sort_by(|a, b| a.0.near.total_cmp(&b.0.near));
    pages.clear();
    let mut stats = StreamStats::default();
    let probe_started = Instant::now();
    let (mut depth, mut probe_wait_us, mut probe_reduce_us) = DepthTiles::read(session)?;
    let mut probe_us = elapsed_us(probe_started);
    if block_visibility::enabled() {
        let resident: Vec<_> = session
            .pages
            .iter()
            .filter(|(_, page)| page.last_wanted == session.selection.recomputes())
            .map(|(origin, page)| (*origin, page.records.as_ref()))
            .collect();
        block_visibility::sample_unit("resident", &resident, &depth, camera, session.frame_origin);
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
            if depth.hides(bounds) {
                cold.insert(page.0);
                band_hidden_pages += 1;
                band_hidden_bytes += page.1.opaque.record_bytes();
            } else {
                pages.push(*page);
            }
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
            );
        }
        let stream_started = Instant::now();
        let drawn = stream.draw_layer(session, &pages[start..], forward, filter, false)?;
        let band_stream_us = elapsed_us(stream_started);
        stream_us += band_stream_us;
        let mut band_probe_us = 0;
        if drawn.quads != 0 {
            let probe_started = Instant::now();
            let (tiles, wait_us, reduce_us) = DepthTiles::read(session)?;
            depth = tiles;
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
        stats.quads += drawn.quads;
        stats.cutout += drawn.cutout;
        stats.binds += drawn.binds;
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
    fn a_clear_tile_or_equal_depth_keeps_geometry_visible() {
        let mut tiles = DepthTiles {
            columns: 2,
            values: vec![0.1, 0.3, 0.4, 1.0],
        };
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
