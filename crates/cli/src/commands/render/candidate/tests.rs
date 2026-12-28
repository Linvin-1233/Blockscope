use super::*;
use crate::{Cli, Command};
use blockscope_scene::{BlockStateKey, PackedIndices, Region};
use clap::Parser;

fn args(extra: &[&str]) -> RenderArgs {
    let cli = Cli::try_parse_from(
        [
            "blockscope",
            "render",
            "input.litematic",
            "--auto-policy",
            "cost",
        ]
        .into_iter()
        .chain(extra.iter().copied()),
    )
    .unwrap();
    let Some(Command::Render(args)) = cli.command else {
        unreachable!()
    };
    args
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
fn a_matching_slab_reports_reference_costs_without_recommending_a_local_switch() {
    let o = RenderOptions {
        width: 768,
        height: 768,
        supersample: 1,
        ..Default::default()
    };
    let features = slab(768);
    let dda = advise(&args(&[]), &o, &features, false);
    let decision = Decision {
        features,
        dda,
        pixel_budget_bytes: None,
        full_pixel_bytes: 28 * 768 * 768,
        band_rows: None,
        full_mesh: false,
        decision_us: 0.0,
    };
    for backend in [RenderBackend::Cpu, RenderBackend::Gpu] {
        let record = decision.record(backend);
        assert_eq!(record["executed"], backend.as_str());
        assert_eq!(record["recommendation"], backend.as_str());
        let advice = &record["dda"];
        assert_eq!(advice["reason"], "reference-only");
        assert_eq!(advice["reference"]["recommendation"], "dda");
        assert!(advice["reference"]["predictedSavingMs"].as_f64().unwrap() > 300.);
        for field in ["cpuMs", "ddaMs", "predictedSavingMs"] {
            assert!(advice.get(field).is_none());
        }
    }
}

#[test]
fn frozen_costs_and_ten_percent_margin_match_the_holdouts() {
    for (size, expected) in [
        (128, true),
        (768, true),
        (1024, true),
        (1280, false),
        (1408, false),
        (1536, false),
        (1792, false),
        (2048, false),
    ] {
        let fit = ReferenceEstimate::estimate(slab(size).internal_samples);
        assert_eq!(fit.recommendation == "dda", expected, "{size}");
    }
    let at_one_megasample = ReferenceEstimate::estimate(1_000_000);
    assert!((at_one_megasample.cpu_ms - 1468.134).abs() < 0.001);
    assert!((at_one_megasample.dda_ms - 1276.402).abs() < 0.001);
}

#[test]
fn only_measurements_near_the_reference_receive_estimates() {
    let mut f = slab(768);
    assert!(f.measured_slab_family());
    f.used_non_air_states = 1;
    assert!(f.measured_slab_family());
    f.span.swap(0, 2);
    assert!(f.measured_slab_family());
    f.regions = 2;
    assert!(!f.measured_slab_family());
    f.regions = 1;
    f.span = [211; 3];
    assert!(!f.measured_slab_family());
    f.span = [2050, 2, 2562];
    f.non_air = 1;
    assert!(!f.measured_slab_family());

    let o = RenderOptions {
        width: 768,
        height: 768,
        supersample: 1,
        ..Default::default()
    };
    for (flags, expected) in [
        (&["--assets", "pack"][..], DdaReason::UncalibratedAssets),
        (&["--stream-mesh", "on"], DdaReason::ExplicitRenderOptions),
        (&["--greedy-mesh"], DdaReason::ExplicitRenderOptions),
        (
            &["--ignore-block-entity-nbt"],
            DdaReason::IgnoredBlockEntityNbt,
        ),
    ] {
        let advice = advise(&args(flags), &o, &slab(768), false);
        assert_eq!(advice.reason, expected);
        assert!(advice.reference.is_none());
    }
    let config = args(&[]);
    let f = slab(768);
    assert_eq!(advise(&config, &o, &f, true).reason, DdaReason::PixelBudget);
    for altered in [
        RenderOptions {
            yaw: 90.,
            ..o.clone()
        },
        RenderOptions {
            supersample: 2,
            ..o.clone()
        },
        RenderOptions {
            height: 256,
            ..o.clone()
        },
        RenderOptions {
            sphere_fit: true,
            ..o.clone()
        },
    ] {
        assert_eq!(
            advise(&config, &altered, &f, false).reason,
            DdaReason::OutsideRenderProfile
        );
    }
    let mut f = slab(768);
    f.entities = 1;
    assert_eq!(
        advise(&config, &o, &f, false).reason,
        DdaReason::RetainedEntities
    );
    f.entities = 0;
    f.block_entities = 1;
    assert_eq!(
        advise(&config, &o, &f, false).reason,
        DdaReason::RetainedBlockEntities
    );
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
