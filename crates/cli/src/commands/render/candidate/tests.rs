use super::*;
use crate::Cli;
use blockscope_scene::{BlockStateKey, PackedIndices, Region};
use clap::Parser;

fn args(extra: &[&str]) -> RenderArgs {
    let cli = Cli::try_parse_from(
        ["blockscope", "input.litematic", "--auto-policy", "cost"]
            .into_iter()
            .chain(extra.iter().copied()),
    )
    .unwrap();
    cli.image
}

fn slab(size: u64) -> Features {
    Features {
        regions: 1,
        span: [2050, 2, 2562],
        non_air: 5_248_197,
        used_non_air_states: 50,
        entities: 0,
        block_entities: 0,
        internal_samples: size * size,
        threads: 4,
    }
}

#[test]
fn recommendation_matches_the_executed_backend() {
    let features = slab(768);
    let decision = Decision {
        features,
        pixel_budget_bytes: None,
        full_pixel_bytes: 28 * 768 * 768,
        band_rows: None,
        decision_us: 0.0,
    };
    for backend in [RenderBackend::Cpu, RenderBackend::Gpu] {
        let record = decision.record(backend, true);
        assert_eq!(record["executed"], backend.as_str());
        assert_eq!(record["recommendation"], backend.as_str());
    }
}

#[test]
fn a_fitting_cpu_fallback_preserves_gpu_arbitration() {
    let region = Region {
        name: "test".into(),
        origin: [0; 3],
        size: [1; 3],
        data_version: 3700,
        palette: vec![BlockStateKey::simple("minecraft:stone")],
        states: PackedIndices::from_values(2, &[0]).unwrap(),
        entities: vec![],
        block_entities: vec![],
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    let scene = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    let mut o = RenderOptions {
        width: 128,
        height: 128,
        supersample: 1,
        ..Default::default()
    };
    let config = args(&["--pixel-budget-mib", "1"]);
    let decision = select(&config, &scene, &mut o).unwrap().unwrap();
    assert!(decision.band_rows.is_none());
    let normal = if cfg!(feature = "gpu") {
        RenderBackend::Auto
    } else {
        RenderBackend::Cpu
    };
    assert_eq!(o.backend, normal);
    o = RenderOptions {
        width: 512,
        height: 512,
        supersample: 2,
        ..Default::default()
    };
    let decision = select(&config, &scene, &mut o).unwrap().unwrap();
    assert_eq!(o.backend, RenderBackend::Cpu);
    assert_eq!(decision.band_rows, Some(17));
}
