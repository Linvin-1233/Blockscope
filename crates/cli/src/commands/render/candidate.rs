use super::RenderArgs;
use crate::CliError;
use blockscope_render::{RenderBackend, RenderOptions};
use blockscope_scene::{Scene, worker_count};
use clap::{Args, ValueEnum};
use serde::Serialize;
use std::num::NonZeroU32;
use std::time::Instant;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum AutoPolicy {
    Existing,
    Cost,
}

#[derive(Debug, Args)]
pub(super) struct SelectionArgs {
    /// Single-view PNG policy. Cost reports pixel budgets on stderr.
    #[arg(long, value_enum, default_value = "existing")]
    auto_policy: AutoPolicy,
    /// Limit CPU raster pixel buffers in MiB under the cost policy. Selects bands when needed.
    #[arg(long, value_name = "MIB")]
    pub(super) pixel_budget_mib: Option<NonZeroU32>,
}

pub(super) fn validate(args: &RenderArgs, terminal: bool, views: usize) -> Result<(), CliError> {
    if args.selection.auto_policy == AutoPolicy::Existing {
        if args.selection.pixel_budget_mib.is_some() {
            return Err(CliError::input(
                "INVALID_RENDER_OPTIONS: --pixel-budget-mib requires --auto-policy cost",
            ));
        }
    } else if args.backend != "auto"
        || args.band_rows.is_some()
        || terminal
        || args.no_file
        || views != 1
    {
        return Err(CliError::input(
            "INVALID_RENDER_OPTIONS: --auto-policy cost requires --backend auto, a single PNG file view and automatic band height",
        ));
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Features {
    regions: usize,
    span: [u64; 3],
    non_air: u64,
    used_non_air_states: usize,
    entities: u64,
    block_entities: u64,
    internal_samples: u64,
    threads: usize,
}

// RenderOptions::validate bounds dimensions and supersampling before this call.
fn band_height(
    o: &RenderOptions,
    full_bytes: u64,
    budget: Option<u64>,
) -> Result<Option<u32>, CliError> {
    let Some(bytes) = budget.filter(|&limit| full_bytes > limit) else {
        return Ok(None);
    };
    let row_bytes = u64::from(o.width) * (28 * u64::from(o.supersample).pow(2) + 4);
    let rows = bytes / row_bytes;
    if rows == 0 {
        return Err(CliError::input(format!(
            "OUTPUT_TOO_LARGE: pixel budget {bytes} bytes is below the conservative reservation for one CPU band row ({row_bytes} bytes)"
        )));
    }
    Ok(Some(rows.min(u64::from(o.height)) as u32))
}

pub(super) struct Decision {
    features: Features,
    pixel_budget_bytes: Option<u64>,
    full_pixel_bytes: u64,
    pub(super) band_rows: Option<u32>,
    decision_us: f64,
}

pub(super) fn select(
    args: &RenderArgs,
    scene: &Scene,
    o: &mut RenderOptions,
) -> Result<Option<Decision>, CliError> {
    if args.selection.auto_policy != AutoPolicy::Cost {
        return Ok(None);
    }
    let start = Instant::now();
    let samples = u64::from(o.internal_width()) * u64::from(o.internal_height());
    // 24 B of color/depth and 4 B of assembled RGBA per internal pixel. The
    // downsampled image is produced after the color/depth buffers are dropped.
    let full_pixel_bytes = 28 * samples;
    let pixel_budget_bytes = args
        .selection
        .pixel_budget_mib
        .map(|mib| u64::from(mib.get()) << 20);
    let band_rows = band_height(o, full_pixel_bytes, pixel_budget_bytes)?.or(args.band_rows);
    let stats = &scene.statistics;
    let features = Features {
        regions: scene.regions.len(),
        span: scene.bounds.size(),
        non_air: stats.non_air,
        used_non_air_states: stats.blocks.keys().filter(|state| !state.is_air()).count(),
        entities: stats.entities,
        block_entities: stats.block_entities,
        internal_samples: samples,
        threads: worker_count(o.threads, usize::MAX),
    };
    // Required bands are CPU-only. If a full CPU fallback fits, preserve GPU arbitration.
    // CPU-only builds can skip the legacy GPU policy's sampled mesh pass.
    if band_rows.is_some() || !cfg!(feature = "gpu") {
        o.backend = RenderBackend::Cpu;
    }
    Ok(Some(Decision {
        features,
        pixel_budget_bytes,
        full_pixel_bytes,
        band_rows,
        decision_us: start.elapsed().as_secs_f64() * 1e6,
    }))
}

impl Decision {
    pub(super) fn report(&self, backend: RenderBackend, stream_mesh: bool) {
        eprintln!("auto-decision {}", self.record(backend, stream_mesh));
    }

    fn record(&self, backend: RenderBackend, stream_mesh: bool) -> serde_json::Value {
        let executed = if self.band_rows.is_some() {
            "cpu-banded"
        } else {
            backend.as_str()
        };
        serde_json::json!({
            "schemaVersion": 3, "policy": "cost", "features": self.features,
            "executed": executed, "recommendation": executed,
            "fullPixelBytes": self.full_pixel_bytes, "pixelBudgetBytes": self.pixel_budget_bytes,
            "mesh": if stream_mesh { "streamed" } else { "full" },
            "bandRows": self.band_rows, "decisionUs": self.decision_us,
        })
    }
}
