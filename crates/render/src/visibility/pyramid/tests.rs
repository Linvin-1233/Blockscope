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
        let first = pyramid(&source, rule, 1, &camera, (256.0, 256.0), 1).expect("pyramid builds");
        let second = pyramid(&source, rule, 1, &camera, (256.0, 256.0), 1).expect("pyramid builds");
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
