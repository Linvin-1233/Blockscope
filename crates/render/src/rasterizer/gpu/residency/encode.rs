//! Page encoding for the residency session: the slot cap, the frustum test
//! for one page, and the per-quad split between the compact arena and the
//! full-record fallback. Pure CPU logic with no GPU state, so it is unit
//! tested without a device.

use super::compact;
use super::indexed::Fallback;
use super::instance;
use crate::{Camera, RenderOptions};
use blockscope_mesh::{MeshPage, RenderLayer};

/// Blocks of slack around a page when testing it against the viewport, so a
/// page whose blocks overhang its cell (plants, fences) is not culled early.
const PAGE_MARGIN: i32 = 3;

/// Maximum quads one page may hold in the arena. A 16^3 page of full cubes
/// exposes at most 3 * 16^3 faces (a checkerboard), but a material catalog
/// page has far more: on `000001` the per-page drawable count is p50 34,437
/// and max 35,568 over a 128-page sample (stairs, fences, plants, and other
/// partial models emit many quads per block). The cap is 9 * 16^3 = 36,864
/// so the observed maximum fits; a page above it sends every quad to the
/// fallback so the image never depends on the cap.
pub(super) const SLOT_QUADS: usize = 9 * 16 * 16 * 16;
pub(super) const COMPACT_QUAD_BYTES: usize = std::mem::size_of::<compact::CompactQuad>();

/// Bytes one arena slot reserves. Kept for the encode tests; the session
/// charges size classes now.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) const fn slot_bytes() -> u64 {
    (SLOT_QUADS * COMPACT_QUAD_BYTES) as u64
}

/// One page's encoded geometry, before it is placed in the arena.
pub(super) struct LayerRecords {
    /// Qualifying quads as compact records, grouped by face group.
    pub(super) compact: Vec<compact::CompactQuad>,
    /// `(first, count)` per compact face group, relative to the page.
    pub(super) compact_ranges: [(u32, u32); compact::COMPACT_FACE_GROUPS],
    pub(super) compact_cutout: [u32; compact::COMPACT_FACE_GROUPS],
    /// Quads outside the grid format, in their original face-group order.
    pub(super) fallback: Fallback,
    /// `(first, count)` per instance face group, relative to the page.
    pub(super) fallback_ranges: [(u32, u32); instance::FACE_GROUP_COUNT],
    pub(super) fallback_cutout: [u32; instance::FACE_GROUP_COUNT],
}

impl LayerRecords {
    /// Exact bytes the records occupy, before class or stride rounding.
    /// This is what the host cache charges.
    pub(super) fn record_bytes(&self) -> u64 {
        self.compact.len() as u64 * COMPACT_QUAD_BYTES as u64 + self.fallback.data().len() as u64
    }

    // Keep view-dependent admission and depth-band decisions independent of
    // the transport format: changing order also changes equal-depth winners.
    pub(super) fn logical_bytes(&self) -> u64 {
        (self.compact.len() * COMPACT_QUAD_BYTES
            + self.fallback.len() * size_of::<instance::GpuQuad>()) as u64
    }
}

pub(super) struct PageRecords {
    pub(super) opaque: LayerRecords,
    pub(super) translucent: LayerRecords,
}

impl PageRecords {
    pub(super) fn record_bytes(&self) -> u64 {
        self.opaque.record_bytes() + self.translucent.record_bytes()
    }
}

/// Whether a 16^3 page at `origin` can intersect the viewport.
pub(super) fn page_visible(origin: [i32; 3], camera: &Camera, width: u32, height: u32) -> bool {
    let center = camera.project(origin.map(|x| f64::from(x) + 8.0));
    let extent = |axis: [f64; 3]| {
        (8.0 + f64::from(PAGE_MARGIN)) * camera.scale() * axis.iter().map(|v| v.abs()).sum::<f64>()
    };
    let x = extent(camera.right());
    let y = extent(camera.up());
    center[0] >= -x
        && center[0] <= f64::from(width) + x
        && center[1] >= -y
        && center[1] <= f64::from(height) + y
}

/// Encode one page as compact records grouped by face group. Records are
/// page-local (`region_origin` is the page origin) so the page can live in
/// any arena slot; the slot's region uniform carries the page origin.
///
/// Quads that do not qualify keep the full `GpuQuad` record in the
/// fallback, grouped by the instance pipeline's seven face groups. The
/// split is per quad, exactly as the offline arena splits a region. If the
/// compact count exceeds `slot_quads`, the whole page moves to the
/// fallback so a page never straddles the cap.
pub(super) fn encode_page(
    page: &MeshPage,
    options: &RenderOptions,
    frame_origin: [i32; 3],
    slot_quads: usize,
) -> PageRecords {
    PageRecords {
        opaque: encode_layer(page, options, frame_origin, slot_quads, false),
        translucent: encode_layer(page, options, frame_origin, slot_quads, true),
    }
}

fn encode_layer(
    page: &MeshPage,
    options: &RenderOptions,
    frame_origin: [i32; 3],
    slot_quads: usize,
    translucent: bool,
) -> LayerRecords {
    let mut groups: [Vec<compact::CompactQuad>; compact::COMPACT_FACE_GROUPS] =
        std::array::from_fn(|_| Vec::new());
    let mut fallback_groups: [Vec<instance::GpuQuad>; instance::FACE_GROUP_COUNT] =
        std::array::from_fn(|_| Vec::new());
    let page_offset = instance::page_offset(page.origin, frame_origin);
    let mut compact_count = 0usize;
    let mut overflow = false;

    for quad in &page.quads {
        if (quad.layer == RenderLayer::Translucent) != translucent {
            continue;
        }
        match compact::qualify(page, quad, page.origin, options) {
            Some(record) => {
                if compact_count < slot_quads {
                    groups[compact::face_group(record)].push(record);
                    compact_count += 1;
                } else {
                    overflow = true;
                }
            }
            None => {
                let normal = page.quad_normal(quad);
                fallback_groups[instance::face_group_from_normal(normal)].push(
                    instance::encode_quad(quad, page, normal, page_offset, options),
                );
            }
        }
    }

    if overflow {
        // Past the cap: move the compact records back to the fallback so
        // the page is one contiguous slice of full records.
        groups = std::array::from_fn(|_| Vec::new());
        fallback_groups = std::array::from_fn(|_| Vec::new());
        for quad in page
            .quads
            .iter()
            .filter(|quad| (quad.layer == RenderLayer::Translucent) == translucent)
        {
            let normal = page.quad_normal(quad);
            fallback_groups[instance::face_group_from_normal(normal)].push(instance::encode_quad(
                quad,
                page,
                normal,
                page_offset,
                options,
            ));
        }
    }

    let mut compact = Vec::new();
    let mut compact_ranges = [(0u32, 0u32); compact::COMPACT_FACE_GROUPS];
    let mut compact_cutout = [0; compact::COMPACT_FACE_GROUPS];
    for (group, mut records) in groups.into_iter().enumerate() {
        compact_cutout[group] = records.iter().filter(|record| record.is_cutout()).count() as u32;
        let start = compact.len() as u32;
        compact.append(&mut records);
        compact_ranges[group] = (start, compact.len() as u32 - start);
    }
    let mut fallback = Vec::new();
    let mut fallback_ranges = [(0u32, 0u32); instance::FACE_GROUP_COUNT];
    let mut fallback_cutout = [0; instance::FACE_GROUP_COUNT];
    for (group, mut records) in fallback_groups.into_iter().enumerate() {
        fallback_cutout[group] = records
            .iter()
            .filter(|record| record.layer() == RenderLayer::Cutout.index() as u8)
            .count() as u32;
        let start = fallback.len() as u32;
        fallback.append(&mut records);
        fallback_ranges[group] = (start, fallback.len() as u32 - start);
    }
    LayerRecords {
        compact,
        compact_ranges,
        compact_cutout,
        fallback: Fallback::Full(fallback),
        fallback_ranges,
        fallback_cutout,
    }
}

#[cfg(test)]
mod tests {
    use super::{COMPACT_QUAD_BYTES, SLOT_QUADS, encode_page, slot_bytes};
    use crate::RenderOptions;
    use blockscope_mesh::{ColorBlockCatalog, MeshLimits, PageMesher};
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};

    /// A 16^3 checkerboard: every block shows three faces to air, which is
    /// the most quads any page of full cubes can have.
    fn checkerboard_page() -> blockscope_mesh::MeshPage {
        let mut values = Vec::with_capacity(16 * 16 * 16);
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    values.push(((x + y + z) % 2) as u32);
                }
            }
        }
        let scene = Scene::new(
            SceneMetadata {
                litematic_version: 7,
                minecraft_data_version: 3700,
                ..Default::default()
            },
            vec![Region {
                name: "main".to_string(),
                origin: [0, 0, 0],
                size: [16, 16, 16],
                data_version: 3700,
                palette: vec![
                    BlockStateKey::simple("minecraft:air"),
                    BlockStateKey::simple("minecraft:stone"),
                ],
                states: PackedIndices::from_values(1, &values).unwrap(),
                block_entities: Vec::new(),
                entities: Vec::new(),
                pending_block_tick_count: 0,
                pending_fluid_tick_count: 0,
            }],
            Vec::new(),
        )
        .unwrap();
        let catalog = ColorBlockCatalog::default();
        let limits = MeshLimits::default();
        let mut mesher = PageMesher::new(&scene, &catalog, &limits, Default::default()).unwrap();
        mesher.build_page([0, 0, 0]).unwrap()
    }

    #[test]
    fn slot_holds_the_worst_case_page_of_cubes() {
        // 9 * 16^3 quads at 32 bytes each; sized from the measured
        // per-page maximum on 000001 (35,568), not the cube-only worst case.
        assert_eq!(SLOT_QUADS, 36_864);
        assert_eq!(slot_bytes(), 36_864 * COMPACT_QUAD_BYTES as u64);
    }

    #[test]
    fn a_full_cap_page_takes_the_arena_without_fallback() {
        let page = checkerboard_page();
        let records = encode_page(&page, &RenderOptions::default(), [0, 0, 0], SLOT_QUADS);
        let records = records.opaque;
        assert_eq!(records.compact.len(), 12_288);
        assert!(records.fallback.is_empty());
    }

    #[test]
    fn a_page_over_the_cap_moves_every_quad_to_the_fallback() {
        // One quad short of what the page needs: a page cannot straddle the
        // cap, so all of it goes to the fallback as full records.
        let page = checkerboard_page();
        let records = encode_page(&page, &RenderOptions::default(), [0, 0, 0], 12_288 - 1);
        let records = records.opaque;
        assert!(records.compact.is_empty());
        assert_eq!(records.fallback.len(), 12_288);
        // Fallback records are page-relative, so the count per group still
        // partitions the whole page.
        let total: u32 = records
            .fallback_ranges
            .iter()
            .map(|(_, count)| *count)
            .sum();
        assert_eq!(total as usize, 12_288);
    }

    #[test]
    fn an_off_grid_quad_goes_to_the_fallback_and_the_rest_stay_compact() {
        // The split is per quad, exactly as the offline arena splits a
        // region, so one non-qualifying quad never pushes a whole page of
        // qualifying block quads off the compact path.
        use blockscope_mesh::BillboardMode;
        let mut page = checkerboard_page();
        page.quads[0] = page.quads[0]
            .clone()
            .with_billboard(BillboardMode::Vertical);
        let records = encode_page(&page, &RenderOptions::default(), [0, 0, 0], SLOT_QUADS);
        let records = records.opaque;
        assert_eq!(records.compact.len(), 12_288 - 1);
        assert_eq!(records.fallback.len(), 1);
        assert_eq!(
            records
                .fallback_ranges
                .iter()
                .map(|(_, count)| *count)
                .sum::<u32>(),
            1
        );
    }

    #[test]
    fn compact_ranges_are_contiguous_and_partition_the_records() {
        let page = checkerboard_page();
        let records = encode_page(&page, &RenderOptions::default(), [0, 0, 0], SLOT_QUADS);
        let records = records.opaque;
        let mut expected_first = 0;
        for (first, count) in records.compact_ranges {
            assert_eq!(first, expected_first);
            expected_first += count;
        }
        assert_eq!(expected_first as usize, records.compact.len());
    }

    #[test]
    fn translucent_overflow_falls_back_without_changing_the_opaque_layer() {
        let mut page = checkerboard_page();
        for quad in &mut page.quads[1..] {
            quad.layer = blockscope_mesh::RenderLayer::Translucent;
        }
        let records = encode_page(&page, &RenderOptions::default(), [0, 0, 0], 1);
        assert_eq!(records.opaque.compact.len(), 1);
        assert!(records.opaque.fallback.is_empty());
        assert!(records.translucent.compact.is_empty());
        assert_eq!(records.translucent.fallback.len(), page.quads.len() - 1);
        assert_eq!(
            records.record_bytes(),
            32 + (page.quads.len() as u64 - 1) * 92
        );
    }
}
