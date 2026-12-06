//! State-instanced layout parity across more than one region key.
//!
//! Every other state-layout test uses a single 2x2x2 region, so the per-region
//! side tables are never concatenated and a region-local side offset is
//! indistinguishable from a rebased one. These scenes put two regions in
//! different region keys with different side tables.
#![cfg(feature = "gpu")]

mod support;

use blockscope_mesh::{ColorBlockCatalog, MeshBuildOptions, MeshLimits, build_mesh_with_options};
use blockscope_render::{GpuFrameSession, RenderBackend, RenderErrorCode, RenderOptions};
use blockscope_scene::Scene;
use support::*;

fn options() -> RenderOptions {
    RenderOptions {
        width: 512,
        height: 512,
        supersample: 1,
        threads: 1,
        backend: RenderBackend::Gpu,
        sphere_fit: true,
        ..Default::default()
    }
}

fn structured_mesh(scene: &Scene) -> blockscope_mesh::Mesh {
    build_mesh_with_options(
        scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
        MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
    )
    .unwrap()
}

/// Render one frame through the flat arena session and through the forced
/// state layout, and return both images plus the layout the state session
/// actually used.
fn render_both(
    scene: &Scene,
    options: &RenderOptions,
) -> Option<(
    blockscope_render::RenderOutput,
    blockscope_render::RenderOutput,
    String,
)> {
    let mesh = structured_mesh(scene);
    let mut flat = match GpuFrameSession::new(scene, &mesh, options, None) {
        Ok(session) => session,
        Err(error) if error.code == RenderErrorCode::BackendUnavailable => {
            eprintln!("skipping GPU state layout test: {error}");
            return None;
        }
        Err(error) => panic!("flat session failed: {error}"),
    };
    let expected = flat.render_frame(options).unwrap();

    let mut state = GpuFrameSession::new_interactive_state(scene, &mesh, options, None)
        .expect("state layout session opens");
    let statistics = state.render_frame_no_readback(options).unwrap();
    let actual = state.readback_frame().unwrap();
    Some((expected, actual, statistics.resident_layout))
}

fn differing_pixels(
    expected: &blockscope_render::RenderOutput,
    actual: &blockscope_render::RenderOutput,
) -> usize {
    expected
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(actual.rgba.as_chunks::<4>().0)
        .filter(|(left, right)| left != right)
        .count()
}

#[test]
fn gpu_state_layout_matches_the_flat_path_across_two_region_keys() {
    // Region key y=0 holds one isolated stone block, so every face is visible
    // and ambient occlusion is uniform. Region key y=1 holds two adjacent
    // blocks, so the shared face is culled and the corners at the shared edge
    // are occluded. The two side tables therefore differ in both the
    // visibility mask and the AO bytes.
    let scene = scene(vec![
        region(
            "lower",
            [0, 0, 0],
            [1, 1, 1],
            &["minecraft:air", "minecraft:stone"],
            &[1],
        ),
        region(
            "upper",
            [0, 64, 0],
            [2, 1, 1],
            &["minecraft:air", "minecraft:stone"],
            &[1, 1],
        ),
    ]);
    let options = options();

    let Some((expected, actual, layout)) = render_both(&scene, &options) else {
        return;
    };
    assert_eq!(layout, "state", "the session must use the state layout");

    let differing = differing_pixels(&expected, &actual);
    assert_eq!(
        actual.rgba, expected.rgba,
        "the state layout must match the flat path in every region ({differing} pixels differ)"
    );
}

#[test]
fn gpu_state_layout_matches_the_flat_path_when_region_side_tables_differ_in_length() {
    // The upper region has three blocks in a row, so its side table is longer
    // than the lower region's and the rebased offsets must land on different
    // bytes even though both regions hold the same state.
    let scene = scene(vec![
        region(
            "lower",
            [0, 0, 0],
            [1, 1, 1],
            &["minecraft:air", "minecraft:stone"],
            &[1],
        ),
        region(
            "upper",
            [0, 64, 0],
            [3, 1, 1],
            &["minecraft:air", "minecraft:stone"],
            &[1, 1, 1],
        ),
    ]);
    let options = options();

    let Some((expected, actual, layout)) = render_both(&scene, &options) else {
        return;
    };
    assert_eq!(layout, "state", "the session must use the state layout");

    let differing = differing_pixels(&expected, &actual);
    assert_eq!(
        actual.rgba, expected.rgba,
        "the state layout must match the flat path in every region ({differing} pixels differ)"
    );
}
