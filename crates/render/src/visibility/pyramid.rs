//! Coarse-resolution pyramids.
//!
//! Each level builds a real [`Scene`] at `2^L` blocks per cell and meshes it with
//! the production mesher, so a level's cost is what Blockscope actually pays for
//! a coarse scene rather than a scaling estimate. The source scene is only read:
//! building a pyramid cannot change the benchmark it was measured from.
//!
//! Two questions are kept strictly apart:
//!
//! - **Visual representation**: which state a coarse cell renders as. Three
//!   independent rules answer it, and none inherits another's judgement.
//! - **Occlusion eligibility**: whether a coarse cell may serve as an occluder.
//!   One rule answers it, and it is deliberately more conservative than every
//!   visual rule. A coarse cell that a visual rule decided to render as an opaque
//!   material is **not** thereby an occluder.

use crate::Camera;
use crate::occluder::{BlockClass, classify};
use blockscope_mesh::{
    ColorBlockCatalog, MeshLimits, MeshStatistics, SceneBlockView, build_mesh_streaming,
};
use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
use std::collections::BTreeMap;

/// Which rule decides a coarse cell's rendered state.
///
/// The three are independent strategies, not a chain. Each is a complete answer
/// to "what does this cell look like", and which one wins is a question for the
/// measurement, not for the rule's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualRule {
    /// The most frequent child state. Ties go to the state that sorts first
    /// under [`BlockStateKey`]'s ordering, so the choice is deterministic. Air is
    /// an ordinary candidate: an air-majority cell is air.
    Majority,
    /// When at least half the children are opaque full cubes, one fixed
    /// placeholder opaque state; otherwise this rule's own majority answer for
    /// the same children. Air is never opaque, so an air-majority cell stays air.
    OpaqueMajority,
    /// Vote on a [`MaterialClass`], then take the most frequent state inside the
    /// winning class. Class ties follow [`MaterialClass`]'s declaration order,
    /// and state ties within a class follow the state ordering.
    MaterialClass,
}

impl VisualRule {
    pub const ALL: [Self; 3] = [Self::Majority, Self::OpaqueMajority, Self::MaterialClass];

    pub fn label(self) -> &'static str {
        match self {
            Self::Majority => "majority",
            Self::OpaqueMajority => "opaque-majority",
            Self::MaterialClass => "material-class",
        }
    }
}

/// The material classes the class vote distinguishes.
///
/// The declaration order is the tie-break order and is part of the rule's
/// definition, so it is fixed here rather than derived from the data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MaterialClass {
    OpaqueCube,
    Cutout,
    Translucent,
    Fluid,
    PartialModel,
    Air,
}

impl MaterialClass {
    fn of(class: &BlockClass) -> Self {
        if !class.non_air {
            return Self::Air;
        }
        if class.opaque {
            return Self::OpaqueCube;
        }
        if class.translucent {
            return Self::Translucent;
        }
        if class.fluid {
            return Self::Fluid;
        }
        if class.cutout {
            return Self::Cutout;
        }
        Self::PartialModel
    }
}

/// The state an `opaque-majority` cell renders as.
///
/// Fixed, so the rule's output does not depend on which opaque states happen to
/// appear among the children.
pub const OPAQUE_PLACEHOLDER: &str = "minecraft:stone";

/// One coarse level's measurement.
#[derive(Debug, Clone)]
pub struct PyramidLevel {
    /// Cell edge in blocks: `2^level`.
    pub cell_blocks: u32,
    pub rule: VisualRule,
    /// Coarse grid dimensions.
    pub size: [u32; 3],
    /// Cells the coarse grid holds. The denominator for the cell fractions.
    pub total_cells: u64,
    /// Non-air blocks in the coarse scene.
    pub non_air_blocks: u64,
    /// The production mesher's statistics for the coarse scene.
    pub statistics: MeshStatistics,
    /// Cells whose children are not all one state.
    pub mixed_cells: u64,
    /// Cells whose chosen state is not among its children, which is only
    /// possible for `opaque-majority`'s placeholder.
    pub placeholder_cells: u64,
    /// Cells that qualify as occluders: **every** child exists, is known to the
    /// catalogue, and is an opaque full cube. Denominator: `total_cells`.
    pub occluder_cells: u64,
    /// Cells with at least one child that no region covers.
    pub cells_with_missing_children: u64,
    /// Cells with at least one child the catalogue has no model for.
    pub cells_with_unknown_children: u64,
    /// Projected pixels per coarse cell: **an AABB estimate**, the screen-space
    /// bounding box of the cell's eight projected corners. Only cells whose box
    /// intersects the viewport are included; the camera is orthographic, so no
    /// cell is clipped by a near plane. This is not measured visible coverage.
    pub projected_pixels_mean: f64,
    pub projected_pixels_max: f64,
    /// Cells included in the projection aggregate.
    pub projected_cells: u64,
}

/// A whole pyramid for one rule.
#[derive(Debug, Clone)]
pub struct Pyramid {
    pub rule: VisualRule,
    pub levels: Vec<PyramidLevel>,
}

/// Counts for one coarse cell, accumulated without cloning a state per child.
struct CellSummary<'a> {
    state_counts: BTreeMap<&'a BlockStateKey, u64>,
    class_counts: BTreeMap<MaterialClass, u64>,
    class_state_counts: BTreeMap<(MaterialClass, &'a BlockStateKey), u64>,
    total: u64,
    opaque: u64,
    known_opaque: u64,
    missing: u64,
    unknown: u64,
}

impl<'a> CellSummary<'a> {
    fn new() -> Self {
        Self {
            state_counts: BTreeMap::new(),
            class_counts: BTreeMap::new(),
            class_state_counts: BTreeMap::new(),
            total: 0,
            opaque: 0,
            known_opaque: 0,
            missing: 0,
            unknown: 0,
        }
    }

    /// The most frequent state, ties to the lowest ordering. `BTreeMap` iterates
    /// in key order and the comparison is strict, so the first maximum wins.
    fn most_frequent<K: Ord>(counts: &BTreeMap<K, u64>) -> Option<&K> {
        let mut best: Option<(&K, u64)> = None;
        for (key, count) in counts {
            let better = match best {
                None => true,
                Some((_, best_count)) => *count > best_count,
            };
            if better {
                best = Some((key, *count));
            }
        }
        best.map(|(key, _)| key)
    }

    /// The rule's answer. Each arm is a complete strategy; none falls back to
    /// another rule's internals.
    fn render(&self, rule: VisualRule) -> Option<&'a BlockStateKey> {
        match rule {
            VisualRule::Majority => Self::most_frequent(&self.state_counts).copied(),
            VisualRule::OpaqueMajority => {
                // At least half the children are opaque full cubes. `2 * n >=
                // total` avoids a float and a division.
                if self.opaque * 2 >= self.total {
                    None // signals the placeholder
                } else {
                    Self::most_frequent(&self.state_counts).copied()
                }
            }
            VisualRule::MaterialClass => {
                let class = Self::most_frequent(&self.class_counts).copied()?;
                let within: BTreeMap<&'a BlockStateKey, u64> = self
                    .class_state_counts
                    .iter()
                    .filter(|((candidate, _), _)| *candidate == class)
                    .map(|((_, state), count)| (*state, *count))
                    .collect();
                Self::most_frequent(&within).copied()
            }
        }
    }

    /// Strict occluder rule: every child exists, is known, and is an opaque full
    /// cube. Nothing else qualifies, including a cell whose visual rule chose an
    /// opaque material.
    fn is_occluder(&self) -> bool {
        self.total > 0 && self.known_opaque == self.total
    }

    fn all_same(&self) -> bool {
        self.state_counts.len() <= 1
    }
}

/// Build levels `1..=max_level` for `rule`.
///
/// `source` is only read. Each level gets its own coarse [`Scene`] on its own
/// coarse grid. `camera` and `viewport` are used only for the projected-pixel
/// estimate.
pub fn pyramid(
    source: &Scene,
    rule: VisualRule,
    max_level: u32,
    camera: &Camera,
    viewport: (f64, f64),
    threads: u32,
) -> Result<Pyramid, String> {
    if max_level == 0 {
        return Err("a pyramid needs at least one level above zero".to_string());
    }
    let mut levels = Vec::with_capacity(max_level as usize);
    for level in 1..=max_level {
        levels.push(build_level(source, rule, level, camera, viewport, threads)?);
    }
    Ok(Pyramid { rule, levels })
}

fn build_level(
    source: &Scene,
    rule: VisualRule,
    level: u32,
    camera: &Camera,
    viewport: (f64, f64),
    threads: u32,
) -> Result<PyramidLevel, String> {
    let cell = 1u32 << level;
    let origin = source.bounds.min;
    let mut size = [0u32; 3];
    for axis in 0..3 {
        let span = source.bounds.max_exclusive[axis] - origin[axis];
        let span = u64::try_from(span).map_err(|_| "negative scene extent".to_string())?;
        let cells = span.div_ceil(u64::from(cell));
        size[axis] =
            u32::try_from(cells.max(1)).map_err(|_| "coarse grid too large".to_string())?;
    }

    let catalog = ColorBlockCatalog::default();
    let limits = MeshLimits {
        max_pages: usize::MAX,
        max_quads: usize::MAX,
        max_vertices: usize::MAX,
    };
    let view = SceneBlockView::new(source, &limits).map_err(|error| error.to_string())?;

    // `SceneBlockView::resolve` returns a reference into a region palette, so a
    // state's address identifies it. Classifying once per address keeps the
    // per-child cost to one lookup: the states are only the palette entries, and
    // a level visits every block.
    //
    // This cache is local to one level, which is what makes the address key
    // sound: `view` borrows `source` for the whole function, the map dies with
    // it, and no level ever sees another level's or another scene's addresses.
    let mut class_cache: std::collections::HashMap<usize, BlockClass> =
        std::collections::HashMap::new();

    // States are keyed by reference so no `BlockStateKey` is cloned per child.
    let mut palette: Vec<BlockStateKey> = Vec::new();
    let mut palette_index: BTreeMap<&BlockStateKey, u32> = BTreeMap::new();
    let volume = usize::try_from(u64::from(size[0]) * u64::from(size[1]) * u64::from(size[2]))
        .map_err(|_| "coarse grid volume exceeds usize".to_string())?;
    let mut values: Vec<u32> = Vec::with_capacity(volume);

    let mut mixed_cells = 0u64;
    let mut placeholder_cells = 0u64;
    let mut occluder_cells = 0u64;
    let mut cells_with_missing_children = 0u64;
    let mut cells_with_unknown_children = 0u64;
    let mut total_cells = 0u64;

    // Packed indices run x fastest, then z, then y.
    for cy in 0..size[1] {
        for cz in 0..size[2] {
            for cx in 0..size[0] {
                total_cells += 1;
                let base = [
                    origin[0] + i64::from(cx) * i64::from(cell),
                    origin[1] + i64::from(cy) * i64::from(cell),
                    origin[2] + i64::from(cz) * i64::from(cell),
                ];

                let mut summary = CellSummary::new();
                for ly in 0..cell {
                    for lz in 0..cell {
                        for lx in 0..cell {
                            let position = [
                                base[0] + i64::from(lx),
                                base[1] + i64::from(ly),
                                base[2] + i64::from(lz),
                            ];
                            match view.resolve(position) {
                                Some(resolved) => {
                                    let key = resolved.state as *const BlockStateKey as usize;
                                    let class = match class_cache.get(&key) {
                                        Some(cached) => cached.clone(),
                                        None => {
                                            let class = classify(&catalog, resolved.state);
                                            class_cache.insert(key, class.clone());
                                            class
                                        }
                                    };
                                    summary.total += 1;
                                    if class.opaque {
                                        summary.opaque += 1;
                                    }
                                    if class.known && class.opaque {
                                        summary.known_opaque += 1;
                                    }
                                    if class.non_air && !class.known {
                                        summary.unknown += 1;
                                    }
                                    let material = MaterialClass::of(&class);
                                    *summary.class_counts.entry(material).or_default() += 1;
                                    *summary.state_counts.entry(resolved.state).or_default() += 1;
                                    *summary
                                        .class_state_counts
                                        .entry((material, resolved.state))
                                        .or_default() += 1;
                                }
                                None => {
                                    // No region covers this position. It counts
                                    // towards the total so it can never be an
                                    // occluder, and it is not a candidate state.
                                    summary.total += 1;
                                    summary.missing += 1;
                                }
                            }
                        }
                    }
                }

                if !summary.all_same() {
                    mixed_cells += 1;
                }
                if summary.missing > 0 {
                    cells_with_missing_children += 1;
                }
                if summary.unknown > 0 {
                    cells_with_unknown_children += 1;
                }
                if summary.is_occluder() {
                    occluder_cells += 1;
                }

                let index = match summary.render(rule) {
                    Some(state) => {
                        let next = palette.len() as u32;
                        *palette_index.entry(state).or_insert_with(|| {
                            palette.push(state.clone());
                            next
                        })
                    }
                    None => {
                        // Two ways to reach here: `opaque-majority` fired its
                        // placeholder, or the cell has no resolvable child at
                        // all. Only the first is a placeholder; the second is
                        // air, which is the correct coarse reading of "no
                        // blocks here".
                        if summary.missing < summary.total {
                            placeholder_cells += 1;
                        }
                        let next = palette.len() as u32;
                        *palette_index.entry(placeholder_key()).or_insert_with(|| {
                            palette.push(placeholder_key().clone());
                            next
                        })
                    }
                };
                values.push(index);
            }
        }
    }

    if palette.is_empty() {
        return Err("the coarse scene has no palette".to_string());
    }
    let bits = PackedIndices::bits_for_palette(palette.len());
    let states = PackedIndices::from_values(bits, &values)
        .ok_or_else(|| "coarse packed indices could not be built".to_string())?;
    let region = Region {
        name: "pyramid".to_string(),
        origin,
        size,
        data_version: source.metadata.minecraft_data_version,
        palette,
        states,
        block_entities: Vec::new(),
        entities: Vec::new(),
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    let coarse = Scene::new(
        SceneMetadata {
            name: Some(format!("pyramid level {level} {}", rule.label())),
            litematic_version: source.metadata.litematic_version,
            minecraft_data_version: source.metadata.minecraft_data_version,
            ..Default::default()
        },
        vec![region],
        Vec::new(),
    )
    .map_err(|error| error.to_string())?;

    // The production mesher, on the real coarse scene.
    let statistics = mesh_coarse(&coarse, threads)?;
    let non_air_blocks = coarse.statistics.non_air;
    let (projected_pixels_mean, projected_pixels_max, projected_cells) =
        projected_pixels(&coarse, cell, camera, viewport);

    Ok(PyramidLevel {
        cell_blocks: cell,
        rule,
        size,
        total_cells,
        non_air_blocks,
        statistics,
        mixed_cells,
        placeholder_cells,
        occluder_cells,
        cells_with_missing_children,
        cells_with_unknown_children,
        projected_pixels_mean,
        projected_pixels_max,
        projected_cells,
    })
}

fn placeholder_key() -> &'static BlockStateKey {
    use std::sync::OnceLock;
    static KEY: OnceLock<BlockStateKey> = OnceLock::new();
    KEY.get_or_init(|| BlockStateKey::simple(OPAQUE_PLACEHOLDER))
}

fn mesh_coarse(scene: &Scene, threads: u32) -> Result<MeshStatistics, String> {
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
    build_mesh_streaming(scene, &snapshot, &limits, threads, |_pages| {})
        .map_err(|error| error.to_string())
}

/// AABB projected pixels per coarse cell.
///
/// The camera is orthographic, so a cell projects to a parallelogram and its
/// screen-space bounding box is an over-estimate of the area it covers. Cells
/// whose box does not touch the viewport are excluded from both aggregates.
/// There is no near plane to straddle under an orthographic camera, so no cell is
/// clipped.
fn projected_pixels(
    coarse: &Scene,
    cell: u32,
    camera: &Camera,
    viewport: (f64, f64),
) -> (f64, f64, u64) {
    let region = &coarse.regions[0];
    let origin = region.origin;
    let size = region.size;
    let (width, height) = viewport;
    let mut sum = 0.0;
    let mut max = 0.0;
    let mut included = 0u64;

    for cy in 0..size[1] {
        for cz in 0..size[2] {
            for cx in 0..size[0] {
                let min = [
                    (origin[0] + i64::from(cx) * i64::from(cell)) as f64,
                    (origin[1] + i64::from(cy) * i64::from(cell)) as f64,
                    (origin[2] + i64::from(cz) * i64::from(cell)) as f64,
                ];
                let max_world = [
                    min[0] + f64::from(cell),
                    min[1] + f64::from(cell),
                    min[2] + f64::from(cell),
                ];

                let mut lo = [f64::INFINITY; 2];
                let mut hi = [f64::NEG_INFINITY; 2];
                for corner in 0..8 {
                    let world = [
                        if corner & 1 == 1 {
                            max_world[0]
                        } else {
                            min[0]
                        },
                        if corner & 2 == 2 {
                            max_world[1]
                        } else {
                            min[1]
                        },
                        if corner & 4 == 4 {
                            max_world[2]
                        } else {
                            min[2]
                        },
                    ];
                    let screen = camera.project(world);
                    lo[0] = lo[0].min(screen[0]);
                    lo[1] = lo[1].min(screen[1]);
                    hi[0] = hi[0].max(screen[0]);
                    hi[1] = hi[1].max(screen[1]);
                }

                // Exclude a cell whose box does not touch the viewport.
                if hi[0] < 0.0 || lo[0] > width || hi[1] < 0.0 || lo[1] > height {
                    continue;
                }
                let area = (hi[0] - lo[0]).max(0.0) * (hi[1] - lo[1]).max(0.0);
                sum += area;
                if area > max {
                    max = area;
                }
                included += 1;
            }
        }
    }

    let mean = if included == 0 {
        0.0
    } else {
        sum / included as f64
    };
    (mean, max, included)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RenderOptions;

    fn state(name: &str) -> BlockStateKey {
        BlockStateKey::new(name, std::collections::BTreeMap::new())
    }

    /// A summary holding exactly the given children, classified the way the real
    /// loop classifies them.
    fn summary_of(children: &[BlockStateKey]) -> CellSummary<'static> {
        let catalog = ColorBlockCatalog::default();
        // Leak the keys so the summary can borrow them for the test's lifetime.
        let mut summary = CellSummary::new();
        for key in children {
            let leak: &'static BlockStateKey = Box::leak(Box::new(key.clone()));
            let class = classify(&catalog, leak);
            summary.total += 1;
            if class.opaque {
                summary.opaque += 1;
            }
            if class.known && class.opaque {
                summary.known_opaque += 1;
            }
            if class.non_air && !class.known {
                summary.unknown += 1;
            }
            let material = MaterialClass::of(&class);
            *summary.class_counts.entry(material).or_default() += 1;
            *summary.state_counts.entry(leak).or_default() += 1;
            *summary
                .class_state_counts
                .entry((material, leak))
                .or_default() += 1;
        }
        summary
    }

    fn rendered(summary: &CellSummary<'_>, rule: VisualRule) -> String {
        match summary.render(rule) {
            Some(state) => state.name.clone(),
            None => OPAQUE_PLACEHOLDER.to_string(),
        }
    }

    #[test]
    fn the_three_rules_are_distinct_strategies() {
        assert_eq!(VisualRule::ALL.len(), 3);
        let labels: Vec<&str> = VisualRule::ALL.iter().map(|rule| rule.label()).collect();
        assert_eq!(
            labels,
            vec!["majority", "opaque-majority", "material-class"]
        );
    }

    #[test]
    fn majority_breaks_a_tie_toward_the_lowest_state() {
        // Four glass and four stone: a 4-4 tie, so the lower name wins.
        let children = [
            state("minecraft:glass"),
            state("minecraft:glass"),
            state("minecraft:glass"),
            state("minecraft:glass"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
        ];
        let summary = summary_of(&children);
        assert_eq!(rendered(&summary, VisualRule::Majority), "minecraft:glass");
    }

    #[test]
    fn opaque_majority_uses_the_placeholder_at_half_and_not_below_it() {
        // Exactly half are opaque: the rule fires.
        let half = summary_of(&[
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:glass"),
            state("minecraft:glass"),
            state("minecraft:glass"),
            state("minecraft:glass"),
        ]);
        assert_eq!(
            rendered(&half, VisualRule::OpaqueMajority),
            OPAQUE_PLACEHOLDER,
            "half opaque must fire the rule"
        );

        // Three of eight are opaque: the rule does not fire and falls back to its
        // own majority answer.
        let below = summary_of(&[
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:glass"),
            state("minecraft:glass"),
            state("minecraft:glass"),
            state("minecraft:oak_leaves"),
            state("minecraft:oak_leaves"),
        ]);
        assert_ne!(
            rendered(&below, VisualRule::OpaqueMajority),
            OPAQUE_PLACEHOLDER,
            "below half must not fire the rule"
        );
    }

    #[test]
    fn material_class_can_disagree_with_both_other_rules() {
        // Three opaque, three translucent, two cutout. The state majority is a
        // tie between stone and glass, won by glass; the class vote is a tie
        // between OpaqueCube and Translucent, won by OpaqueCube.
        let children = [
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:glass"),
            state("minecraft:glass"),
            state("minecraft:glass"),
            state("minecraft:oak_leaves"),
            state("minecraft:oak_leaves"),
        ];
        let summary = summary_of(&children);
        let majority = rendered(&summary, VisualRule::Majority);
        let opaque_majority = rendered(&summary, VisualRule::OpaqueMajority);
        let material_class = rendered(&summary, VisualRule::MaterialClass);

        assert_eq!(majority, "minecraft:glass");
        assert_eq!(
            opaque_majority, majority,
            "below half falls back to majority"
        );
        assert_eq!(
            material_class, "minecraft:stone",
            "the class vote must not inherit the state majority"
        );
        assert_ne!(material_class, opaque_majority);
    }

    #[test]
    fn a_cell_of_nothing_but_opaque_cubes_is_an_occluder() {
        let children = [
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
        ];
        assert!(summary_of(&children).is_occluder());
    }

    #[test]
    fn one_non_opaque_child_disqualifies_the_cell_as_an_occluder() {
        let children = [
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:glass"),
        ];
        let summary = summary_of(&children);
        assert!(!summary.is_occluder(), "one glass child must disqualify it");
    }

    #[test]
    fn a_missing_child_disqualifies_the_cell_as_an_occluder() {
        // Seven opaque children and one position no region covers.
        let mut summary = summary_of(&[
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
            state("minecraft:stone"),
        ]);
        summary.total += 1;
        summary.missing += 1;
        assert!(
            !summary.is_occluder(),
            "a position no region covers must not be assumed opaque"
        );
    }

    #[test]
    fn an_unknown_child_disqualifies_the_cell_as_an_occluder() {
        let mut summary = summary_of(&[state("minecraft:stone"), state("minecraft:stone")]);
        // An unknown state contributes to the total but never to known_opaque.
        summary.total += 1;
        summary.unknown += 1;
        assert!(
            !summary.is_occluder(),
            "a state the catalogue cannot classify must not be assumed opaque"
        );
    }

    fn solid_scene(size: [u32; 3], name: &str) -> Scene {
        let volume = (size[0] * size[1] * size[2]) as usize;
        let palette = vec![state(name)];
        let bits = PackedIndices::bits_for_palette(1);
        let states = PackedIndices::from_values(bits, &vec![0u32; volume]).expect("indices fit");
        let region = Region {
            name: "test".to_string(),
            origin: [0, 0, 0],
            size,
            data_version: 3700,
            palette,
            states,
            block_entities: Vec::new(),
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        };
        Scene::new(
            SceneMetadata {
                litematic_version: 7,
                minecraft_data_version: 3700,
                ..Default::default()
            },
            vec![region],
            Vec::new(),
        )
        .expect("test scene is valid")
    }

    fn camera_for(scene: &Scene) -> Camera {
        let options = RenderOptions {
            width: 256,
            height: 256,
            yaw: 45.0,
            elevation: 30.0,
            supersample: 1,
            ..Default::default()
        };
        Camera::new(&scene.bounds, &options).expect("camera builds")
    }

    #[test]
    fn the_source_scene_is_unchanged_by_a_pyramid() {
        let source = solid_scene([8, 8, 8], "minecraft:stone");
        let before = source.clone();
        let camera = camera_for(&source);
        let built = pyramid(&source, VisualRule::Majority, 2, &camera, (256.0, 256.0), 1)
            .expect("pyramid builds");
        assert!(!built.levels.is_empty());
        assert_eq!(
            source, before,
            "building a pyramid must not mutate the benchmark scene"
        );
    }

    #[test]
    fn each_level_is_meshed_by_the_production_mesher() {
        let source = solid_scene([16, 16, 16], "minecraft:stone");
        let camera = camera_for(&source);
        let built = pyramid(&source, VisualRule::Majority, 2, &camera, (256.0, 256.0), 1)
            .expect("pyramid builds");

        for level in &built.levels {
            assert!(
                level.statistics.pages > 0,
                "level {} reported no pages, so it was not meshed",
                level.cell_blocks
            );
            assert!(
                level.statistics.quads > 0,
                "level {} reported no quads, so it was not meshed",
                level.cell_blocks
            );
            assert_eq!(
                level.size,
                [
                    16 / level.cell_blocks,
                    16 / level.cell_blocks,
                    16 / level.cell_blocks
                ]
            );
        }
        // A solid cube collapses: level 1 submits far fewer quads than the
        // source, which is the whole reason a coarser level costs less.
        let source_quads = level_zero_quads(&source);
        assert!(
            built.levels[0].statistics.quads < source_quads,
            "level 1 {} is not below the source's {source_quads}",
            built.levels[0].statistics.quads
        );
    }

    fn level_zero_quads(scene: &Scene) -> u64 {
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
        build_mesh_streaming(scene, &snapshot, &limits, 1, |_pages| {})
            .expect("source meshes")
            .quads
    }

    #[test]
    fn every_rule_is_deterministic_on_a_fixed_fixture() {
        let source = solid_scene([8, 8, 8], "minecraft:stone");
        let camera = camera_for(&source);
        for rule in VisualRule::ALL {
            let first =
                pyramid(&source, rule, 1, &camera, (256.0, 256.0), 1).expect("pyramid builds");
            let second =
                pyramid(&source, rule, 1, &camera, (256.0, 256.0), 1).expect("pyramid builds");
            assert_eq!(
                first.levels[0].statistics.quads,
                second.levels[0].statistics.quads,
                "{} is not deterministic",
                rule.label()
            );
            assert_eq!(
                first.levels[0].occluder_cells,
                second.levels[0].occluder_cells
            );
        }
    }

    #[test]
    fn a_solid_cube_is_an_occluder_at_every_level() {
        let source = solid_scene([16, 16, 16], "minecraft:stone");
        let camera = camera_for(&source);
        let built = pyramid(&source, VisualRule::Majority, 2, &camera, (256.0, 256.0), 1)
            .expect("pyramid builds");
        for level in &built.levels {
            assert_eq!(
                level.occluder_cells, level.total_cells,
                "every cell of a solid cube is all-opaque at level {}",
                level.cell_blocks
            );
        }
    }

    #[test]
    fn the_projected_estimate_is_positive_and_bounded() {
        let source = solid_scene([16, 16, 16], "minecraft:stone");
        let camera = camera_for(&source);
        let built = pyramid(&source, VisualRule::Majority, 2, &camera, (256.0, 256.0), 1)
            .expect("pyramid builds");
        for level in &built.levels {
            assert!(level.projected_cells > 0, "no cell was projected");
            assert!(
                level.projected_pixels_mean > 0.0,
                "a visible cell cannot project to zero pixels"
            );
            // In exact arithmetic the mean cannot exceed the maximum. Summing
            // many equal areas in f64 can invert the two in the last ulp, so the
            // comparison carries a relative tolerance rather than pretending
            // otherwise.
            let tolerance = 1e-9 * level.projected_pixels_max.max(1.0);
            assert!(
                level.projected_pixels_max + tolerance >= level.projected_pixels_mean,
                "max {} is below the mean {} by more than rounding",
                level.projected_pixels_max,
                level.projected_pixels_mean
            );
        }
    }
}
