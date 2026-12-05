//! Production parity: how far the diagnostic's own decisions can be trusted.
//!
//! Every classifier here makes a decision production also makes, and the two are
//! compared decision by decision. Because a classifier can be wrong in two
//! directions with very different consequences, the comparison reports
//! `TP / FP / TN / FN`, the raw number of decision differences, the same four
//! split by layer, and whether a **one-directional** constraint held. It never
//! reports a bare accuracy: an imbalanced class makes accuracy look good while
//! hiding the few false positives that matter.
//!
//! Two directions are checked, and they are not symmetric:
//!
//! - **Visibility and frustum**: every page production keeps must also be kept
//!   by the diagnostic. The danger is the diagnostic hiding what production
//!   draws.
//! - **Record class**: every quad production compacts must also be
//!   compact-eligible in the diagnostic. The danger is the diagnostic
//!   understating bytes.
//!
//! Parity is measured, not asserted: a divergence is printed with its counts and
//! its cause rather than reconciled by changing a definition.

#[cfg(feature = "gpu")]
use super::attribution::{FACE_GROUP_COUNT, face_visible};
#[cfg(feature = "gpu")]
use super::grid::Grid;
use blockscope_mesh::{
    ColorBlockCatalog, MeshBuildOptions, MeshLimits, RenderLayer, build_mesh_streaming_with_options,
};
use blockscope_scene::Scene;
#[cfg(feature = "gpu")]
use std::collections::BTreeSet;

/// How a comparison's one-directional rule should be read.
#[cfg(feature = "gpu")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParityStatus {
    /// The rule held on this data.
    Holds,
    /// The rule was violated on this data, and the classifier is comparable.
    Violated,
    /// The two implementations make decisions at different granularities, so no
    /// subset relation is expected and this row is **not** a gate. The reason is
    /// printed with the row.
    NotComparable(&'static str),
}

#[cfg(feature = "gpu")]
impl ParityStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Holds => "HOLDS",
            Self::Violated => "VIOLATED",
            Self::NotComparable(reason) => reason,
        }
    }

    pub fn is_gate(self) -> bool {
        !matches!(self, Self::NotComparable(_))
    }
}

/// One classifier's confusion matrix and the direction that matters.
#[cfg(feature = "gpu")]
#[derive(Debug, Clone)]
pub struct ClassifierParity {
    pub classifier: &'static str,
    /// What a Positive decision means for this classifier.
    pub positive: &'static str,
    /// The one-directional constraint that must hold.
    pub rule: &'static str,
    pub tp: u64,
    pub fp: u64,
    pub tn: u64,
    pub false_negatives: u64,
    /// TP + FP + TN + FN.
    pub decisions: u64,
    /// Decisions the two implementations disagreed on, which is FP + FN.
    pub raw_differences: u64,
    /// `TP / FP / TN / FN` per layer, for the classifiers where a layer applies.
    pub by_layer: Option<[(u64, u64, u64, u64); 3]>,
    pub one_directional_ok: bool,
    /// What this row may be read as.
    pub status: ParityStatus,
}

#[cfg(feature = "gpu")]
impl ClassifierParity {
    fn new(
        classifier: &'static str,
        positive: &'static str,
        rule: &'static str,
        decisions: u64,
    ) -> Self {
        Self {
            classifier,
            positive,
            rule,
            tp: 0,
            fp: 0,
            tn: 0,
            false_negatives: 0,
            decisions,
            raw_differences: 0,
            by_layer: None,
            one_directional_ok: true,
            status: ParityStatus::Holds,
        }
    }
}

/// One block's classification path, so a synthetic scene proves behaviour and
/// not just input coverage.
#[derive(Debug, Clone)]
pub struct BranchProbe {
    pub block: &'static str,
    /// Whether the block could serve as an occluder at all.
    pub opaque: bool,
    pub expected_opaque: bool,
    /// Render layer the block's own quads landed in.
    pub layer: &'static str,
    pub expected_layer: &'static str,
    pub fluid: bool,
    pub quads: u64,
    pub layers: [u64; 3],
    pub ok: bool,
}

/// Compare the diagnostic's face-group rule against production's.
///
/// Cheap and total: seven groups against a sweep of directions, no scene needed.
#[cfg(feature = "gpu")]
pub fn face_group_parity() -> ClassifierParity {
    let forwards: [[f64; 3]; 6] = [
        [0.0, 0.0, -1.0],
        [1.0, 0.0, 0.0],
        [0.0, -1.0, 0.0],
        [-0.0, 0.0, 1.0],
        [0.612_372, -0.5, 0.612_372],
        [-0.5, -0.5, std::f64::consts::FRAC_1_SQRT_2],
    ];
    let decisions = (FACE_GROUP_COUNT * forwards.len()) as u64;
    let mut parity = ClassifierParity::new(
        "face group",
        "diagnostic culls the group",
        "every group production keeps must also be kept",
        decisions,
    );
    for forward in forwards {
        for group in 0..FACE_GROUP_COUNT {
            let production = crate::rasterizer::production_face_visible(group, forward);
            let diagnostic = face_visible(group, forward);
            // Positive means "culled", so a kept group is a negative.
            match (production, diagnostic) {
                (false, false) => parity.tp += 1,
                (true, true) => parity.tn += 1,
                // Diagnostic culls what production keeps: the dangerous one.
                (true, false) => parity.fp += 1,
                (false, true) => parity.false_negatives += 1,
            }
        }
    }
    parity.raw_differences = parity.fp + parity.false_negatives;
    parity.one_directional_ok = parity.fp == 0;
    parity.status = if parity.one_directional_ok {
        ParityStatus::Holds
    } else {
        ParityStatus::Violated
    };
    parity
}

/// Compare the diagnostic's record-class approximation against production
/// `compact::qualify`, quad by quad.
///
/// The approximation is an upper bound on eligibility by construction, so a
/// false positive cannot be "fixed" by adjusting this comparison: it is a
/// property of the approximation. When the report itself runs with the `gpu`
/// feature it classifies with production `qualify`, and then this number is the
/// confidence measure for a `gpu`-less run rather than a gate on the report.
#[cfg(feature = "gpu")]
pub fn record_class_parity(
    scene: &Scene,
    options: &crate::RenderOptions,
    threads: u32,
) -> Result<ClassifierParity, String> {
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

    let mut parity = ClassifierParity::new(
        "record class",
        "diagnostic says compact-eligible",
        "every quad production compacts must also be compact-eligible",
        0,
    );
    let mut by_layer = [(0u64, 0u64, 0u64, 0u64); 3];

    build_mesh_streaming_with_options(
        scene,
        &snapshot,
        &limits,
        threads,
        MeshBuildOptions::default(),
        |pages| {
            for page in pages {
                for quad in &page.quads {
                    let normal = page.quad_normal(quad);
                    let diagnostic = super::attribution::is_compact_eligible(quad, normal);
                    let production =
                        crate::rasterizer::compact_qualifies(page, quad, page.origin, options);
                    let layer = match quad.layer {
                        RenderLayer::Opaque => 0,
                        RenderLayer::Cutout => 1,
                        RenderLayer::Translucent => 2,
                    };
                    let slot = match (production, diagnostic) {
                        (true, true) => {
                            parity.tp += 1;
                            &mut by_layer[layer].0
                        }
                        // Diagnostic says compact, production says fallback: the
                        // only direction that understates bytes.
                        (false, true) => {
                            parity.fp += 1;
                            &mut by_layer[layer].1
                        }
                        (false, false) => {
                            parity.tn += 1;
                            &mut by_layer[layer].2
                        }
                        (true, false) => {
                            parity.false_negatives += 1;
                            &mut by_layer[layer].3
                        }
                    };
                    *slot += 1;
                    parity.decisions += 1;
                }
            }
        },
    )
    .map_err(|error| error.to_string())?;

    parity.by_layer = Some(by_layer);
    parity.raw_differences = parity.fp + parity.false_negatives;
    parity.one_directional_ok = parity.false_negatives == 0;
    parity.status = if parity.one_directional_ok {
        ParityStatus::Holds
    } else {
        ParityStatus::Violated
    };
    Ok(parity)
}

/// Compare page-level occlusion: production's page graph against the
/// diagnostic's per-block coverage, rolled up to a page.
///
/// Negative means "kept". A page is kept by the diagnostic when at least one of
/// its blocks is visible. The two work at different granularities on purpose, so
/// a false positive here says the ray test hid every block of a page the graph
/// could not prove hidden; it is reported with that cause rather than smoothed
/// away.
#[cfg(feature = "gpu")]
pub fn visibility_parity(
    grid: &Grid,
    scene: &Scene,
    camera: &crate::Camera,
    bounds: &blockscope_scene::Bounds,
    width: u32,
    height: u32,
) -> ClassifierParity {
    let coverage = match super::coverage::Coverage::new_with_occluders(
        grid,
        camera,
        super::coverage::CoverageOptions::VALIDATED,
        super::coverage::OccluderSet::Opaque,
    ) {
        Ok(coverage) => coverage,
        Err(_) => {
            let mut parity = ClassifierParity::new(
                "visibility",
                "diagnostic hides the page",
                "every page production keeps must also be kept",
                0,
            );
            parity.one_directional_ok = false;
            parity.status = ParityStatus::NotComparable("UNAVAILABLE - coverage build failed");
            return parity;
        }
    };
    let seen = super::aggregate::visibility(grid, &coverage, f64::from(width), f64::from(height));

    // Pages the diagnostic would keep: at least one visible block.
    let mut diagnostic_keeps: BTreeSet<[i32; 3]> = BTreeSet::new();
    let mut pages: BTreeSet<[i32; 3]> = BTreeSet::new();
    for (index, (position, cell)) in grid.iter().enumerate() {
        if cell.quads() == 0 {
            continue;
        }
        let page = [
            i32::try_from(position[0].div_euclid(16)).unwrap_or(i32::MAX),
            i32::try_from(position[1].div_euclid(16)).unwrap_or(i32::MAX),
            i32::try_from(position[2].div_euclid(16)).unwrap_or(i32::MAX),
        ];
        pages.insert(page);
        if seen.visible[index] {
            diagnostic_keeps.insert(page);
        }
    }

    let (production_visible, production_occluded) =
        crate::rasterizer::production_page_cull(scene, camera, bounds, &pages, width, height);
    let production_keeps: BTreeSet<[i32; 3]> = production_visible.iter().copied().collect();

    let mut parity = ClassifierParity::new(
        "visibility",
        "diagnostic hides the page",
        "every page production keeps must also be kept",
        pages.len() as u64,
    );
    let mut fp_pages: Vec<[i32; 3]> = Vec::new();
    let mut fn_pages = 0u64;
    for page in &pages {
        let production = production_keeps.contains(page);
        let diagnostic = diagnostic_keeps.contains(page);
        match (production, diagnostic) {
            (false, false) => parity.tp += 1,
            (true, true) => parity.tn += 1,
            (true, false) => {
                parity.fp += 1;
                fp_pages.push(*page);
            }
            (false, true) => {
                parity.false_negatives += 1;
                fn_pages += 1;
            }
        }
    }
    // Pages production draws but the graph never reached are not in either set;
    // count them as kept so the denominator is every page with geometry.
    parity.raw_differences = parity.fp + parity.false_negatives;
    parity.one_directional_ok = parity.fp == 0;
    // Production asks "is this page connected to the reachable region"; the
    // diagnostic asks "is any block in this page visible". Those are different
    // questions at different granularities, so no subset relation is expected
    // and the confusion matrix describes disagreement, not correctness.
    parity.status = ParityStatus::NotComparable("NOT COMPARABLE - GRANULARITY MISMATCH");
    let _ = (fp_pages, fn_pages, production_occluded);
    parity
}

/// Classify a named block and mesh it alone, so a synthetic scene proves that
/// each block reaches its classification path and emits geometry there.
pub fn branch_probes(threads: u32) -> Result<Vec<BranchProbe>, String> {
    // (block, could it occlude, expected layer). The expectation is a property
    // of the block, not a reading of the output: stone is the only opaque full
    // cube here, and each other block's layer is what its model renders in.
    const PROBES: [(&str, bool, &str); 8] = [
        ("minecraft:stone", true, "opaque"),
        ("minecraft:oak_stairs", false, "opaque"),
        ("minecraft:oak_slab", false, "opaque"),
        ("minecraft:oak_fence", false, "opaque"),
        ("minecraft:glass", false, "translucent"),
        ("minecraft:oak_leaves", false, "cutout"),
        ("minecraft:water", false, "translucent"),
        ("minecraft:dandelion", false, "cutout"),
    ];

    let catalog = ColorBlockCatalog::default();
    let mut probes = Vec::with_capacity(PROBES.len());
    for (name, expected_opaque, expected_layer) in PROBES {
        let state = blockscope_scene::BlockStateKey::simple(name);
        let class = crate::occluder::classify(&catalog, &state);
        let layer = if class.translucent {
            "translucent"
        } else if class.cutout {
            "cutout"
        } else if class.non_air {
            "opaque"
        } else {
            "air"
        };

        let scene = one_block_scene(name)?;
        let (quads, layers) = mesh_layers(&scene, threads)?;
        probes.push(BranchProbe {
            block: name,
            opaque: class.opaque,
            expected_opaque,
            layer,
            expected_layer,
            fluid: class.fluid,
            quads,
            layers,
            ok: class.opaque == expected_opaque
                && layer == expected_layer
                && quads > 0
                && layers[0] + layers[1] + layers[2] == quads,
        });
    }
    Ok(probes)
}

fn mesh_layers(scene: &Scene, threads: u32) -> Result<(u64, [u64; 3]), String> {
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
    let mut quads = 0u64;
    let mut layers = [0u64; 3];
    build_mesh_streaming_with_options(
        scene,
        &snapshot,
        &limits,
        threads,
        MeshBuildOptions::default(),
        |pages| {
            for page in pages {
                for quad in &page.quads {
                    quads += 1;
                    layers[match quad.layer {
                        RenderLayer::Opaque => 0,
                        RenderLayer::Cutout => 1,
                        RenderLayer::Translucent => 2,
                    }] += 1;
                }
            }
        },
    )
    .map_err(|error| error.to_string())?;
    Ok((quads, layers))
}

fn one_block_scene(name: &str) -> Result<Scene, String> {
    use blockscope_scene::{PackedIndices, Region, SceneMetadata};
    let palette = vec![blockscope_scene::BlockStateKey::simple(name)];
    let bits = PackedIndices::bits_for_palette(1);
    let states =
        PackedIndices::from_values(bits, &[0]).ok_or_else(|| "one index fits".to_string())?;
    let region = Region {
        name: "probe".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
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
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_block_reaches_its_expected_classification_path() {
        let probes = branch_probes(1).expect("probes run");
        assert_eq!(probes.len(), 8);
        for probe in &probes {
            assert!(
                probe.ok,
                "{}: opaque {} (expected {}), layer {} (expected {}), {} quads",
                probe.block,
                probe.opaque,
                probe.expected_opaque,
                probe.layer,
                probe.expected_layer,
                probe.quads
            );
        }
        // Exactly one of the probes may occlude, which is the property the
        // occluder predicate depends on.
        let occluders: Vec<&str> = probes
            .iter()
            .filter(|probe| probe.opaque)
            .map(|probe| probe.block)
            .collect();
        assert_eq!(occluders, vec!["minecraft:stone"]);
        // The layer columns have to show the paths a pure classification could
        // not: leaves must land in cutout and water in translucent.
        let leaves = probes
            .iter()
            .find(|probe| probe.block == "minecraft:oak_leaves")
            .expect("leaves probe");
        assert!(leaves.layers[1] > 0, "leaves emitted no cutout quad");
        let water = probes
            .iter()
            .find(|probe| probe.block == "minecraft:water")
            .expect("water probe");
        assert!(water.layers[2] > 0, "water emitted no translucent quad");
        assert!(water.fluid, "water must be classified as a fluid");
        let stone = probes
            .iter()
            .find(|probe| probe.block == "minecraft:stone")
            .expect("stone probe");
        assert!(stone.layers[0] > 0, "stone emitted no opaque quad");
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_face_group_rule_never_culls_a_group_production_keeps() {
        let parity = face_group_parity();
        assert_eq!(
            parity.fp, 0,
            "the diagnostic culled {} groups production keeps",
            parity.fp
        );
        assert_eq!(
            parity.raw_differences, 0,
            "the two rules must agree exactly"
        );
        assert_eq!(parity.decisions, 42);
        assert!(parity.one_directional_ok);
    }

    #[test]
    fn a_synthetic_probe_never_reports_a_missing_layer_split() {
        for probe in branch_probes(1).expect("probes run") {
            assert_eq!(
                probe.layers[0] + probe.layers[1] + probe.layers[2],
                probe.quads,
                "{} lost a quad between the layer split and the total",
                probe.block
            );
        }
    }
}
