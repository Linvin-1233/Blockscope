//! Minimal cost-attribution driver: load a scene, attribute it, and print the
//! drop-reason waterfall and the granularity ladder.
//!
//! This example exists to verify the diagnostic and to show its numbers. It is
//! **not** the diagnostic's interface: flags, JSON output, section filtering,
//! the textured variant, and the resolution sweep belong to a later slice.
//!
//! ```text
//! cargo run --release -p blockscope-cli --features diagnostics \
//!   --example cost_attribution -- fixtures/private/000001.litematic
//! ```
//!
//! Exit codes: 0 when the report is produced, 1 on a load, grid, attribution,
//! camera, coverage, area, or empty-scene failure.

use blockscope_render::{
    Camera, Coverage, CoverageOptions, RenderOptions, attribute_areas, attribute_with_classes,
    coverage_gap, depth_distribution, ladder, page_waste, record_report, require_a_meshed_scene,
    visibility, world_axis_distribution,
};

#[path = "cost_attribution/config.rs"]
mod config;
#[path = "cost_attribution/execution.rs"]
mod execution;
#[path = "cost_attribution/formatting/json.rs"]
mod json;
#[path = "cost_attribution/formatting/markdown.rs"]
mod markdown;
#[path = "cost_attribution/model.rs"]
mod model;
#[path = "cost_attribution/parity.rs"]
mod parity;
#[path = "cost_attribution/formatting/parity.rs"]
mod parity_markdown;
#[path = "cost_attribution/formatting/resources.rs"]
mod resources;
#[cfg(test)]
#[path = "cost_attribution/tests.rs"]
mod tests;

use config::{Config, ELEVATION, HEIGHT, PYRAMID_LEVELS, WIDTH, YAW};
use execution::{checkpoint, load, run_census, run_checks, run_sensitivity, run_waterfall};
use json::{
    ladder_to_json, not_yet_structured, parity_to_json, scoped, sensitivity_to_json,
    waterfall_to_json,
};
use markdown::{
    print_attribution_deviation, print_census, print_checks, print_ladder, print_rules,
    print_sensitivity, print_waterfall,
};
use model::{ExecutedConfig, Outcome, Sections};
use parity::parity_outcome;
#[cfg(feature = "gpu")]
use parity_markdown::print_parity;
use resources::{print_depth, print_memory, print_pyramids, print_records, print_waste};

fn main() {
    std::process::exit(exit_code(run()));
}

/// The example's exit contract: 0 when the report is produced, 1 on any
/// load, grid, attribution, camera, coverage, area, or empty-scene failure.
fn exit_code(result: Result<(), String>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
    }
}

fn run() -> Result<(), String> {
    let started = std::time::Instant::now();
    let mut checkpoints: Vec<blockscope_render::Checkpoint> = Vec::new();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = Config::parse(&args)?;

    let scene = load(&config.file)?;
    checkpoints.push(checkpoint("after parse", &started, 0, 0, 0));
    let mut grid = blockscope_render::Grid::new_with_limit(&scene, config.max_cells)
        .map_err(|error| format!("cannot build the occluder grid: {error}"))?;
    checkpoints.push(checkpoint(
        "after grid",
        &started,
        grid.logical_bytes(),
        0,
        0,
    ));
    let threads = std::thread::available_parallelism()
        .map(|value| value.get() as u32)
        .unwrap_or(1);
    let options = RenderOptions {
        width: WIDTH,
        height: HEIGHT,
        yaw: YAW,
        elevation: ELEVATION,
        supersample: 1,
        ..Default::default()
    };
    // Production `compact::qualify` is the authority on the record class, so it
    // is used whenever the gpu feature makes it reachable.
    #[cfg(feature = "gpu")]
    let classes = blockscope_render::RecordClasses::Production(options.clone());
    #[cfg(not(feature = "gpu"))]
    let classes = blockscope_render::RecordClasses::Approximate;

    let statistics = attribute_with_classes(&mut grid, &scene, threads, &classes)?;
    require_a_meshed_scene(&statistics)?;
    checkpoints.push(checkpoint(
        "after attribution",
        &started,
        grid.logical_bytes(),
        0,
        0,
    ));

    let camera = Camera::new(&scene.bounds, &options).map_err(|error| error.to_string())?;
    let coverage = Coverage::new(&grid, &camera, CoverageOptions::VALIDATED)?;
    let areas = attribute_areas(&grid, &scene, &camera, threads)?;
    let seen = visibility(&grid, &coverage, f64::from(WIDTH), f64::from(HEIGHT));
    checkpoints.push(checkpoint(
        "after visibility",
        &started,
        grid.logical_bytes(),
        coverage.logical_bytes(),
        seen.logical_bytes(),
    ));
    let depth = depth_distribution(&grid, &seen, &camera, 16);
    let world = world_axis_distribution(&grid, &seen, &camera, 16, None);
    let waste = page_waste(&grid, &seen, camera.forward());
    let records = record_report(&grid, &seen, camera.forward(), classes.is_production());
    let mut pyramids: Vec<blockscope_render::Pyramid> = Vec::new();
    for rule in blockscope_render::VisualRule::ALL {
        pyramids.push(blockscope_render::pyramid(
            &scene,
            rule,
            PYRAMID_LEVELS,
            &camera,
            (f64::from(WIDTH), f64::from(HEIGHT)),
            threads,
        )?);
        checkpoints.push(checkpoint(
            match rule {
                blockscope_render::VisualRule::Majority => "after pyramid majority",
                blockscope_render::VisualRule::OpaqueMajority => "after pyramid opaque-maj",
                blockscope_render::VisualRule::MaterialClass => "after pyramid material",
            },
            &started,
            grid.logical_bytes(),
            coverage.logical_bytes(),
            seen.logical_bytes(),
        ));
    }
    let memory = blockscope_render::MemoryReport::new(config.max_cells, checkpoints);

    let executed = ExecutedConfig {
        scene: config.file.clone(),
        material_source: "colour catalogue",
        yaw: YAW,
        elevation: ELEVATION,
        camera_fit: "auto-fit (no target, no zoom)",
        width: WIDTH,
        height: HEIGHT,
        sample_spacing: CoverageOptions::VALIDATED.sample_spacing,
        sub_samples: CoverageOptions::VALIDATED.sub_samples,
        occluder_set: "opaque (production predicate)",
        depth_precision: "f32",
        max_cells: config.max_cells,
        cell_budget_bytes: memory.cell_budget_bytes,
    };

    // Execution: every reported result is computed once, here, and `Sections` is
    // the only owner the two formatters read.
    //
    // The waterfall and the ladder are computed even when `--section` excludes
    // them: the checks section and the sensitivity cross-check read them, so
    // skipping the computation would change what another section reports, which
    // `--section` must never do.
    //
    // The census is read by nothing else, so an excluded run skips it and reports
    // the skip rather than a number.
    let census = if config.wants("census") {
        Outcome::Measured(run_census(&grid, &scene, &statistics))
    } else {
        Outcome::Skipped("excluded by --section")
    };
    let waterfall_section = run_waterfall(&grid, &seen, &areas, camera.forward());
    let ladder_rows = ladder(&grid, &seen, camera.forward());
    // Execution: the three predicates are computed once, here, and the rows are
    // the only source both formatters read.
    let sensitivity = if config.wants("sensitivity") {
        let (rows, executions) = run_sensitivity(&grid, &camera, &areas, &statistics)?;
        debug_assert_eq!(executions, rows.len(), "one execution per predicate");
        Outcome::Measured(rows)
    } else {
        Outcome::Skipped("excluded by --section")
    };
    let checks = run_checks(
        &waterfall_section,
        &ladder_rows,
        &statistics,
        &records,
        &waste,
        &memory,
    );
    // Execution: the parity comparison, skipped when `--section` excludes it
    // because nothing else reads it. Without the gpu feature it does not apply.
    let parity = parity_outcome(&config, &grid, &scene, &options, &records, threads)?;
    let sections = Sections {
        census,
        waterfall: Outcome::Measured(waterfall_section),
        ladder: Outcome::Measured(ladder_rows),
        sensitivity,
        parity,
        checks,
    };

    if config.json {
        let report = serde_json::json!({
            "config": executed.to_json(),
            "sections": {
                "census": sections.census.to_json(|section| section.to_json()),
                "waterfall": scoped(
                    config.wants("waterfall"),
                    &sections.waterfall,
                    waterfall_to_json,
                ),
                "ladder": scoped(config.wants("ladder"), &sections.ladder, |rows| {
                    ladder_to_json(rows)
                }),
                "parity": sections.parity.to_json(parity_to_json),
                "sensitivity": sections.sensitivity.to_json(|rows| sensitivity_to_json(rows)),
                // Printed by the Markdown path, but not computed into the report
                // value yet, so they are not-run rather than skipped.
                "records": not_yet_structured(),
                "pyramid": not_yet_structured(),
                "depth": not_yet_structured(),
                "waste": not_yet_structured(),
                "memory": not_yet_structured(),
            },
            // Named so a consumer cannot mistake absence for a zero result.
            "notYetInStructuredReport": ["records", "pyramid", "depth", "waste", "memory"],
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?
        );
        return Ok(());
    }

    if config.sections.is_some() {
        println!("Section filter active. Unlisted sections are not printed. The census");
        println!("and the sensitivity rows are not computed either, because no other");
        println!("section reads them. Every other section is still computed, because the");
        println!("checks section reads the waterfall, the ladder, the records, the waste");
        println!("and the memory rows; the plan records that as the remaining half of this");
        println!("contract.");
        println!();
    }
    if config.wants("rules") || config.wants("attribution") {
        print_rules();
        print_attribution_deviation();
        if let Some(gap) = coverage_gap(&statistics) {
            println!("## Known gap");
            println!("{gap}");
            println!();
        }
    }
    if let Outcome::Measured(section) = &sections.census {
        print_census(section);
    }
    if config.wants("waterfall")
        && let Outcome::Measured(section) = &sections.waterfall
    {
        print_waterfall(section);
    }
    if config.wants("ladder")
        && let Outcome::Measured(rows) = &sections.ladder
    {
        print_ladder(rows);
    }
    if let (Outcome::Measured(sensitivity_rows), Outcome::Measured(ladder_rows)) =
        (&sections.sensitivity, &sections.ladder)
    {
        print_sensitivity(sensitivity_rows, statistics.blocks_visited, ladder_rows);
    }
    match &sections.parity {
        #[cfg(feature = "gpu")]
        Outcome::Measured(section) => print_parity(section),
        Outcome::NotApplicable(_) => {
            println!("## Production parity");
            println!("unavailable: the parity comparison needs the gpu feature, because");
            println!("production's classifiers live behind it. Nothing is substituted here.");
            println!();
        }
        // Skipped by `--section`, so nothing is printed and the JSON reports the
        // skip. Not run is a different state and this path never produces it.
        _ => {}
    }
    if config.wants("records") {
        print_records(&records, classes.label());
    }
    if config.wants("pyramid") {
        print_pyramids(&pyramids);
    }
    if config.wants("depth") {
        print_depth(&depth, &world);
    }
    if config.wants("waste") {
        print_waste(&waste);
    }
    if config.wants("memory") {
        print_memory(&memory);
    }
    print_checks(&sections.checks);
    Ok(())
}
