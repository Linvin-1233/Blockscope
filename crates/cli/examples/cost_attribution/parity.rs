use blockscope_render::RenderOptions;
use blockscope_scene::Scene;

use super::config::Config;
use super::model::{Outcome, ParityValue};
#[cfg(feature = "gpu")]
use super::{
    config::{HEIGHT, WIDTH},
    model::{ParitySection, ReportingPath},
};
#[cfg(feature = "gpu")]
use blockscope_render::Camera;

/// Execution: every parity comparison, the zoom camera included. The printer
/// used to run all of this itself, which is why a `--json` run reported the
/// section as not run.
#[cfg(feature = "gpu")]
pub(super) fn run_parity(
    grid: &blockscope_render::Grid,
    scene: &Scene,
    options: &RenderOptions,
    records: &blockscope_render::RecordReport,
    threads: u32,
) -> Result<ParitySection, String> {
    use blockscope_render::{face_group_parity, record_class_parity, visibility_parity};

    let record = record_class_parity(scene, options, threads)?;
    let face = face_group_parity();
    // Production's page graph culls nothing on an auto-fit camera, so the
    // visibility comparison uses a zoomed camera where it actually decides.
    let visibility_zoom = 4.0;
    let zoom_options = RenderOptions {
        camera_zoom: Some(visibility_zoom),
        ..options.clone()
    };
    let zoom_camera =
        Camera::new(&scene.bounds, &zoom_options).map_err(|error| error.to_string())?;
    let visibility = visibility_parity(grid, scene, &zoom_camera, &scene.bounds, WIDTH, HEIGHT);
    let production_compact_quads = record.tp + record.false_negatives;
    let reporting_uses_production = records.compact_quads == production_compact_quads;
    let independent_proof = if reporting_uses_production {
        Outcome::NotApplicable(
            "the report's byte rows were built by production compact::qualify, so a comparison would be against itself",
        )
    } else {
        Outcome::Measured(ReportingPath {
            report_compact_quads: records.compact_quads,
            production_compact_quads,
        })
    };
    Ok(ParitySection {
        report_compact_quads: records.compact_quads,
        production_compact_quads,
        reporting_uses_production,
        independent_proof,
        record,
        face,
        visibility,
        visibility_zoom,
        probes: blockscope_render::branch_probes(threads)?,
    })
}

/// Execution: the parity outcome for this configuration. Nothing else in the
/// report reads parity, so an excluded run skips the computation.
#[cfg(feature = "gpu")]
pub(super) fn parity_outcome(
    config: &Config,
    grid: &blockscope_render::Grid,
    scene: &Scene,
    options: &RenderOptions,
    records: &blockscope_render::RecordReport,
    threads: u32,
) -> Result<Outcome<ParityValue>, String> {
    if !config.wants("parity") {
        return Ok(Outcome::Skipped("excluded by --section"));
    }
    Ok(Outcome::Measured(run_parity(
        grid, scene, options, records, threads,
    )?))
}

#[cfg(not(feature = "gpu"))]
pub(super) fn parity_outcome(
    _config: &Config,
    _grid: &blockscope_render::Grid,
    _scene: &Scene,
    _options: &RenderOptions,
    _records: &blockscope_render::RecordReport,
    _threads: u32,
) -> Result<Outcome<ParityValue>, String> {
    Ok(Outcome::NotApplicable("requires the gpu feature"))
}
