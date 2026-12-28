//! Per-block counters for the cost-attribution diagnostic.

use super::grid::Grid;
use crate::Camera;
#[cfg(feature = "gpu")]
use crate::RenderOptions;
use blockscope_mesh::{
    ColorBlockCatalog, MeshLimits, MeshPage, MeshStatistics, Quad, QuadPositions, RenderLayer,
    build_mesh_streaming,
};
use blockscope_scene::Scene;

/// Bits per counter in [`Cell::counts`]. Six counters use 60 of the 64 bits.
pub const COUNTER_BITS: u32 = 10;
/// Largest value one counter can hold: 1023.
pub const COUNTER_MAX: u32 = (1 << COUNTER_BITS) - 1;
/// Counters per cell: three layers crossed with two record classes.
pub const COUNTER_COUNT: usize = 6;
/// Face groups: six axis directions plus unassigned normals, matching
/// `instance::FACE_GROUP_COUNT`.
pub const FACE_GROUP_COUNT: usize = 7;
/// Largest value one face-group counter can hold.
pub const FACE_GROUP_MAX: u32 = u16::MAX as u32;

/// Which of the six counters a quad lands in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuadSlot {
    OpaqueCompact = 0,
    OpaqueFallback = 1,
    CutoutCompact = 2,
    CutoutFallback = 3,
    TranslucentCompact = 4,
    TranslucentFallback = 5,
}

impl QuadSlot {
    pub const ALL: [Self; COUNTER_COUNT] = [
        Self::OpaqueCompact,
        Self::OpaqueFallback,
        Self::CutoutCompact,
        Self::CutoutFallback,
        Self::TranslucentCompact,
        Self::TranslucentFallback,
    ];

    /// The slot for a render layer and a record class.
    pub fn of(layer: RenderLayer, compact: bool) -> Self {
        match (layer, compact) {
            (RenderLayer::Opaque, true) => Self::OpaqueCompact,
            (RenderLayer::Opaque, false) => Self::OpaqueFallback,
            (RenderLayer::Cutout, true) => Self::CutoutCompact,
            (RenderLayer::Cutout, false) => Self::CutoutFallback,
            (RenderLayer::Translucent, true) => Self::TranslucentCompact,
            (RenderLayer::Translucent, false) => Self::TranslucentFallback,
        }
    }

    fn shift(self) -> u32 {
        self as u32 * COUNTER_BITS
    }
}

/// One block's contribution to every report section.
///
/// The fields add to 23 bytes and `size_of::<Cell>()` is 24 because of the
/// `u64` alignment. The memory budget in the spec is derived from `size_of`,
/// never from field sizes, and a test pins it.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cell {
    /// Six 10-bit counters: three layers crossed with two record classes.
    pub counts: u64,
    /// Quads per face group: six axis groups plus the unassigned group.
    pub face_counts: [u16; 7],
    /// `FLAG_NON_AIR`, `FLAG_OPAQUE`, `FLAG_CUTOUT`, `FLAG_TRANSLUCENT`.
    pub flags: u8,
}

impl Cell {
    /// Add one quad to the block.
    ///
    /// # Panics
    ///
    /// Panics when a counter would exceed [`COUNTER_MAX`] or a face-group
    /// counter would exceed [`FACE_GROUP_MAX`]. An overflow means the block
    /// model is pathological and every number derived from the table would be
    /// wrong, so it is a loud failure rather than a silent saturation or
    /// truncation.
    pub fn add_quad(&mut self, slot: QuadSlot, group: usize) {
        assert!(
            self.counter(slot) < COUNTER_MAX,
            "block counter {slot:?} would exceed {COUNTER_MAX}"
        );
        self.counts += 1u64 << slot.shift();

        let face = &mut self.face_counts[group];
        assert!(
            u32::from(*face) < FACE_GROUP_MAX,
            "block face-group counter {group} would exceed {FACE_GROUP_MAX}"
        );
        *face += 1;
    }

    /// Quads in one slot.
    pub fn counter(&self, slot: QuadSlot) -> u32 {
        ((self.counts >> slot.shift()) & u64::from(COUNTER_MAX)) as u32
    }

    /// Quads in one layer, across both record classes.
    pub fn layer_quads(&self, layer: RenderLayer) -> u32 {
        self.counter(QuadSlot::of(layer, true)) + self.counter(QuadSlot::of(layer, false))
    }

    /// Quads in one face group.
    pub fn face_quads_in(&self, group: usize) -> u32 {
        u32::from(self.face_counts[group])
    }

    /// Quads across every face group.
    pub fn face_quads(&self) -> u32 {
        self.face_counts.iter().map(|count| u32::from(*count)).sum()
    }

    /// Every quad attributed to the block.
    pub fn quads(&self) -> u32 {
        QuadSlot::ALL.iter().map(|slot| self.counter(*slot)).sum()
    }
}

/// Face group for a unit normal, mirroring `instance::face_group_from_normal`:
/// `0..=5` for `-x, +x, -y, +y, -z, +z` in that order, and 6 when no axis
/// reaches `+-0.5`.
pub fn face_group(normal: [f32; 3]) -> usize {
    if normal[0] < -0.5 {
        0
    } else if normal[0] > 0.5 {
        1
    } else if normal[1] < -0.5 {
        2
    } else if normal[1] > 0.5 {
        3
    } else if normal[2] < -0.5 {
        4
    } else if normal[2] > 0.5 {
        5
    } else {
        6
    }
}

/// Whether a reconstructed normal is one of the six axis directions, which is
/// what `QuadNormal::Axis` encodes. `MeshPage::quad_normal` reconstructs axis
/// normals exactly, so no tolerance is needed.
fn is_axis_normal(normal: [f32; 3]) -> bool {
    let mut axes = 0;
    for component in normal {
        if component == 1.0 || component == -1.0 {
            axes += 1;
        } else if component != 0.0 {
            return false;
        }
    }
    axes == 1
}

/// How a quad's record class is decided.
///
/// The two disagree by construction: the approximation omits `qualify`'s
/// planarity, rectangularity, non-zero-extent, origin-range, and UV checks, so
/// it is an **upper bound** on compact eligibility and therefore an
/// **underestimate** of bytes. A byte row built on it must say so.
pub enum RecordClasses {
    /// The `gpu`-less approximation: positions on the 1/16 grid with an axis
    /// normal.
    Approximate,
    /// Production `compact::qualify`, which is the authority on the class.
    #[cfg(feature = "gpu")]
    Production(RenderOptions),
}

impl RecordClasses {
    /// Whether this is the production classifier.
    pub fn is_production(&self) -> bool {
        match self {
            Self::Approximate => false,
            #[cfg(feature = "gpu")]
            Self::Production(_) => true,
        }
    }

    /// The label a byte row must carry.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Approximate => "approximate (upper bound on eligibility, understates bytes)",
            #[cfg(feature = "gpu")]
            Self::Production(_) => "production compact::qualify",
        }
    }
}

fn is_compact(classes: &RecordClasses, page: &MeshPage, quad: &Quad) -> bool {
    match classes {
        RecordClasses::Approximate => is_compact_eligible(quad, page.quad_normal(quad)),
        #[cfg(feature = "gpu")]
        RecordClasses::Production(options) => {
            crate::rasterizer::compact_qualifies(page, quad, page.origin, options)
        }
    }
}

/// The `gpu`-less approximation of `compact::qualify`: a quad is
/// compact-eligible when its positions sit on the 1/16 grid and its normal is
/// axis-aligned.
///
/// That omits `qualify`'s planarity, rectangularity, non-zero-extent,
/// origin-range, and UV checks, so it is an **upper bound** on eligibility and
/// therefore an underestimate of bytes. The report labels every row built on it.
pub fn is_compact_eligible(quad: &Quad, normal: [f32; 3]) -> bool {
    matches!(quad.positions, QuadPositions::Grid { scale: 16, .. }) && is_axis_normal(normal)
}

/// Outward normal for a face group, mirroring `instance::face_normal`. Group 6
/// is unassigned and has no normal.
fn face_normal(group: usize) -> Option<[f64; 3]> {
    match group {
        0 => Some([-1.0, 0.0, 0.0]),
        1 => Some([1.0, 0.0, 0.0]),
        2 => Some([0.0, -1.0, 0.0]),
        3 => Some([0.0, 1.0, 0.0]),
        4 => Some([0.0, 0.0, -1.0]),
        5 => Some([0.0, 0.0, 1.0]),
        _ => None,
    }
}

/// Whether a face group can contain a front-facing quad for this camera,
/// mirroring `instance::face_visible`. Unassigned normals stay visible because
/// the shader tests them per quad.
pub fn face_visible(group: usize, forward: [f64; 3]) -> bool {
    let Some(normal) = face_normal(group) else {
        return true;
    };
    normal[0] * forward[0] + normal[1] * forward[1] + normal[2] * forward[2] < 0.0
}

/// Projected-area buckets, which are camera-dependent and therefore cannot live
/// in [`Cell`] without breaking its 24-byte layout.
///
/// This is a second streaming pass over the same mesh. It adds area buckets and
/// nothing else: every quad count in the report still comes from the first,
/// camera-independent pass, so the two can never disagree about how many quads
/// exist.
pub struct AreaBuckets {
    min: [i64; 3],
    size: [i64; 3],
    /// Quads whose projected area is below 0.25 pixel, below 1 pixel, and at or
    /// above 1 pixel.
    counts: Vec<[u32; 3]>,
}

impl AreaBuckets {
    /// Projected-area buckets for one block: `[below 0.25 px, below 1 px, at or
    /// above 1 px]`.
    pub fn buckets(&self, block: [i64; 3]) -> [u32; 3] {
        Grid::index_of(self.min, self.size, block).map_or([0; 3], |index| self.counts[index])
    }
}

/// Screen area of a quad, as the absolute shoelace area of its four projected
/// corners.
fn projected_area(camera: &Camera, corners: [[f64; 3]; 4]) -> f64 {
    let points: Vec<[f64; 2]> = corners
        .iter()
        .map(|corner| {
            let screen = camera.project(*corner);
            [screen[0], screen[1]]
        })
        .collect();
    let mut twice = 0.0;
    for index in 0..points.len() {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        twice += a[0] * b[1] - b[0] * a[1];
    }
    (twice * 0.5).abs()
}

/// Fill projected-area buckets for `camera`.
///
/// The mesh is streamed a second time because screen area depends on the
/// camera. `grid`'s quad counters are not touched.
pub fn attribute_areas(
    grid: &Grid,
    scene: &Scene,
    camera: &Camera,
    threads: u32,
) -> Result<AreaBuckets, String> {
    let min = grid.min();
    let size = grid.size();
    let count = (size[0] * size[1] * size[2]) as usize;
    let mut counts = vec![[0u32; 3]; count];

    let catalog = ColorBlockCatalog::default();
    let snapshot = catalog.snapshot(
        scene
            .regions
            .iter()
            .flat_map(|region| region.palette.iter().cloned()),
    );
    let limits = MeshLimits {
        max_pages: usize::MAX,
        max_quads: usize::MAX,
        max_vertices: usize::MAX,
    };

    let mut unattributed = 0u64;
    build_mesh_streaming(scene, &snapshot, &limits, threads, |pages| {
        for page in pages {
            let origin = [
                f64::from(page.origin[0]),
                f64::from(page.origin[1]),
                f64::from(page.origin[2]),
            ];
            for quad in &page.quads {
                let positions = page.quad_positions(quad);
                let corners: [[f64; 3]; 4] = std::array::from_fn(|index| {
                    [
                        origin[0] + f64::from(positions[index][0]),
                        origin[1] + f64::from(positions[index][1]),
                        origin[2] + f64::from(positions[index][2]),
                    ]
                });
                let area = projected_area(camera, corners);
                let bucket = if area < 0.25 {
                    0
                } else if area < 1.0 {
                    1
                } else {
                    2
                };
                let Some(index) =
                    Grid::index_of(min, size, clamp_to_grid(owner_block(page, quad), min, size))
                else {
                    unattributed += 1;
                    continue;
                };
                counts[index][bucket] += 1;
            }
        }
    })
    .map_err(|error| error.to_string())?;

    if unattributed > 0 {
        return Err(format!(
            "{unattributed} quads attributed outside the grid, so the area buckets are wrong"
        ));
    }
    Ok(AreaBuckets { min, size, counts })
}

/// Clamp a block position into the grid.
///
/// A quad on the scene's outer face has its centroid exactly on `max_exclusive`,
/// and stepping back along the normal only pulls it inside when the normal
/// points outward. A quad whose normal points inward, such as a rotated model
/// element's inner face, would otherwise land outside the grid. Clamping keeps
/// it with the boundary block that emitted it. Positions already inside are
/// untouched, so this cannot move a quad into a neighbour.
pub(crate) fn clamp_to_grid(block: [i64; 3], min: [i64; 3], size: [i64; 3]) -> [i64; 3] {
    let mut clamped = block;
    for axis in 0..3 {
        clamped[axis] = clamped[axis].clamp(min[axis], min[axis] + size[axis] - 1);
    }
    clamped
}

/// The block a quad belongs to: `floor(centroid - 0.5 * normal)` in page-local
/// coordinates, plus the page origin.
///
/// Stepping back along the normal keeps a face on a block boundary with the
/// block that owns it rather than with its neighbour.
pub(crate) fn owner_block(page: &MeshPage, quad: &Quad) -> [i64; 3] {
    let positions = page.quad_positions(quad);
    let normal = page.quad_normal(quad);
    let mut owner = [0i64; 3];
    for axis in 0..3 {
        let centroid =
            (positions[0][axis] + positions[1][axis] + positions[2][axis] + positions[3][axis])
                / 4.0;
        let local = (centroid - 0.5 * normal[axis]).floor();
        owner[axis] = i64::from(page.origin[axis]) + i64::from(local as i32);
    }
    owner
}

/// Fill `grid`'s counters from the mesh of `scene`, with the approximation.
pub fn attribute(grid: &mut Grid, scene: &Scene, threads: u32) -> Result<MeshStatistics, String> {
    attribute_with_classes(grid, scene, threads, &RecordClasses::Approximate)
}

/// Fill `grid`'s counters from the mesh of `scene`.
///
/// The mesh is streamed, so a scene whose whole mesh would not fit in memory
/// still attributes, and it is built once: every camera, spacing, predicate,
/// and granularity combination is then a pure aggregation over the tables.
pub fn attribute_with_classes(
    grid: &mut Grid,
    scene: &Scene,
    threads: u32,
    classes: &RecordClasses,
) -> Result<MeshStatistics, String> {
    let catalog = ColorBlockCatalog::default();
    let snapshot = catalog.snapshot(
        scene
            .regions
            .iter()
            .flat_map(|region| region.palette.iter().cloned()),
    );
    let limits = MeshLimits {
        max_pages: usize::MAX,
        max_quads: usize::MAX,
        max_vertices: usize::MAX,
    };

    let min = grid.min();
    let size = grid.size();
    let mut unattributed = 0u64;
    let statistics = build_mesh_streaming(scene, &snapshot, &limits, threads, |pages| {
        for page in pages {
            for quad in &page.quads {
                let normal = page.quad_normal(quad);
                let owner = clamp_to_grid(owner_block(page, quad), min, size);
                let Some(cell) = grid.cell_mut(owner) else {
                    unattributed += 1;
                    continue;
                };
                cell.add_quad(
                    QuadSlot::of(quad.layer, is_compact(classes, page, quad)),
                    face_group(normal),
                );
            }
        }
    })
    .map_err(|error| error.to_string())?;

    if unattributed > 0 {
        return Err(format!(
            "{unattributed} quads attributed outside the grid, so the attribution is wrong"
        ));
    }
    Ok(statistics)
}

#[cfg(test)]
mod tests;
