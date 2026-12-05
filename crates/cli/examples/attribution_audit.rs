//! Ground-truth attribution audit driver.
//!
//! Compares the diagnostic's block attribution against the mesher's own
//! `BlockInstance` quad ranges, and measures whether any mismatch crosses a
//! visibility boundary. This is a verification tool, not part of the report.
//!
//! ```text
//! cargo run --release -p blockscope-cli --features diagnostics \
//!   --example attribution_audit -- fixtures/private/000001.litematic
//! ```

use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
use blockscope_render::{
    Camera, Coverage, CoverageOptions, Grid, RenderOptions, attribute, audit, visibility,
};
use blockscope_scene::Scene;

const YAW: f32 = 45.0;
const ELEVATION: f32 = 30.0;
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let path = std::env::args()
        .nth(1)
        .ok_or_else(|| "usage: attribution_audit <file.litematic>".to_string())?;
    let scene = load(&path)?;

    let mut grid = Grid::new(&scene)?;
    let threads = std::thread::available_parallelism()
        .map(|value| value.get() as u32)
        .unwrap_or(1);
    attribute(&mut grid, &scene, threads)?;

    let options = RenderOptions {
        width: WIDTH,
        height: HEIGHT,
        yaw: YAW,
        elevation: ELEVATION,
        supersample: 1,
        ..Default::default()
    };
    let camera = Camera::new(&scene.bounds, &options).map_err(|error| error.to_string())?;
    let coverage = Coverage::new(&grid, &camera, CoverageOptions::VALIDATED)?;
    let seen = visibility(&grid, &coverage, f64::from(WIDTH), f64::from(HEIGHT));
    let report = audit(&grid, &scene, &seen, camera.forward(), threads)?;

    println!("## Attribution audit");
    println!("ground truth: the mesher's own BlockInstance quad ranges");
    println!("checked quads            {}", report.checked);
    println!("matched                  {}", report.matched);
    println!(
        "mismatched               {} ({:.4}%)",
        report.mismatched,
        100.0 * report.mismatch_rate()
    );
    println!("  clamped into place     {}", report.clamped_into_place);
    println!("  offset one axis by one {}", report.offset_one_axis);
    println!("  any other offset       {}", report.offset_other);
    println!(
        "  by layer               opaque {} cutout {} translucent {}",
        report.mismatched_by_layer[0], report.mismatched_by_layer[1], report.mismatched_by_layer[2]
    );
    println!();
    println!("## Effect on the visibility statistics");
    println!(
        "mismatches crossing a visibility boundary  {}",
        report.crossed_visibility
    );
    println!(
        "quads crossing a visibility boundary       {}",
        report.crossed_visibility_quads
    );
    println!(
        "submitted under the true attribution       {}",
        report.submitted_truth
    );
    println!(
        "submitted under the reported attribution   {}",
        report.submitted_attributed
    );
    println!(
        "delta                                      {}",
        report.submitted_delta()
    );
    Ok(())
}

fn load(path: &str) -> Result<Scene, String> {
    let input = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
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
    let file = LitematicFile::parse_bytes(&input, &decode_limits, &scene_limits)
        .map_err(|error| error.to_string())?;
    file.into_scene().map_err(|error| error.to_string())
}
