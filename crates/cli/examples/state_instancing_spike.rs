//! Spike: estimate a block-state-instanced GPU representation against the
//! current per-face compact arena.
//!
//! Superseded by `frame_session_bench`, which measures both layouts. The
//! spike's prediction was wrong in two ways that the bench corrected: it
//! charged one record per block, but WebGPU needs one per visible quad; and
//! it assumed every state can be instanced, but textured catalogs leave most
//! states on the arena because their models have quads off the 1/16 grid.
//! See `docs/performance-interactive.md`. Kept as the record of the
//! reasoning that led to the layout.
//!
//! The current arena stores one 32-byte record per exposed quad. Minecraft
//! instead stores one baked geometry per block *state* and one small record
//! per block *instance*. This spike measures both on a real litematic:
//!
//! - `arena`   = quads x 32 bytes (what the interactive session uploads today)
//! - `shared`  = sum over distinct states of (quads per state x 32 bytes)
//! - `per_block` = non-air blocks x bytes per instance record
//! - `mc-style` = shared + per_block
//!
//! Quads per state are measured by meshing a one-block scene of that state in
//! isolation. That equals the in-scene count for partial blocks (walls,
//! stairs, fences) which occlude no neighbours. Full cubes occlude neighbours,
//! so for them the isolated count is an upper bound: a real implementation
//! would still cull hidden faces per instance, which needs a per-face
//! visibility mask in the instance record. The spike reports both the raw
//! upper bound and the mesh's actual quads-per-block ratio so the gap is
//! visible.
//!
//! ```text
//! cargo run --release -p blockscope-cli --example state_instancing_spike -- \
//!   fixtures/private/000001.litematic [--record-bytes 16]
//! ```

use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
use blockscope_mesh::{ColorBlockCatalog, MeshLimits, build_mesh};
use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
use std::collections::{BTreeMap, BTreeSet};

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or_else(|| {
        "usage: state_instancing_spike <file.litematic> [--record-bytes N]".to_string()
    })?;
    let mut record_bytes = 16u64;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--record-bytes" => {
                record_bytes = args
                    .next()
                    .ok_or_else(|| "--record-bytes needs a value".to_string())?
                    .parse()
                    .map_err(|error| format!("--record-bytes: {error}"))?;
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }

    let input = std::fs::read(&path).map_err(|error| format!("{path}: {error}"))?;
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
    let scene = file.into_scene().map_err(|error| error.to_string())?;

    // Count every distinct state by instance.
    let mut counts: BTreeMap<BlockStateKey, u64> = BTreeMap::new();
    for region in &scene.regions {
        for index in region.states.iter() {
            let state = &region.palette[index as usize];
            if state.name != "minecraft:air" {
                *counts.entry(state.clone()).or_default() += 1;
            }
        }
    }
    let blocks: u64 = counts.values().copied().sum();
    let distinct = counts.len() as u64;
    println!("scene blocks={blocks} distinct_states={distinct} record_bytes={record_bytes}");

    // Measure the current arena on the real mesh.
    let mesh_limits = MeshLimits {
        max_pages: usize::MAX,
        max_quads: usize::MAX,
        max_vertices: usize::MAX,
    };
    let catalog = ColorBlockCatalog::new().map_err(|error| error.to_string())?;
    let states = scene
        .regions
        .iter()
        .flat_map(|region| region.palette.iter().cloned());
    let snapshot = catalog.snapshot(states);
    let full_started = std::time::Instant::now();
    let mesh = blockscope_mesh::build_mesh_parallel(&scene, &snapshot, &mesh_limits, 12)
        .map_err(|error| error.to_string())?;
    let full_ms = full_started.elapsed().as_secs_f64() * 1000.0;
    let arena_quads = mesh.statistics.opaque_quads + mesh.statistics.cutout_quads;
    let arena_bytes = arena_quads * 32;

    // Measure quads per state in isolation.
    let isolated_started = std::time::Instant::now();
    let mut quads_per_state: BTreeMap<BlockStateKey, u64> = BTreeMap::new();
    for state in counts.keys() {
        let one = one_block_scene(state.clone());
        let snapshot = catalog.snapshot([state.clone()]);
        let Ok(mesh) = build_mesh(&one, &snapshot, &mesh_limits) else {
            continue;
        };
        quads_per_state.insert(
            state.clone(),
            mesh.statistics.opaque_quads + mesh.statistics.cutout_quads,
        );
    }
    let isolated_ms = isolated_started.elapsed().as_secs_f64() * 1000.0;

    // Shared geometry: one copy of each state's quads. Per-instance: one
    // record per block. The per-instance count also reports how many block
    // instances would need a face-visibility mask (states with >= 1 quad).
    let shared_quads: u64 = quads_per_state.values().copied().sum();
    let shared_bytes = shared_quads * 32;
    let per_block_bytes = blocks * record_bytes;
    let mc_style_bytes = shared_bytes + per_block_bytes;

    // What fraction of arena quads is "identical geometry repeated"? That is
    // the upper bound on saving from sharing, before any per-instance culling.
    let repeated = arena_quads.saturating_sub(shared_quads);

    let mb = |bytes: u64| bytes as f64 / (1024.0 * 1024.0);
    println!(
        "arena   quads={arena_quads} bytes={:.1}MB  (mesh_ms={full_ms:.0}, quads_per_block={:.2})",
        mb(arena_bytes),
        arena_quads as f64 / blocks as f64,
    );
    println!(
        "shared  states={distinct} quads={shared_quads} bytes={:.1}MB  (isolated_mesh_ms={isolated_ms:.0}, quads_per_state={:.2})",
        mb(shared_bytes),
        shared_quads as f64 / distinct as f64,
    );
    println!(
        "per_block blocks={blocks} x {record_bytes}B = {:.1}MB",
        mb(per_block_bytes)
    );
    println!(
        "mc-style shared + per_block = {:.1}MB  ratio_vs_arena={:.2}x  saving={:.1}%",
        mb(mc_style_bytes),
        arena_bytes as f64 / mc_style_bytes as f64,
        100.0 * (1.0 - mc_style_bytes as f64 / arena_bytes as f64),
    );
    println!(
        "repeated geometry: {repeated} of {arena_quads} arena quads ({:.1}%) are copies of a state's isolated quads",
        100.0 * repeated as f64 / arena_quads as f64,
    );

    // Break-even: at what quads-per-block does sharing stop paying off? If
    // the average state has Q quads and there are B blocks over S states,
    // arena = B * q_pb * 32, mc-style = S * Q * 32 + B * record_bytes.
    // Sharing wins when B * (q_pb*32 - record_bytes) > S * Q * 32.
    let avg_state_quads = shared_quads as f64 / distinct as f64;
    let per_block_arena = arena_bytes as f64 / blocks as f64;
    let net_per_block = per_block_arena - record_bytes as f64;
    if net_per_block > 0.0 {
        let break_even_blocks = (distinct as f64 * avg_state_quads * 32.0) / net_per_block;
        println!(
            "break-even: sharing pays off above ~{break_even_blocks:.0} blocks for this state mix (fixed cost {:.1}MB shared)",
            mb(shared_bytes)
        );
    } else {
        println!(
            "break-even: per-block arena cost ({per_block_arena:.0}B) is already below the record size ({record_bytes}B); sharing cannot win"
        );
    }
    Ok(())
}

/// A one-block scene holding a single instance of `state`.
fn one_block_scene(state: BlockStateKey) -> Scene {
    let region = Region {
        name: "one".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: 3700,
        palette: vec![state],
        states: PackedIndices::from_values(PackedIndices::bits_for_palette(1), &[0])
            .expect("one index fits"),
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
    .expect("one-block scene is valid")
}

#[allow(dead_code)]
fn distinct_state_names(counts: &BTreeMap<BlockStateKey, u64>) -> BTreeSet<String> {
    counts.keys().map(|state| state.name.clone()).collect()
}
