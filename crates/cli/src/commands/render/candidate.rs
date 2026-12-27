use super::{RenderArgs, StreamMeshMode};
use crate::CliError;
use blockscope_material::TextureFilter;
use blockscope_render::{
    Background, LightingProfile, RenderBackend, RenderOptions, RenderPrecision,
};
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
    /// Single-view PNG selection policy. Cost reports CPU/DDA advice on stderr. DDA requires --backend dda.
    #[arg(long, value_enum, default_value = "existing")]
    auto_policy: AutoPolicy,
    /// Limit CPU raster pixel buffers in MiB under the cost policy. Selects bands when needed.
    #[arg(long, value_name = "MIB")]
    pixel_budget_mib: Option<NonZeroU32>,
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

impl Features {
    fn measured_slab_family(&self) -> bool {
        let [x, y, z] = self.span;
        if self.regions != 1 || y != 2 || !(1..=50).contains(&self.used_non_air_states) {
            return false;
        }
        // The two measured slabs share one footprint and about one block per column.
        // The 10% neighborhood is an advisory extrapolation around that reference.
        let near = |observed: u64, reference: u64| observed.abs_diff(reference) <= reference / 10;
        near(x.min(z), 2050) && near(x.max(z), 2562) && near(self.non_air, x * z)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DdaAdvice {
    reason: DdaReason,
    cpu_ms: Option<f64>,
    dda_ms: Option<f64>,
    predicted_saving_ms: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum DdaReason {
    RetainedEntities,
    RetainedBlockEntities,
    IgnoredBlockEntityNbt,
    ExplicitRenderOptions,
    UncalibratedAssets,
    PixelBudget,
    OutsideSceneProfile,
    OutsideRenderProfile,
    UncalibratedBuildOrHost,
    PredictedGain,
    BelowSwitchMargin,
}

impl DdaAdvice {
    fn abstain(reason: DdaReason) -> Self {
        Self {
            reason,
            cpu_ms: None,
            dda_ms: None,
            predicted_saving_ms: None,
        }
    }

    fn estimate(internal_samples: u64) -> Self {
        // Frozen end-to-end fits in ms per million internal samples, including preparation.
        let p = internal_samples as f64 / 1_000_000.;
        let cpu = 1446.8820812779677 + 21.251458847304676 * p;
        let dda = 980.0863086131773 + 296.3152271212227 * p;
        let reason = if dda <= 0.9 * cpu {
            DdaReason::PredictedGain
        } else {
            DdaReason::BelowSwitchMargin
        };
        Self {
            reason,
            cpu_ms: Some(cpu),
            dda_ms: Some(dda),
            predicted_saving_ms: Some(cpu - dda),
        }
    }
}

fn reference_host() -> bool {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        use std::arch::x86_64::__cpuid;
        if __cpuid(0x8000_0000).eax < 0x8000_0004 {
            return false;
        }
        // The processor brand is a 48-byte string in three extended CPUID leaves.
        let brand = [0x8000_0002, 0x8000_0003, 0x8000_0004].map(|leaf| {
            let regs = __cpuid(leaf);
            [regs.eax, regs.ebx, regs.ecx, regs.edx].map(u32::to_le_bytes)
        });
        String::from_utf8_lossy(brand.as_flattened().as_flattened()).contains("i5-13490F")
    }
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    {
        false
    }
}

fn advise(args: &RenderArgs, o: &RenderOptions, f: &Features, bands: bool) -> DdaAdvice {
    let reason = if f.entities != 0 {
        DdaReason::RetainedEntities
    } else if f.block_entities != 0 {
        DdaReason::RetainedBlockEntities
    } else if args.limits.ignore_block_entity_nbt {
        DdaReason::IgnoredBlockEntityNbt
    } else if o.precision != RenderPrecision::Exact
        || args.mesh.greedy_mesh
        || args.mesh.quantize_mesh
        || args.stream_mesh != StreamMeshMode::Auto
    {
        DdaReason::ExplicitRenderOptions
    } else if args.assets.assets.is_some()
        || args.assets.client_jar.is_some()
        || args.assets.resource_pack.is_some()
    {
        DdaReason::UncalibratedAssets
    } else if bands {
        DdaReason::PixelBudget
    } else if !f.measured_slab_family() {
        DdaReason::OutsideSceneProfile
    } else if o.supersample != 1
        || f.threads != 4
        || o.width != o.height
        || !(128..=2048).contains(&o.width)
        || o.yaw.rem_euclid(360.) != 45.
        || o.elevation != 30.
        || o.sphere_fit
        || o.background != Background::Transparent
        || o.lighting != LightingProfile::SimpleAoV1
        || o.texture_filter != TextureFilter::Nearest
    {
        DdaReason::OutsideRenderProfile
    } else if cfg!(debug_assertions) || cfg!(feature = "gpu") || !reference_host() {
        DdaReason::UncalibratedBuildOrHost
    } else {
        return DdaAdvice::estimate(f.internal_samples);
    };
    DdaAdvice::abstain(reason)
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
    dda: DdaAdvice,
    pixel_budget_bytes: Option<u64>,
    full_pixel_bytes: u64,
    pub(super) band_rows: Option<u32>,
    pub(super) full_mesh: bool,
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
    let band_rows = band_height(o, full_pixel_bytes, pixel_budget_bytes)?;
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
    let dda = advise(args, o, &features, band_rows.is_some());
    // Required bands are CPU-only. If a full CPU fallback fits, preserve GPU arbitration.
    // CPU-only builds can skip the legacy GPU policy's sampled mesh pass.
    if band_rows.is_some() || !cfg!(feature = "gpu") {
        o.backend = RenderBackend::Cpu;
    }
    let full_mesh = args.stream_mesh == StreamMeshMode::Off
        || blockscope_entity_mesh::requires_prepared_bounds(scene)
        || blockscope_entity_mesh::has_supplemental_geometry(scene, args.content.options());
    Ok(Some(Decision {
        features,
        dda,
        pixel_budget_bytes,
        full_pixel_bytes,
        band_rows,
        full_mesh,
        decision_us: start.elapsed().as_secs_f64() * 1e6,
    }))
}

impl Decision {
    pub(super) fn report(&self, backend: RenderBackend) {
        let executed = if self.band_rows.is_some() {
            "cpu-banded"
        } else {
            backend.as_str()
        };
        let recommendation =
            if self.dda.reason == DdaReason::PredictedGain && backend == RenderBackend::Cpu {
                "dda"
            } else {
                executed
            };
        eprintln!(
            "auto-decision {}",
            serde_json::json!({
                "policy": "cost", "model": "thin-slab-v1", "features": self.features,
                "executed": executed, "recommendation": recommendation, "dda": self.dda,
                "fullPixelBytes": self.full_pixel_bytes, "pixelBudgetBytes": self.pixel_budget_bytes,
                "mesh": if self.full_mesh { "full" } else { "streamed" },
                "bandRows": self.band_rows, "decisionUs": self.decision_us,
            })
        );
    }
}
