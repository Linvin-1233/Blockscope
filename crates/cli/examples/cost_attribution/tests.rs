use super::{
    config::Config,
    execution::{run_census, run_checks, run_sensitivity, run_waterfall},
    exit_code,
    json::{ladder_to_json, not_yet_structured, scoped, sensitivity_to_json, waterfall_to_json},
    markdown::{print_census, print_checks},
    model::{CensusSection, CheckRow, Checks, Outcome, ProductionCensus},
    parity::parity_outcome,
};
use blockscope_render::{Camera, Coverage, CoverageOptions, RenderOptions, ladder};
use blockscope_scene::Scene;
use serde_json::json;

#[test]
fn a_produced_report_exits_zero() {
    assert_eq!(exit_code(Ok(())), 0);
}

#[test]
fn any_failure_exits_one() {
    assert_eq!(exit_code(Err("a failure".to_string())), 1);
}

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

#[test]
fn a_path_alone_requests_every_section_at_the_default_cap() {
    let config = Config::parse(&args(&["scene.litematic"])).expect("parses");
    assert_eq!(config.file, "scene.litematic");
    assert!(config.sections.is_none(), "no filter means every section");
    assert_eq!(config.max_cells, blockscope_render::DEFAULT_MAX_CELLS);
    assert!(config.wants("census"));
    assert!(config.wants("parity"));
}

#[test]
fn a_section_list_restricts_the_scope_and_nothing_else() {
    let config =
        Config::parse(&args(&["scene.litematic", "--section", "census,waste"])).expect("parses");
    assert!(config.wants("census"));
    assert!(config.wants("waste"));
    assert!(!config.wants("ladder"));
    assert!(!config.wants("parity"));
    // The cap and the path are untouched by the filter.
    assert_eq!(config.file, "scene.litematic");
    assert_eq!(config.max_cells, blockscope_render::DEFAULT_MAX_CELLS);
}

#[test]
fn an_unknown_section_names_the_alternatives() {
    let error = Config::parse(&args(&["s", "--section", "nope"])).expect_err("refused");
    assert!(error.contains("unknown section"), "{error}");
    assert!(
        error.contains("census"),
        "the error must list what is valid"
    );
}

#[test]
fn a_missing_path_is_refused_with_a_usage_line() {
    let error = Config::parse(&args(&["--section", "census"])).expect_err("refused");
    assert!(error.contains("usage"), "{error}");
}

#[test]
fn a_second_path_and_an_unknown_flag_are_refused() {
    assert!(Config::parse(&args(&["a", "b"])).is_err());
    assert!(Config::parse(&args(&["a", "--wat"])).is_err());
    assert!(Config::parse(&args(&["a", "--max-cells"])).is_err());
    assert!(Config::parse(&args(&["a", "--max-cells", "0"])).is_err());
    assert!(Config::parse(&args(&["a", "--max-cells", "nope"])).is_err());
}

#[test]
fn the_cap_is_taken_from_the_flag() {
    let config = Config::parse(&args(&["s", "--max-cells", "4096"])).expect("parses");
    assert_eq!(config.max_cells, 4096);
}

#[test]
fn json_mode_is_a_flag_and_does_not_change_the_scope() {
    let config = Config::parse(&args(&["s", "--json"])).expect("parses");
    assert!(config.json);
    assert!(config.sections.is_none(), "json must not imply a filter");
    assert_eq!(config.max_cells, blockscope_render::DEFAULT_MAX_CELLS);
}

#[test]
fn a_zero_result_and_an_unrun_section_are_different_states() {
    let measured_zero = Outcome::Measured(0u64);
    let not_run: Outcome<u64> = Outcome::NotRun;
    let not_applicable: Outcome<u64> = Outcome::NotApplicable("no client jar");
    let skipped: Outcome<u64> = Outcome::Skipped("section filter");

    let zero = measured_zero.to_json(|value| json!({ "count": value }));
    assert_eq!(zero["status"], "measured");
    assert_eq!(zero["value"]["count"], 0);

    // The other three carry no value at all, which is what makes `0`
    // unambiguous.
    for outcome in [&not_run, &not_applicable, &skipped] {
        let json = outcome.to_json(|value| json!({ "count": value }));
        assert!(
            json.get("value").is_none(),
            "a non-measured outcome must not carry a value"
        );
    }
    assert_eq!(
        not_run.to_json(|value| json!({ "count": value }))["status"],
        "not-run"
    );
    assert_eq!(
        not_applicable.to_json(|value| json!({ "count": value }))["reason"],
        "no client jar"
    );
    assert_eq!(
        skipped.to_json(|value| json!({ "count": value }))["status"],
        "skipped"
    );
}

/// One stone block, so the census and the sensitivity rows are cheap and known.
fn one_block_scene() -> Scene {
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, SceneMetadata};
    let palette = vec![BlockStateKey::simple("minecraft:stone")];
    let bits = PackedIndices::bits_for_palette(1);
    let states = PackedIndices::from_values(bits, &[0]).expect("one index fits");
    let region = Region {
        name: "t".to_string(),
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
    .expect("scene builds")
}

fn one_block() -> (
    blockscope_render::Grid,
    Camera,
    blockscope_render::AreaBuckets,
    blockscope_mesh::MeshStatistics,
) {
    let scene = one_block_scene();
    let mut grid = blockscope_render::Grid::new(&scene).expect("grid builds");
    let statistics = blockscope_render::attribute(&mut grid, &scene, 1).expect("attributes");
    let options = RenderOptions {
        width: 1280,
        height: 720,
        yaw: 45.0,
        elevation: 30.0,
        supersample: 1,
        ..Default::default()
    };
    let camera = Camera::new(&scene.bounds, &options).expect("camera builds");
    let areas = blockscope_render::attribute_areas(&grid, &scene, &camera, 1).expect("areas run");
    (grid, camera, areas, statistics)
}

/// The one-block scene plus its visibility pass, so the migrated sections can
/// be computed without a file.
fn one_block_inputs() -> (
    blockscope_render::Grid,
    Camera,
    blockscope_render::AreaBuckets,
    blockscope_mesh::MeshStatistics,
    blockscope_render::Visibility,
) {
    let (grid, camera, areas, statistics) = one_block();
    let coverage =
        Coverage::new(&grid, &camera, CoverageOptions::VALIDATED).expect("coverage builds");
    let seen = blockscope_render::visibility(&grid, &coverage, 1280.0, 720.0);
    (grid, camera, areas, statistics, seen)
}

#[test]
fn the_waterfall_section_owns_the_figures_both_formatters_read() {
    let (grid, camera, areas, _statistics, seen) = one_block_inputs();
    let section = run_waterfall(&grid, &seen, &areas, camera.forward());
    // The two figures are stored by execution, not derived by a reader.
    assert_eq!(section.total, section.fall.stages[0].quads_remaining);
    assert_eq!(
        section.submitted,
        section.fall.stages[section.fall.stages.len() - 1].quads_remaining
    );

    let json = waterfall_to_json(&section);
    assert_eq!(json["totalQuads"], section.total);
    assert_eq!(json["submittedQuads"], section.submitted);
    let stages = json["stages"].as_array().expect("an array of stages");
    assert_eq!(stages.len(), section.fall.stages.len());
    for (value, stage) in stages.iter().zip(&section.fall.stages) {
        assert_eq!(value["stage"], stage.label);
        assert_eq!(value["quadsRemaining"], stage.quads_remaining);
        assert_eq!(value["quadsDropped"], stage.quads_dropped);
        assert_eq!(value["trianglesSaved"], stage.triangles_saved);
        assert_eq!(value["cumulativeMicros"], stage.cumulative_micros);
        assert_eq!(value["incrementalMicros"], stage.incremental_micros);
    }
    for (name, index) in [
        ("belowQuarterPixel", 0),
        ("belowOnePixel", 1),
        ("atOrAboveOnePixel", 2),
    ] {
        assert_eq!(
            json["submittedByArea"][name],
            section.fall.submitted_by_area[index]
        );
    }
    for (name, index) in [("opaque", 0), ("cutout", 1), ("translucent", 2)] {
        assert_eq!(
            json["submittedByLayer"][name],
            section.fall.submitted_by_layer[index]
        );
    }
}

#[test]
fn the_ladder_json_keeps_every_field_of_every_row() {
    let (grid, camera, _areas, _statistics, seen) = one_block_inputs();
    let rows = ladder(&grid, &seen, camera.forward());
    let json = ladder_to_json(&rows);
    let array = json.as_array().expect("an array of rungs");
    assert_eq!(array.len(), rows.len());
    assert_eq!(array.len(), 5, "one rung per granularity, in a fixed order");
    for (value, row) in array.iter().zip(&rows) {
        assert_eq!(value["granularity"], row.granularity.label());
        assert_eq!(value["visibleUnits"], row.visible_units);
        assert_eq!(value["submittedQuads"], row.submitted_quads);
        assert_eq!(value["submittedTriangles"], row.submitted_triangles);
        assert_eq!(value["drawCallsCompact"], row.draw_calls_compact);
        assert_eq!(value["drawCallsFallback"], row.draw_calls_fallback);
        assert_eq!(value["stateChangesCompact"], row.state_changes_compact);
        assert_eq!(value["residentBytes"], row.resident_bytes);
        assert_eq!(value["cullingMicros"], row.culling_micros);
    }
    assert_eq!(array[0]["granularity"], "region 256x64x256");
    assert_eq!(array[4]["granularity"], "block 1^3");
}

#[test]
fn the_checks_are_decided_in_execution_over_the_one_block_scene() {
    let (grid, camera, areas, statistics, seen) = one_block_inputs();
    let section = run_waterfall(&grid, &seen, &areas, camera.forward());
    let rows = ladder(&grid, &seen, camera.forward());
    #[cfg(feature = "gpu")]
    let classes = blockscope_render::RecordClasses::Production(RenderOptions {
        width: 1280,
        height: 720,
        yaw: 45.0,
        elevation: 30.0,
        supersample: 1,
        ..Default::default()
    });
    #[cfg(not(feature = "gpu"))]
    let classes = blockscope_render::RecordClasses::Approximate;
    let records =
        blockscope_render::record_report(&grid, &seen, camera.forward(), classes.is_production());
    let waste = blockscope_render::page_waste(&grid, &seen, camera.forward());
    let memory =
        blockscope_render::MemoryReport::new(blockscope_render::DEFAULT_MAX_CELLS, Vec::new());
    let checks = run_checks(&section, &rows, &statistics, &records, &waste, &memory);
    assert_eq!(
        checks.rows.len(),
        6,
        "six checks, and no budget row because this run recorded no checkpoint"
    );
    assert!(
        checks.rows.iter().all(|row| row.ok),
        "every check must hold on the one-block scene: {:?}",
        checks.rows
    );
    print_checks(&checks);
}

#[test]
fn the_census_json_keeps_every_field_of_the_section() {
    let (grid, _camera, _areas, statistics, _seen) = one_block_inputs();
    let scene = one_block_scene();
    let section = run_census(&grid, &scene, &statistics);
    let json = section.to_json();
    assert_eq!(json["grid"]["min"], json!(section.grid_min));
    assert_eq!(json["grid"]["size"], json!(section.grid_size));
    assert_eq!(json["regions"], section.regions);
    assert_eq!(json["quads"], section.quads);
    assert_eq!(json["opaqueQuads"], section.opaque_quads);
    assert_eq!(json["cutoutQuads"], section.cutout_quads);
    assert_eq!(json["translucentQuads"], section.translucent_quads);
    assert_eq!(json["blocksVisited"], section.blocks_visited);
    assert_eq!(json["unknownBlocks"], section.unknown_blocks);
    assert_eq!(json["pages"], section.pages);
    assert_eq!(json["walls"], section.walls);
    assert_eq!(json["wallFraction"], section.wall_fraction);
    assert_eq!(json["opaqueBlocks"], section.opaque_blocks);
    assert_eq!(json["nonAirBlocks"], section.non_air_blocks);
    match section.production {
        Some(production) => {
            assert_eq!(json["production"]["pages"], production.pages);
            assert_eq!(json["production"]["walls"], production.walls);
            assert_eq!(json["production"]["agrees"], production.agrees);
        }
        None => assert_eq!(json["production"]["status"], "unavailable"),
    }

    // A lone stone block: one cell, one region, six quads, one page.
    assert_eq!(section.grid_size, [1, 1, 1]);
    assert_eq!(section.regions, 1);
    assert_eq!(section.quads, 6);
    assert_eq!(section.blocks_visited, 1);
    assert_eq!(section.pages, 1);
    assert_eq!(section.opaque_blocks, 1);
    assert_eq!(section.non_air_blocks, 1);
    // The diagnostic counts this page as a wall page, and the reason is a
    // definitional edge rather than an accident of this test: `wall_census`
    // opens a page face only for a non-opaque cell the grid holds, and this
    // scene's grid holds exactly one opaque cell, so no face is ever opened.
    // A page the scene covers only partly can therefore be counted closed
    // even though "all 256 blocks on that face" do not exist. On `000001`
    // the edge does not arise (0 of 2,744 walls). It is pinned here and
    // reported rather than assumed away; under the gpu feature production's
    // own `PageGraph::wall_summary` reports the same 1 of 1 on this scene,
    // so the two implementations share the treatment instead of diverging.
    assert_eq!(section.walls, 1);
    if cfg!(feature = "gpu") {
        assert!(
            section.production.is_some(),
            "the gpu build reaches production's own census"
        );
    } else {
        assert!(section.production.is_none());
    }
}

#[test]
fn print_census_takes_only_the_structured_result() {
    // The review criterion is the signature: this compiles with a value built
    // from nothing but numbers, so the printer holds no grid, no scene and no
    // statistics, and cannot recompute the census or the agreement verdict.
    print_census(&CensusSection {
        grid_min: [0, 0, 0],
        grid_size: [1, 1, 1],
        regions: 1,
        quads: 6,
        opaque_quads: 6,
        cutout_quads: 0,
        translucent_quads: 0,
        blocks_visited: 1,
        unknown_blocks: 0,
        pages: 1,
        walls: 0,
        wall_fraction: 0.0,
        opaque_blocks: 1,
        non_air_blocks: 1,
        production: Some(ProductionCensus {
            pages: 1,
            walls: 0,
            agrees: true,
        }),
    });
}

#[test]
fn a_section_without_a_structured_path_is_not_run_and_carries_no_value() {
    // `not-run` is its own state: nothing decided to skip these sections, they
    // simply have no structured execution yet.
    let json = not_yet_structured();
    assert_eq!(json["status"], "not-run");
    assert!(json.get("value").is_none());
}

/// The one-block scene with the record report parity reads, under whichever
/// classifier this build reaches.
fn one_block_records() -> (
    blockscope_render::Grid,
    Scene,
    RenderOptions,
    blockscope_render::RecordReport,
) {
    let (grid, camera, _areas, _statistics, seen) = one_block_inputs();
    let scene = one_block_scene();
    let options = RenderOptions {
        width: 1280,
        height: 720,
        yaw: 45.0,
        elevation: 30.0,
        supersample: 1,
        ..Default::default()
    };
    #[cfg(feature = "gpu")]
    let classes = blockscope_render::RecordClasses::Production(options.clone());
    #[cfg(not(feature = "gpu"))]
    let classes = blockscope_render::RecordClasses::Approximate;
    let records =
        blockscope_render::record_report(&grid, &seen, camera.forward(), classes.is_production());
    (grid, scene, options, records)
}

#[test]
#[cfg(not(feature = "gpu"))]
fn parity_is_not_applicable_without_the_gpu_feature_whatever_the_filter_says() {
    let (grid, scene, options, records) = one_block_records();
    // Including the filter that excludes parity: without production's
    // classifiers the section does not apply, which is neither a skip nor an
    // unrun section.
    for arguments in [
        vec!["s"],
        vec!["s", "--section", "parity"],
        vec!["s", "--section", "census"],
    ] {
        let config = Config::parse(&args(&arguments)).expect("parses");
        match parity_outcome(&config, &grid, &scene, &options, &records, 1)
            .expect("nothing is computed")
        {
            Outcome::NotApplicable(reason) => {
                assert_eq!(reason, "requires the gpu feature");
            }
            other => panic!("expected not-applicable, got {other:?}"),
        }
    }
}

#[test]
#[cfg(feature = "gpu")]
fn an_excluded_parity_section_is_skipped_and_never_reported_as_not_run() {
    let (grid, scene, options, records) = one_block_records();
    let excluded = Config::parse(&args(&["s", "--section", "census"])).expect("parses");
    match parity_outcome(&excluded, &grid, &scene, &options, &records, 1)
        .expect("nothing is computed")
    {
        Outcome::Skipped(reason) => assert_eq!(reason, "excluded by --section"),
        other => panic!("expected skipped, got {other:?}"),
    }
    // In scope it is measured, so the three states stay distinct.
    let in_scope = Config::parse(&args(&["s"])).expect("parses");
    assert!(matches!(
        parity_outcome(&in_scope, &grid, &scene, &options, &records, 1).expect("parity runs"),
        Outcome::Measured(_)
    ));
}

#[test]
#[cfg(feature = "gpu")]
fn the_parity_section_preserves_the_not_comparable_row() {
    use super::{json::parity_to_json, parity::run_parity, parity_markdown::print_parity};
    let (grid, scene, options, records) = one_block_records();
    let section = run_parity(&grid, &scene, &options, &records, 1).expect("parity runs");

    // A not-comparable row stays not comparable: it is neither a pass nor a
    // failure, and it is not a not-applicable section.
    assert!(matches!(
        section.visibility.status,
        blockscope_render::ParityStatus::NotComparable(_)
    ));
    assert!(!section.visibility.status.is_gate());

    let json = parity_to_json(&section);
    assert_eq!(json["rows"]["visibility"]["verdict"], "not-comparable");
    assert_eq!(json["rows"]["visibility"]["isGate"], false);
    assert!(json["rows"]["visibility"]["verdictReason"].is_string());
    // The comparable rows keep their own classification, whatever it is.
    for key in ["recordClass", "faceGroup"] {
        let verdict = json["rows"][key]["verdict"]
            .as_str()
            .expect("a verdict string");
        assert!(
            verdict == "holds" || verdict == "violated",
            "{key} verdict was {verdict}"
        );
    }
    assert_eq!(json["visibilityZoom"], 4.0);
    assert_eq!(
        json["branchProbes"].as_array().expect("probes").len(),
        section.probes.len()
    );
    assert_eq!(
        json["reportingPath"]["reportCompactQuads"],
        section.report_compact_quads
    );
    // The count cross-check is not a proof, and the independent proof does not
    // apply when the report itself classified with production `qualify`.
    match &section.independent_proof {
        Outcome::NotApplicable(reason) => assert!(reason.contains("against itself")),
        other => panic!("expected not-applicable, got {other:?}"),
    }
    // The printer's whole input is this value: no grid, no scene, no camera,
    // no render options, and nothing to recompute with.
    print_parity(&section);
}

#[test]
fn an_excluded_section_is_skipped_in_json_and_keeps_no_value() {
    let measured: Outcome<u64> = Outcome::Measured(7);
    let in_scope = scoped(true, &measured, |value| json!({ "count": value }));
    assert_eq!(in_scope["status"], "measured");
    assert_eq!(in_scope["value"]["count"], 7);

    // Excluded by the filter: reported as skipped, and carrying no value, so
    // a consumer cannot read a number the run did not report.
    let excluded = scoped(false, &measured, |value| json!({ "count": value }));
    assert_eq!(excluded["status"], "skipped");
    assert_eq!(excluded["reason"], "excluded by --section");
    assert!(excluded.get("value").is_none());
}

#[test]
fn print_checks_takes_only_the_structured_result() {
    // The review criterion is the signature itself: this call compiles with a
    // value built from nothing but verdicts and strings, so nothing reachable
    // from the printer's parameters owns or borrows a grid, a scene, a
    // camera, a mesh or an attribution input.
    print_checks(&Checks {
        rows: vec![CheckRow {
            label: "a verdict the printer was given",
            ok: true,
            detail: "1 against 1".to_string(),
        }],
    });
}

#[test]
fn sensitivity_runs_each_predicate_exactly_once() {
    let (grid, camera, areas, statistics) = one_block();
    let (rows, executions) =
        run_sensitivity(&grid, &camera, &areas, &statistics).expect("sensitivity runs");
    assert_eq!(
        executions, 3,
        "one execution per predicate, not one per reader"
    );
    assert_eq!(rows.len(), 3);
    assert_eq!(executions, rows.len());
    assert!(
        rows.iter().all(|row| row.conserved),
        "every predicate must conserve the quad total"
    );
    // Fixed order, so a consumer can rely on index 0 being production.
    assert_eq!(rows[0].predicate, "opaque");
    assert!(!rows[0].counterfactual);
    assert!(rows[1].counterfactual);
    assert!(rows[2].counterfactual);
}

#[test]
fn the_sensitivity_json_keeps_every_field_of_every_row() {
    let (grid, camera, areas, statistics) = one_block();
    let (rows, _) = run_sensitivity(&grid, &camera, &areas, &statistics).expect("sensitivity runs");
    let json = sensitivity_to_json(&rows);
    let array = json.as_array().expect("an array of rows");
    assert_eq!(array.len(), rows.len());
    for (value, row) in array.iter().zip(&rows) {
        assert_eq!(value["predicate"], row.predicate);
        assert_eq!(value["counterfactual"], row.counterfactual);
        assert_eq!(value["occluderBlocks"], row.occluder_blocks);
        assert_eq!(value["visibleBlocks"], row.visible_blocks);
        assert_eq!(value["occlusionDropped"], row.occlusion_dropped);
        assert_eq!(value["submittedQuads"], row.submitted);
        assert_eq!(value["conserved"], row.conserved);
    }
    // A lone stone block under this diagonal camera: one occluder under
    // every predicate, one visible block, and three submitted quads because
    // the 45/30 view turns three of the six face groups toward the camera.
    // (The axis-aligned unit test submits one; the two baselines protect
    // different things and must not share an expectation.)
    for value in array {
        assert_eq!(value["occluderBlocks"], 1);
        assert_eq!(value["visibleBlocks"], 1);
        assert_eq!(value["submittedQuads"], 3);
    }
}
