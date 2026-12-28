//! Diagnostic: the real block-level visibility ratio in the production session.
//!
//! Opt-in through `BLOCKSCOPE_RESIDENCY_BLOCK_VISIBILITY=1`; inert otherwise.
//! It reads records and depth tiles and spends CPU time. It never changes what
//! is staged, culled or drawn.
//!
//! For every drawn page it counts the opaque quads per block once and caches
//! the table, then samples `BLOCKSCOPE_BLOCK_SAMPLE` blocks per page and frame
//! and tests each block cube against the depth tiles with the same footprint
//! rule the page-level probe uses. The quad-weighted ratio over the sample is
//! an unbiased estimate of the page's ratio.

use super::residency::{DepthTiles, Footprint};
use super::{instance, residency_encode::PageRecords};
use crate::camera::GpuCamera;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

const PAGE_BLOCKS: i32 = 16;
const BLOCKS_PER_PAGE: usize = 16 * 16 * 16;

struct State {
    sample: usize,
    tables: HashMap<[i32; 3], Box<[u32; BLOCKS_PER_PAGE]>>,
    frame: u64,
    pages: u64,
    unit_quads: u64,
    sampled_blocks: u64,
    visible_blocks: u64,
    sampled_quads: u64,
    visible_quads: u64,
    micros: u64,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub(super) fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("BLOCKSCOPE_RESIDENCY_BLOCK_VISIBILITY").is_some())
}

fn sample_size() -> usize {
    std::env::var("BLOCKSCOPE_BLOCK_SAMPLE")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(64)
        .clamp(1, BLOCKS_PER_PAGE)
}

fn with_state<T>(run: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.is_none() {
            *state = Some(State {
                sample: sample_size(),
                tables: HashMap::new(),
                frame: 0,
                pages: 0,
                unit_quads: 0,
                sampled_blocks: 0,
                visible_blocks: 0,
                sampled_quads: 0,
                visible_quads: 0,
                micros: 0,
            });
        }
        state.as_mut().map(run)
    })
}

fn block_index(x: i32, y: i32, z: i32) -> usize {
    (x * PAGE_BLOCKS + y) as usize * PAGE_BLOCKS as usize + z as usize
}

/// The block a compact record belongs to: its origin in 1/16 units, clamped
/// into the page.
fn block_of_compact(origin: [i16; 4]) -> usize {
    let axis = |value: i16| {
        i32::from(value)
            .div_euclid(PAGE_BLOCKS)
            .clamp(0, PAGE_BLOCKS - 1)
    };
    block_index(axis(origin[0]), axis(origin[1]), axis(origin[2]))
}

/// The block a fallback record belongs to: its minimum corner, clamped into
/// the page.
fn block_of_fallback(positions: [[f32; 3]; 4]) -> usize {
    let mut min = [f32::INFINITY; 3];
    for corner in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(corner[axis]);
        }
    }
    let axis = |value: f32| (value.floor() as i32).clamp(0, PAGE_BLOCKS - 1);
    block_index(axis(min[0]), axis(min[1]), axis(min[2]))
}

fn build_table(records: &PageRecords, rows: &[[u32; 4]]) -> Box<[u32; BLOCKS_PER_PAGE]> {
    let mut table = Box::new([0u32; BLOCKS_PER_PAGE]);
    for record in &records.opaque.compact {
        table[block_of_compact(record.origin)] += 1;
    }
    records.opaque.fallback.visit_positions(rows, |positions| {
        table[block_of_fallback(positions)] += 1;
    });
    table
}

fn sample_indices(seed: u64, count: usize, out: &mut Vec<usize>) {
    out.clear();
    let mut state = seed | 1;
    while out.len() < count {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let index = (state % BLOCKS_PER_PAGE as u64) as usize;
        if !out.contains(&index) {
            out.push(index);
        }
    }
}

#[derive(Default)]
struct Unit {
    unit_quads: u64,
    sampled_blocks: u64,
    visible_blocks: u64,
    sampled_quads: u64,
    visible_quads: u64,
}

/// Start a frame: reset the per-frame counters.
pub(super) fn begin_frame() {
    if !enabled() {
        return;
    }
    with_state(|state| {
        state.frame += 1;
        state.pages = 0;
        state.unit_quads = 0;
        state.sampled_blocks = 0;
        state.visible_blocks = 0;
        state.sampled_quads = 0;
        state.visible_quads = 0;
        state.micros = 0;
    });
}

/// Sample one unit's pages against the tiles available when it is drawn.
pub(super) fn sample_unit(
    label: &str,
    pages: &[([i32; 3], &PageRecords)],
    tiles: &DepthTiles,
    camera: &GpuCamera,
    frame_origin: [i32; 3],
    rows: &[[u32; 4]],
) {
    if !enabled() || pages.is_empty() {
        return;
    }
    let started = Instant::now();
    let (frame, sample) = with_state(|state| (state.frame, state.sample)).unwrap_or((0, 64));
    let mut unit = Unit::default();
    let mut indices = Vec::new();

    for (origin, records) in pages {
        let offset = instance::page_offset(*origin, frame_origin);
        let seed = u64::from(origin[0] as u32)
            ^ (u64::from(origin[1] as u32) << 21)
            ^ (u64::from(origin[2] as u32) << 42)
            ^ frame.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        sample_indices(seed, sample, &mut indices);
        unit.unit_quads +=
            records.opaque.compact.len() as u64 + records.opaque.fallback.len() as u64;
        with_state(|state| {
            let table = state
                .tables
                .entry(*origin)
                .or_insert_with(|| build_table(records, rows));
            for index in &indices {
                let quads = u64::from(table[*index]);
                unit.sampled_blocks += 1;
                unit.sampled_quads += quads;
                let plane = PAGE_BLOCKS as usize * PAGE_BLOCKS as usize;
                let x = (*index / plane) as i32;
                let rest = *index % plane;
                let (y, z) = (
                    (rest / PAGE_BLOCKS as usize) as i32,
                    (rest % PAGE_BLOCKS as usize) as i32,
                );
                let footprint = Footprint::project_bounds(
                    offset,
                    [x as f32, y as f32, z as f32],
                    [x as f32 + 1.0, y as f32 + 1.0, z as f32 + 1.0],
                    camera,
                );
                if !tiles.hides(&footprint) {
                    unit.visible_blocks += 1;
                    unit.visible_quads += quads;
                }
            }
        });
    }

    let micros = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
    with_state(|state| {
        state.pages += pages.len() as u64;
        state.unit_quads += unit.unit_quads;
        state.sampled_blocks += unit.sampled_blocks;
        state.visible_blocks += unit.visible_blocks;
        state.sampled_quads += unit.sampled_quads;
        state.visible_quads += unit.visible_quads;
        state.micros += micros;
    });
    let quad_ratio = if unit.sampled_quads == 0 {
        0.0
    } else {
        unit.visible_quads as f64 / unit.sampled_quads as f64
    };
    let block_ratio = if unit.sampled_blocks == 0 {
        0.0
    } else {
        unit.visible_blocks as f64 / unit.sampled_blocks as f64
    };
    eprintln!(
        "block_visibility unit={label} pages={} unit_quads={} sampled_blocks={} visible_blocks={} sampled_quads={} visible_quads={} quad_ratio={quad_ratio:.4} block_ratio={block_ratio:.4} micros={micros}",
        pages.len(),
        unit.unit_quads,
        unit.sampled_blocks,
        unit.visible_blocks,
        unit.sampled_quads,
        unit.visible_quads,
    );
}

/// Print the frame summary, including the diagnostic's own cost.
pub(super) fn end_frame() {
    if !enabled() {
        return;
    }
    with_state(|state| {
        let ratio = if state.sampled_quads == 0 {
            0.0
        } else {
            state.visible_quads as f64 / state.sampled_quads as f64
        };
        eprintln!(
            "block_visibility frame={} pages={} unit_quads={} sampled_blocks={} visible_blocks={} sampled_quads={} visible_quads={} quad_ratio={ratio:.4} diagnostic_micros={}",
            state.frame,
            state.pages,
            state.unit_quads,
            state.sampled_blocks,
            state.visible_blocks,
            state.sampled_quads,
            state.visible_quads,
            state.micros,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rasterizer::gpu::compact::CompactQuad;
    use crate::rasterizer::gpu::residency_encode::LayerRecords;

    fn empty_layer() -> LayerRecords {
        LayerRecords {
            compact: Vec::new(),
            compact_ranges: [(0, 0); crate::rasterizer::gpu::compact::COMPACT_FACE_GROUPS],
            compact_cutout: [0; crate::rasterizer::gpu::compact::COMPACT_FACE_GROUPS],
            fallback: super::super::indexed::Fallback::Full(Vec::new()),
            fallback_ranges: [(0, 0); crate::rasterizer::gpu::instance::FACE_GROUP_COUNT],
            fallback_cutout: [0; crate::rasterizer::gpu::instance::FACE_GROUP_COUNT],
        }
    }

    fn compact(origin: [i16; 4]) -> CompactQuad {
        CompactQuad {
            origin,
            uv_rect: [0; 4],
            size: [1, 1],
            color: [255; 4],
            ao: [0; 4],
            texture: 0,
            packed: 0,
        }
    }

    #[test]
    fn a_compact_record_maps_to_its_origin_block() {
        assert_eq!(block_of_compact([0, 0, 0, 0]), 0);
        // 15/16 of a block is still inside block 0.
        assert_eq!(block_of_compact([15, 0, 0, 0]), 0);
        assert_eq!(block_of_compact([16, 0, 0, 0]), block_index(1, 0, 0));
        assert_eq!(block_of_compact([-1, 0, 0, 0]), 0);
        assert_eq!(block_of_compact([0, 0, 240, 0]), block_index(0, 0, 15));
    }

    #[test]
    fn a_fallback_record_maps_to_its_minimum_corner_block() {
        let near = [
            [0.5, 0.5, 0.5],
            [0.9, 0.5, 0.5],
            [0.5, 0.9, 0.5],
            [0.5, 0.5, 0.9],
        ];
        assert_eq!(block_of_fallback(near), 0);
        let far = [
            [2.5, 3.5, 4.5],
            [2.9, 3.5, 4.5],
            [2.5, 3.9, 4.5],
            [2.5, 3.5, 4.9],
        ];
        assert_eq!(block_of_fallback(far), block_index(2, 3, 4));
    }

    #[test]
    fn the_table_counts_opaque_quads_per_block() {
        let mut opaque = empty_layer();
        opaque.compact = vec![
            compact([0, 0, 0, 0]),
            compact([0, 0, 0, 0]),
            compact([32, 0, 0, 0]),
        ];
        let records = PageRecords {
            opaque,
            translucent: empty_layer(),
        };
        let table = build_table(&records, &[]);
        assert_eq!(table[0], 2);
        assert_eq!(table[block_index(2, 0, 0)], 1);
        assert_eq!(table.iter().sum::<u32>(), 3);
    }

    #[test]
    fn sampling_is_deterministic_and_distinct() {
        let mut first = Vec::new();
        let mut second = Vec::new();
        sample_indices(42, 64, &mut first);
        sample_indices(42, 64, &mut second);
        assert_eq!(first, second);
        let mut sorted = first.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 64);
    }
}
