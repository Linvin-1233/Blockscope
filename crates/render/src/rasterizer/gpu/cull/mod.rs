//! Page-level occlusion culling over a static scene.
//!
//! The scene is partitioned into 16^3 pages. A page graph records, for every
//! occupied page, which of its six faces are solid walls of opaque full cubes.
//! A parallel ray cannot cross such a face, so a breadth-first search from the
//! pages a ray enters through, stepping only across open faces, reaches every
//! page a ray can reach first. Pages it does not reach are hidden behind
//! opaque geometry and are not drawn.
//!
//! This is the section-graph traversal the Sodium renderer uses, reimplemented
//! from its described behavior; no code is copied.

use blockscope_mesh::ColorBlockCatalog;
use blockscope_scene::{BlockStateKey, Bounds, Region, Scene};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
mod dense;
mod faces;

/// Blocks along one page edge.
pub(super) const PAGE: i32 = 16;

/// Face order shared by the closed-face bitmask: -x, +x, -y, +y, -z, +z.
/// The opposite of face `d` is `d ^ 1`.
const OFFSETS: [[i32; 3]; 6] = [
    [-1, 0, 0],
    [1, 0, 0],
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
];

/// Bitmask with every face closed.
const ALL_CLOSED: u8 = 0b11_1111;

/// Block bounds of one page.
pub(super) fn page_bounds(page: [i32; 3]) -> Bounds {
    Bounds {
        min: page_origin(page).map(i64::from),
        max_exclusive: page.map(|value| i64::from(value) * i64::from(PAGE) + i64::from(PAGE)),
    }
}

/// Block origin of one page, the inverse of [`page_of`].
pub(super) fn page_origin(page: [i32; 3]) -> [i32; 3] {
    page.map(|value| value * PAGE)
}

/// Page containing a block position.
pub(super) fn page_of(position: [i64; 3]) -> [i32; 3] {
    [
        i32::try_from(position[0].div_euclid(i64::from(PAGE))).unwrap_or(i32::MAX),
        i32::try_from(position[1].div_euclid(i64::from(PAGE))).unwrap_or(i32::MAX),
        i32::try_from(position[2].div_euclid(i64::from(PAGE))).unwrap_or(i32::MAX),
    ]
}

/// The occluder classification lives in `crate::occluder` because the page
/// graph is behind the `gpu` feature and the diagnostics are behind
/// `diagnostics`, and neither implies the other. This adapter keeps every call
/// site unchanged.
pub(super) fn opaque_full_cube_predicate() -> impl Fn(&BlockStateKey) -> bool + use<> {
    let catalog = ColorBlockCatalog::default();
    move |state: &BlockStateKey| crate::occluder::is_opaque_full_cube(&catalog, state)
}

/// The production page-graph census, read-only, for the diagnostic to compare
/// against its own. Returns `(occupied pages, pages closed on all six faces)`
/// from `PageGraph`, which is the definition `wallPages` in the performance
/// notes reports.
#[cfg(all(feature = "gpu", feature = "diagnostics"))]
pub(crate) fn production_wall_summary(scene: &Scene) -> (usize, usize) {
    let graph = PageGraph::new(scene, opaque_full_cube_predicate());
    graph.wall_summary()
}

/// Page graph for one scene: the occupied pages and their closed faces.
pub(super) struct PageGraph {
    dense: std::sync::OnceLock<Option<dense::DenseFaces>>,
    /// Closed-face bitmask per occupied page. Absent pages are air, which is
    /// open on every face and never drawn.
    closed: BTreeMap<[i32; 3], u8>,
    /// Breadth-first search region in page coordinates, inclusive. The
    /// scene's page range plus one air page on every side so the region's
    /// boundary is always open.
    min: [i32; 3],
    max: [i32; 3],
}

/// Per-frame page culling result over the pages the mesh drew geometry for:
/// how many exist, which are in the frustum, and which of those the
/// occlusion search reached.
#[derive(Debug, Clone, Default)]
pub(super) struct PageCull {
    pub(super) total: u64,
    pub(super) frustum: BTreeSet<[i32; 3]>,
    pub(super) visible: BTreeSet<[i32; 3]>,
}

impl PageCull {
    /// Whether `page` is occupied, inside the frustum, and not reached. A
    /// page the graph does not know is never occluded.
    pub(super) fn is_occluded(&self, page: [i32; 3]) -> bool {
        self.frustum.contains(&page) && !self.visible.contains(&page)
    }
}

/// Page a camera position falls in. The orthographic camera has no position
/// of its own, so it is placed on the view axis one page in front of the
/// scene's nearest depth: `target - forward * distance`.
pub(super) fn camera_page(target: [f64; 3], forward: [f64; 3], distance: f64) -> [i32; 3] {
    let position = [
        target[0] - forward[0] * distance,
        target[1] - forward[1] * distance,
        target[2] - forward[2] * distance,
    ];
    page_of(position.map(|value| value.floor() as i64))
}

/// Depth extent of `bounds` along the camera's view axis.
pub(super) fn depth_span(bounds: &Bounds, camera: &crate::Camera) -> f64 {
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for x in [bounds.min[0] as f64, bounds.max_exclusive[0] as f64] {
        for y in [bounds.min[1] as f64, bounds.max_exclusive[1] as f64] {
            for z in [bounds.min[2] as f64, bounds.max_exclusive[2] as f64] {
                let depth = camera.project([x, y, z])[2];
                min = min.min(depth);
                max = max.max(depth);
            }
        }
    }
    max - min
}

/// Occupied pages a parallel ray can reach from the camera.
///
/// Roots are the region boundary faces the camera looks into, plus the
/// camera's own page when it is occupied. The orthographic image never shows
/// the far side of a closed enclosure, but a camera inside a build would
/// otherwise hide everything beside it, so the camera page costs one page
/// and buys that case. `camera_page` is supplied by the caller because the
/// residency and frame sessions place the camera from different bounds.
pub(super) fn visible_from(
    graph: &PageGraph,
    forward: [f64; 3],
    camera_page: Option<[i32; 3]>,
    frustum: &dyn Fn([i32; 3]) -> bool,
) -> BTreeSet<[i32; 3]> {
    let mut roots = graph.entry_pages(forward, frustum);
    if let Some(page) = camera_page
        && graph.is_occupied(page)
        && frustum(page)
    {
        roots.push(page);
    }
    graph.visible_pages(&roots, frustum)
}

/// Page culling for one frame over `drawable`, the pages the mesh drew
/// geometry for. `total` is `drawable.len()` in the frustum or not.
/// `camera` is the frame's camera; `target` is the resolved camera target
/// (option or scene centre).
///
/// `intersects_viewport` must be a geometric intersects-viewport test on the
/// page box, evaluated for any page including air: the search travels
/// through air outside `drawable`, so a set-membership test over `drawable`
/// would cut the paths visible pages depend on. `cull.rs` has a unit test
/// that pins this.
///
/// On an auto-fit camera every frustum page is visible. Otherwise the search
/// runs and a frustum page the graph knows but the search did not reach is
/// occluded. A page the graph does not know (entity geometry) is never
/// occluded.
pub(super) fn page_cull(
    graph: &PageGraph,
    camera: &crate::Camera,
    target: [f64; 3],
    bounds: &Bounds,
    auto_fit: bool,
    drawable: &BTreeSet<[i32; 3]>,
    intersects_viewport: &dyn Fn([i32; 3]) -> bool,
) -> PageCull {
    let frustum_pages: BTreeSet<[i32; 3]> = drawable
        .iter()
        .copied()
        .filter(|page| intersects_viewport(*page))
        .collect();
    let total = drawable.len() as u64;
    if auto_fit {
        return PageCull {
            visible: frustum_pages.clone(),
            frustum: frustum_pages,
            total,
        };
    }
    let forward = camera.forward();
    // The camera sits half the scene's depth plus one page in front of the
    // target, which is outside every page unless the camera is inside a
    // build of at least two pages' depth.
    let distance = depth_span(bounds, camera).mul_add(0.5, f64::from(PAGE));
    let camera_page = camera_page(target, forward, distance);
    let visible = if let Some(grid) = graph.dense.get_or_init(|| dense::DenseFaces::new(graph)) {
        let mut roots = graph.entry_pages(forward, intersects_viewport);
        if graph.is_occupied(camera_page) && intersects_viewport(camera_page) {
            roots.push(camera_page);
        }
        let state = grid.search(graph, &roots, intersects_viewport);
        frustum_pages
            .iter()
            .copied()
            .filter(|&p| !graph.is_occupied(p) || state[grid.index(p)] >= 2)
            .collect()
    } else {
        let reachable = visible_from(graph, forward, Some(camera_page), intersects_viewport);
        frustum_pages
            .iter()
            .copied()
            .filter(|page| !graph.is_occupied(*page) || reachable.contains(page))
            .collect()
    };
    PageCull {
        frustum: frustum_pages,
        visible,
        total,
    }
}

impl PageGraph {
    pub(super) fn entirely_in_view(&self, camera: &crate::Camera, width: u32, height: u32) -> bool {
        let low = self.min.map(|p| f64::from(p) * 16.0);
        let high = self.max.map(|p| f64::from(p + 1) * 16.0);
        [low[0], high[0]].into_iter().all(|x| {
            [low[1], high[1]].into_iter().all(|y| {
                [low[2], high[2]].into_iter().all(|z| {
                    let [sx, sy, _] = camera.project([x, y, z]);
                    (0.0..=f64::from(width)).contains(&sx)
                        && (0.0..=f64::from(height)).contains(&sy)
                })
            })
        })
    }
    /// Build the graph with one pass over every region palette and one pass
    /// over every block.
    pub(super) fn new(scene: &Scene, is_opaque_full_cube: impl Fn(&BlockStateKey) -> bool) -> Self {
        let mut closed = BTreeMap::new();
        for region in &scene.regions {
            // Palette flags first so the block loop only indexes a table.
            let mut flags = Vec::with_capacity(region.palette.len());
            for state in &region.palette {
                let non_air = !state.is_air();
                let opaque = non_air && is_opaque_full_cube(state);
                flags.push(u8::from(non_air) | (u8::from(opaque) << 1));
            }
            collect_region(region, &flags, &mut closed);
        }
        let (min, max) = region_extent(scene);
        Self {
            closed,
            min,
            max,
            dense: Default::default(),
        }
    }

    /// Occupied pages in the graph.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.closed.len()
    }

    /// Whether `page` holds blocks. Pages outside the graph are never culled.
    pub(super) fn is_occupied(&self, page: [i32; 3]) -> bool {
        self.closed.contains_key(&page)
    }

    /// Whether every block on every face of `page` is an opaque full cube.
    #[cfg(test)]
    pub(super) fn is_solid(&self, page: [i32; 3]) -> bool {
        self.closed
            .get(&page)
            .is_some_and(|mask| *mask == ALL_CLOSED)
    }

    /// Occupied pages, and how many of them are walls on all six faces.
    ///
    /// The ratio says whether page-level occlusion can help a scene at all:
    /// a material catalog mixes non-cube states through almost every page,
    /// so each face is open and the search reaches every page. A build has
    /// solid walls, floors, and roofs, and the ratio is high.
    pub(super) fn wall_summary(&self) -> (usize, usize) {
        let walls = self
            .closed
            .values()
            .filter(|mask| **mask == ALL_CLOSED)
            .count();
        (self.closed.len(), walls)
    }

    /// Occupied pages that pass `frustum`, in page order.
    #[cfg(test)]
    pub(super) fn frustum_pages(&self, frustum: &dyn Fn([i32; 3]) -> bool) -> BTreeSet<[i32; 3]> {
        self.closed
            .keys()
            .copied()
            .filter(|page| frustum(*page))
            .collect()
    }

    /// Pages a parallel ray can enter the search region through: the region
    /// boundary faces the camera looks into, restricted to the frustum.
    pub(super) fn entry_pages(
        &self,
        forward: [f64; 3],
        frustum: &dyn Fn([i32; 3]) -> bool,
    ) -> Vec<[i32; 3]> {
        // A ray travelling along `forward` leaves the region through a face
        // whose outward normal points against `forward`; those are the faces
        // it enters through when traced backwards from the scene.
        let mut pages = Vec::new();
        for (axis, &component) in forward.iter().enumerate() {
            if component == 0.0 {
                continue;
            }
            // Looking toward +axis: a ray enters through the low face.
            let enter_low = component > 0.0;
            pages.extend(
                self.boundary_slices(axis, enter_low)
                    .filter(|page| frustum(*page)),
            );
        }
        pages.sort_unstable();
        pages.dedup();
        pages
    }

    /// Every page on the region face at `axis`: the low face when
    /// `enter_low`, else the high face.
    fn boundary_slices(&self, axis: usize, enter_low: bool) -> impl Iterator<Item = [i32; 3]> + '_ {
        let fixed = if enter_low {
            self.min[axis]
        } else {
            self.max[axis]
        };
        let (a, b) = other_axes(axis);
        let (min_a, max_a) = (self.min[a], self.max[a]);
        let (min_b, max_b) = (self.min[b], self.max[b]);
        (min_a..=max_a).flat_map(move |value_a| {
            (min_b..=max_b).map(move |value_b| {
                let mut page = [0; 3];
                page[axis] = fixed;
                page[a] = value_a;
                page[b] = value_b;
                page
            })
        })
    }

    /// Pages reached from `roots` across open faces, restricted to `frustum`.
    /// Air pages are travelled through but not reported.
    ///
    /// `frustum` must be an intersects-viewport test on the page box: every
    /// page a visible ray passes through contains a point that projects into
    /// the viewport, so such a test never removes travel paths that a visible
    /// page depends on. A stricter filter can.
    pub(super) fn visible_pages(
        &self,
        roots: &[[i32; 3]],
        frustum: &dyn Fn([i32; 3]) -> bool,
    ) -> BTreeSet<[i32; 3]> {
        let mut seen = BTreeSet::new();
        let mut entered = BTreeSet::new();
        let mut queue = VecDeque::new();
        for &root in roots {
            if !self.in_region(root) || !frustum(root) {
                continue;
            }
            seen.insert(root);
            if entered.insert(root) {
                queue.push_back(root);
            }
        }
        while let Some(page) = queue.pop_front() {
            let closed = self.closed_mask(page);
            for (face, offset) in OFFSETS.iter().enumerate() {
                // A closed face is a wall: nothing behind it is visible
                // from this page.
                if closed & (1 << face) != 0 {
                    continue;
                }
                let next = [
                    page[0] + offset[0],
                    page[1] + offset[1],
                    page[2] + offset[2],
                ];
                if !self.in_region(next) || !frustum(next) {
                    continue;
                }
                // The neighbour's near face is seen from here.
                seen.insert(next);
                // Travel through it only when its face toward us is open.
                if self.closed_mask(next) & (1 << (face ^ 1)) != 0 {
                    continue;
                }
                if entered.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        seen.retain(|page| self.closed.contains_key(page));
        seen
    }

    fn closed_mask(&self, page: [i32; 3]) -> u8 {
        self.closed.get(&page).copied().unwrap_or(0)
    }

    fn in_region(&self, page: [i32; 3]) -> bool {
        (0..3).all(|axis| page[axis] >= self.min[axis] && page[axis] <= self.max[axis])
    }
}

/// Search region: the scene's page range widened by one page per side.
fn region_extent(scene: &Scene) -> ([i32; 3], [i32; 3]) {
    let min = page_of(scene.bounds.min).map(|value| value.saturating_sub(1));
    let last = scene.bounds.max_exclusive.map(|value| value - 1);
    let max = page_of(last).map(|value| value.saturating_add(1));
    (min, max)
}

fn other_axes(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

/// Per-region palette flag bits.
const NON_AIR: u8 = 1;
const OPAQUE: u8 = 2;

/// Decode one region sequentially and fold its pages into `closed`.
///
/// Packed indices run x fastest, then z, then y, matching the mesh builder's
/// `region_palette_id`. The region's pages are accumulated in a dense array
/// so the block loop pays no per-block map lookup, then merged.
fn collect_region(region: &Region, flags: &[u8], closed: &mut BTreeMap<[i32; 3], u8>) {
    let [size_x, size_y, size_z] = region.size;
    if size_x == 0 || size_y == 0 || size_z == 0 {
        return;
    }
    let origin = region.origin;
    // Per block coordinate: the page cell it belongs to inside the region's
    // page grid and the page faces it touches. Per cell: the world page.
    // Tables keep the block loop free of divisions and map lookups.
    let (cells_x, faces_x, pages_x) = axis_tables(0, origin[0], size_x);
    let (cells_y, faces_y, pages_y) = axis_tables(1, origin[1], size_y);
    let (cells_z, faces_z, pages_z) = axis_tables(2, origin[2], size_z);
    let count_x = pages_x.len();
    let count_z = pages_z.len();
    let count_y = pages_y.len();
    let cell_count = count_x * count_z * count_y;
    let mut dense = vec![ALL_CLOSED; cell_count];
    let mut occupied = vec![false; cell_count];
    let mut values = region.states.iter();
    for (local_y, cell_y) in cells_y.iter().enumerate() {
        for (local_z, cell_z) in cells_z.iter().enumerate() {
            for (local_x, cell_x) in cells_x.iter().enumerate() {
                let Some(value) = values.next() else {
                    break;
                };
                let Some(flag) = flags.get(value as usize) else {
                    continue;
                };
                let index = cell_y * count_x * count_z + cell_z * count_x + cell_x;
                if flag & NON_AIR != 0 {
                    occupied[index] = true;
                }
                // Anything that is not an opaque full cube, air included,
                // opens the faces it touches.
                if flag & OPAQUE == 0 {
                    let open = faces_x[local_x] | faces_y[local_y] | faces_z[local_z];
                    dense[index] &= !open;
                }
            }
        }
    }
    for (index, mask) in dense.iter().enumerate() {
        let cell_y = index / (count_x * count_z);
        let cell_z = (index / count_x) % count_z;
        let cell_x = index % count_x;
        let key = [pages_x[cell_x], pages_y[cell_y], pages_z[cell_z]];
        if !occupied[index] {
            // A later air region can open an earlier region's wall.
            if let Some(existing) = closed.get_mut(&key) {
                *existing = 0;
            }
            continue;
        }
        let mut mask = *mask;
        // A face is a wall only if this region covers its entire 16x16 area.
        let low = page_origin(key).map(i64::from);
        for axis in 0..3 {
            let end = origin[axis] + i64::from(region.size[axis]);
            if origin[axis] > low[axis] || end < low[axis] + i64::from(PAGE) {
                mask &= 3 << (axis * 2);
                if origin[axis] > low[axis] {
                    mask &= !(1 << (axis * 2));
                }
                if end < low[axis] + i64::from(PAGE) {
                    mask &= !(2 << (axis * 2));
                }
            }
        }
        // Overlapping regions merge conservatively: a face is closed only
        // when every region covering the page closes it.
        closed
            .entry(key)
            .and_modify(|existing| *existing &= mask)
            .or_insert(mask);
    }
}

/// Per block coordinate along one axis: the page cell inside the region, the
/// page faces the block touches, and the world page per cell. A region may
/// start mid-page. Face bits follow the `OFFSETS` order: axis 0 uses bits
/// 0/1, axis 1 bits 2/3, axis 2 bits 4/5.
fn axis_tables(axis: usize, origin: i64, size: u32) -> (Vec<usize>, Vec<u8>, Vec<i32>) {
    let mut cells = Vec::with_capacity(size as usize);
    let mut faces = Vec::with_capacity(size as usize);
    let mut pages = Vec::new();
    for local in 0..size {
        let world = origin + i64::from(local);
        let page = i32::try_from(world.div_euclid(i64::from(PAGE))).unwrap_or(i32::MAX);
        if pages.last() != Some(&page) {
            pages.push(page);
        }
        cells.push(pages.len() - 1);
        let in_page = world.rem_euclid(i64::from(PAGE));
        let mut bits = 0u8;
        if in_page == 0 {
            bits |= 1 << (axis * 2);
        }
        if in_page == i64::from(PAGE) - 1 {
            bits |= 1 << (axis * 2 + 1);
        }
        faces.push(bits);
    }
    (cells, faces, pages)
}

#[cfg(test)]
mod tests;
