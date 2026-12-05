//! Integration baseline for the `000001` stress fixture.
//!
//! The one-block unit test pins the formulas; this pins the behaviour on a real
//! scene, which is where a migration can change a口径 without changing a
//! formula. Both are needed.
//!
//! The fixture is private, so the test prints a skip line when it is absent and
//! otherwise runs in full. It is deliberately **not** weakened for CI: when the
//! fixture exists, every assertion executes.
#![cfg(feature = "diagnostics")]

use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
use blockscope_render::{
    Camera, Coverage, CoverageOptions, Granularity, RenderOptions, attribute, attribute_areas,
    ladder, visibility, waterfall, waterfall_submitted, waterfall_total,
};
use blockscope_scene::Scene;

const FIXTURE: &str = "../../fixtures/private/000001.litematic";

fn load(path: &str) -> Scene {
    let input = std::fs::read(path).expect("fixture reads");
    let decode_limits = DecodeLimits {
        max_input_bytes: 1 << 40,
        max_decompressed_bytes: 1 << 40,
        max_total_bytes: 1 << 40,
        ignore_block_entity_nbt: true,
        ..Default::default()
    };
    let scene_limits = LitematicLimits {
        max_volume_per_region: 1_000_000_000_000,
        max_total_volume: 1_000_000_000_000,
        ..Default::default()
    };
    LitematicFile::parse_bytes(&input, &decode_limits, &scene_limits)
        .expect("fixture parses")
        .into_scene()
        .expect("scene builds")
}

#[test]
fn the_000001_waterfall_and_ladder_match_the_recorded_baseline() {
    if !std::path::Path::new(FIXTURE).exists() {
        println!("skipping: {FIXTURE} is not present");
        return;
    }

    let scene = load(FIXTURE);
    let mut grid = blockscope_render::Grid::new(&scene).expect("grid builds");
    attribute(&mut grid, &scene, 4).expect("attribution runs");

    let options = RenderOptions {
        width: 1280,
        height: 720,
        yaw: 45.0,
        elevation: 30.0,
        supersample: 1,
        ..Default::default()
    };
    let camera = Camera::new(&scene.bounds, &options).expect("camera builds");
    let coverage =
        Coverage::new(&grid, &camera, CoverageOptions::VALIDATED).expect("coverage builds");
    let areas = attribute_areas(&grid, &scene, &camera, 4).expect("areas run");
    let seen = visibility(&grid, &coverage, 1280.0, 720.0);
    let fall = waterfall(&grid, &seen, &areas, camera.forward());
    let rows = ladder(&grid, &seen, camera.forward());

    // The waterfall, stage by stage. A formula change anywhere in the pipeline
    // lands here.
    assert_eq!(waterfall_total(&fall), 87_884_623, "total quads");
    assert_eq!(
        fall.stages[1].quads_dropped, 0,
        "frustum drops nothing on auto-fit"
    );
    assert_eq!(fall.stages[2].quads_dropped, 80_145_290, "occlusion drops");
    assert_eq!(fall.stages[3].quads_dropped, 3_719_925, "backface drops");
    assert_eq!(waterfall_submitted(&fall), 4_019_408, "submitted quads");

    // Conservation, restated on the real scene.
    let dropped: u64 = fall.stages.iter().map(|stage| stage.quads_dropped).sum();
    assert_eq!(dropped + waterfall_submitted(&fall), waterfall_total(&fall));

    // The ladder's units and submitted quads per rung. Resident bytes are
    // deliberately not pinned: they depend on the record classifier, which is
    // configured separately from the geometry.
    let expected: [(Granularity, u64, u64); 5] = [
        (Granularity::Region, 4, 45_840_450),
        (Granularity::Page, 881, 10_803_493),
        (Granularity::Cell8, 4_520, 8_770_912),
        (Granularity::Cell4, 23_482, 6_720_746),
        (Granularity::Block, 856_899, 4_019_408),
    ];
    for (granularity, units, submitted) in expected {
        let row = rows
            .iter()
            .find(|row| row.granularity == granularity)
            .unwrap_or_else(|| panic!("{} rung is missing", granularity.label()));
        assert_eq!(
            row.visible_units,
            units,
            "{} visible units",
            granularity.label()
        );
        assert_eq!(
            row.submitted_quads,
            submitted,
            "{} submitted quads",
            granularity.label()
        );
    }

    // The block rung is the same quantity the waterfall computes, on the real
    // scene and not only on a toy one.
    let block = rows
        .iter()
        .find(|row| row.granularity == Granularity::Block)
        .expect("block rung");
    assert_eq!(block.submitted_quads, waterfall_submitted(&fall));
}
