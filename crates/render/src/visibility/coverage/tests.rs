use super::*;
use crate::RenderOptions;
use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
use std::collections::BTreeMap;

fn state(name: &str) -> BlockStateKey {
    BlockStateKey::new(name, BTreeMap::new())
}

fn scene_of(size: [u32; 3], palette: &[&str], values: &[u32]) -> Scene {
    let palette: Vec<BlockStateKey> = palette.iter().map(|name| state(name)).collect();
    let bits = PackedIndices::bits_for_palette(palette.len());
    let states = PackedIndices::from_values(bits, values).expect("indices fit the palette");
    let region = Region {
        name: "test".to_string(),
        origin: [0, 0, 0],
        size,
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
    .expect("test scene is valid")
}

fn camera(scene: &Scene, yaw: f32, elevation: f32, zoom: Option<f64>) -> Camera {
    let options = RenderOptions {
        width: 256,
        height: 256,
        yaw,
        elevation,
        supersample: 1,
        camera_zoom: zoom,
        ..Default::default()
    };
    Camera::new(&scene.bounds, &options).expect("camera builds")
}

fn solid_cube(size: u32) -> Scene {
    let volume = (size * size * size) as usize;
    scene_of(
        [size, size, size],
        &["minecraft:stone"],
        &vec![0u32; volume],
    )
}

fn air_cube(size: u32) -> Scene {
    let volume = (size * size * size) as usize;
    scene_of([size, size, size], &["minecraft:air"], &vec![0u32; volume])
}

fn visible_blocks(grid: &Grid, coverage: &Coverage, width: f64, height: f64) -> Vec<[i64; 3]> {
    grid.iter()
        .map(|(position, _)| position)
        .filter(|position| coverage.visible(*position, width, height))
        .collect()
}

#[test]
fn a_ray_reports_the_interval_it_spends_inside_a_unit_box() {
    let min = [0.0, 0.0, 0.0];
    let max = [1.0, 1.0, 1.0];

    let through = ray_box_interval([0.5, 0.5, 10.0], [0.0, 0.0, -1.0], min, max)
        .expect("a ray down the middle hits");
    assert!((through.0 - 9.0).abs() < 1e-12);
    assert!((through.1 - 10.0).abs() < 1e-12);

    assert!(
        ray_box_interval([2.0, 0.5, 10.0], [0.0, 0.0, -1.0], min, max).is_none(),
        "a ray parallel to the box and outside it misses"
    );

    let grazing = ray_box_interval([-5.0, 1.0, 0.5], [1.0, 0.0, 0.0], min, max)
        .expect("touching a face counts as a hit");
    assert!((grazing.0 - 5.0).abs() < 1e-12);
    assert!((grazing.1 - 6.0).abs() < 1e-12);

    assert!(
        ray_box_interval([-5.0, 1.5, 0.5], [1.0, 0.0, 0.0], min, max).is_none(),
        "a ray above the box misses"
    );
}

#[test]
fn every_block_of_an_air_scene_is_visible() {
    let scene = air_cube(4);
    let grid = Grid::new(&scene).expect("grid builds");
    let camera = camera(&scene, 45.0, 30.0, None);
    let coverage =
        Coverage::new(&grid, &camera, CoverageOptions::default()).expect("coverage builds");
    assert_eq!(visible_blocks(&grid, &coverage, 256.0, 256.0).len(), 64);
}

#[test]
fn a_solid_cube_shows_two_layers_from_an_axis_aligned_camera() {
    // Looking along -z, the nearest layer is z = 5. The layer behind it
    // shares a face with the occluder layer, so the conservative test's
    // strict margin keeps it; every deeper layer is hidden.
    let scene = solid_cube(6);
    let grid = Grid::new(&scene).expect("grid builds");
    let camera = camera(&scene, 0.0, 0.0, None);
    let coverage =
        Coverage::new(&grid, &camera, CoverageOptions::default()).expect("coverage builds");

    let visible = visible_blocks(&grid, &coverage, 256.0, 256.0);
    assert_eq!(visible.len(), 72, "two 6x6 layers");
    assert!(visible.iter().all(|block| block[2] >= 4));
    assert_eq!(
        visible.iter().filter(|block| block[2] == 5).count(),
        36,
        "the nearest layer is fully visible"
    );
}

#[test]
fn a_block_outside_the_viewport_is_never_visible() {
    let scene = solid_cube(6);
    let grid = Grid::new(&scene).expect("grid builds");
    let camera = camera(&scene, 0.0, 0.0, Some(8.0));
    let coverage =
        Coverage::new(&grid, &camera, CoverageOptions::default()).expect("coverage builds");

    let outside: Vec<[i64; 3]> = grid
        .iter()
        .map(|(position, _)| position)
        .filter(|position| !coverage.in_frustum(*position, 256.0, 256.0))
        .collect();
    assert!(!outside.is_empty(), "an 8x zoom must crop the scene");
    for block in &outside {
        assert!(!coverage.visible(*block, 256.0, 256.0));
    }
}

/// Spacing sensitivity, recorded rather than asserted.
///
/// The visible count is **not** monotone in spacing, so no monotonicity
/// invariant exists for this design and none is asserted. A coarser lattice
/// needs more sub-samples covered per cell, which makes each cell harder to
/// block, while it also needs fewer cells satisfied, which makes a block
/// easier to hide. The two effects pull opposite ways.
#[test]
fn spacing_sensitivity_is_recorded_not_monotone() {
    let scene = random_scene(6, 50, 0xDEAD_BEEF_CAFE_F00D);
    let grid = Grid::new(&scene).expect("grid builds");
    let occluders: Vec<[i64; 3]> = grid
        .iter()
        .filter(|(_, cell)| cell.flags & FLAG_OPAQUE != 0)
        .map(|(position, _)| position)
        .collect();
    let camera = camera(&scene, 45.0, 30.0, None);
    let total = grid.cell_count();

    for options in [
        CoverageOptions {
            sample_spacing: 2.0,
            sub_samples: 2,
            ..CoverageOptions::VALIDATED
        },
        CoverageOptions {
            sample_spacing: 2.0,
            sub_samples: 4,
            ..CoverageOptions::VALIDATED
        },
        CoverageOptions {
            sample_spacing: 1.0,
            sub_samples: 2,
            ..CoverageOptions::VALIDATED
        },
        CoverageOptions {
            sample_spacing: 1.0,
            sub_samples: 4,
            ..CoverageOptions::VALIDATED
        },
        CoverageOptions {
            sample_spacing: 0.5,
            sub_samples: 2,
            ..CoverageOptions::VALIDATED
        },
        CoverageOptions::VALIDATED,
        CoverageOptions::EXPERIMENTAL_FINE,
    ] {
        let coverage = Coverage::new(&grid, &camera, options).expect("coverage builds");
        let visible = grid
            .iter()
            .filter(|(position, _)| coverage.visible(*position, 256.0, 256.0))
            .count();
        let hidden = grid
            .iter()
            .filter(|(position, _)| coverage.hidden(*position))
            .count();
        let (false_culls, oracle_visible) = false_culls(&grid, &occluders, &camera, options);
        let rate = if oracle_visible == 0 {
            0.0
        } else {
            false_culls as f64 / oracle_visible as f64
        };
        println!(
            "spacing {} sub-samples {}: visible {visible} hidden {hidden} \
                 oracle-visible {oracle_visible} false culls {false_culls} rate {rate:.4}",
            options.sample_spacing, options.sub_samples
        );
        // The invariant that does hold: a block is never both visible and
        // hidden, so the two counts cannot exceed the grid.
        assert!(
            visible + hidden <= total,
            "spacing {}: {visible} + {hidden} exceeds {total}",
            options.sample_spacing
        );
    }
}

/// Deterministic xorshift, so the random fields are reproducible without a
/// dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

fn random_box(size: [u32; 3], density: u64, seed: u64) -> Scene {
    let volume = (size[0] * size[1] * size[2]) as usize;
    let mut rng = Rng(seed);
    let values: Vec<u32> = (0..volume)
        .map(|_| if rng.below(100) < density { 0 } else { 1 })
        .collect();
    scene_of(size, &["minecraft:stone", "minecraft:air"], &values)
}

fn random_scene(size: u32, density: u64, seed: u64) -> Scene {
    random_box([size, size, size], density, seed)
}

/// The oracle: a block is visible when a thin ray from the camera reaches
/// any of its 6x6x6 sample points without entering an occluder other than
/// the block's own cell. It can miss a path thinner than its sample
/// spacing, so it can under-report visibility but never over-report it.
fn oracle_visible(occluders: &[[i64; 3]], forward: [f64; 3], block: [i64; 3]) -> bool {
    let toward_camera = scale(forward, -1.0);
    for sx in 0..6 {
        for sy in 0..6 {
            for sz in 0..6 {
                let point = [
                    block[0] as f64 + (f64::from(sx) + 0.5) / 6.0,
                    block[1] as f64 + (f64::from(sy) + 0.5) / 6.0,
                    block[2] as f64 + (f64::from(sz) + 0.5) / 6.0,
                ];
                let blocked = occluders.iter().any(|occluder| {
                    if *occluder == block {
                        return false;
                    }
                    let min = [occluder[0] as f64, occluder[1] as f64, occluder[2] as f64];
                    let max = [min[0] + 1.0, min[1] + 1.0, min[2] + 1.0];
                    ray_box_interval(point, toward_camera, min, max)
                        .is_some_and(|(_, exit)| exit > 1e-9)
                });
                if !blocked {
                    return true;
                }
            }
        }
    }
    false
}

/// False culls against the oracle for one camera and one resolution:
/// `(blocks hidden that the oracle proves visible, oracle-visible blocks)`.
fn false_culls(
    grid: &Grid,
    occluders: &[[i64; 3]],
    camera: &Camera,
    options: CoverageOptions,
) -> (usize, usize) {
    let forward = camera.forward();
    let oracle: Vec<[i64; 3]> = grid
        .iter()
        .map(|(position, _)| position)
        .filter(|position| oracle_visible(occluders, forward, *position))
        .collect();
    let coverage = Coverage::new(grid, camera, options).expect("coverage builds");
    let wrong = oracle
        .iter()
        .filter(|position| coverage.hidden(**position))
        .count();
    (wrong, oracle.len())
}

/// The claim this test makes is narrow on purpose: **at the validated
/// default resolution, on the current oracle test set, the buffer hides
/// nothing the oracle proves visible.** That is a measurement, not a proof
/// that the algorithm is conservative; a 6x6x6 sample lattice can itself
/// miss a path thinner than its spacing, and no resolution is asserted
/// beyond the validated one.
#[test]
fn the_validated_default_hides_nothing_the_oracle_proves_visible() {
    let mut wrong: Vec<String> = Vec::new();
    for (yaw, elevation) in [(45.0f32, 30.0f32), (0.0, 0.0), (120.0, 55.0)] {
        for (seed, density) in [
            (0x9E37_79B9_7F4A_7C15, 30),
            (0xDEAD_BEEF_CAFE_F00D, 50),
            (7, 70),
        ] {
            let scene = random_scene(6, density, seed);
            let grid = Grid::new(&scene).expect("grid builds");
            let occluders: Vec<[i64; 3]> = grid
                .iter()
                .filter(|(_, cell)| cell.flags & FLAG_OPAQUE != 0)
                .map(|(position, _)| position)
                .collect();
            let camera = camera(&scene, yaw, elevation, None);
            let (hidden, visible) =
                false_culls(&grid, &occluders, &camera, CoverageOptions::VALIDATED);
            if hidden > 0 {
                wrong.push(format!(
                    "yaw {yaw} elevation {elevation} seed {seed:#x} density {density}: \
                         {hidden} of {visible} oracle-visible blocks hidden"
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "the validated default hid blocks the oracle proves visible:\n{}",
        wrong.join("\n")
    );
}

/// The `f32` path may keep more geometry than the `f64` reference, but it
/// must never hide a block the reference keeps. Overall agreement is
/// reported, not asserted: a high agreement rate says nothing about whether
/// the disagreements are in the dangerous direction.
#[test]
fn the_f32_path_never_hides_a_block_the_f64_reference_keeps() {
    let mut wrong: Vec<String> = Vec::new();
    for (size, seed, density) in [
        ([6u32, 6, 6], 0x9E37_79B9_7F4A_7C15u64, 50u64),
        ([6, 6, 6], 0xDEAD_BEEF_CAFE_F00D, 50),
        // A long box, so the depth span passes 1000 and the scaled EPS
        // branch is exercised rather than the constant floor.
        ([4, 4, 1200], 7, 50),
    ] {
        for (yaw, elevation) in [(45.0f32, 30.0f32), (0.0, 0.0)] {
            let scene = random_box(size, density, seed);
            let grid = Grid::new(&scene).expect("grid builds");
            let camera = camera(&scene, yaw, elevation, None);
            let narrow =
                Coverage::new(&grid, &camera, CoverageOptions::VALIDATED).expect("coverage builds");
            let wide = Coverage::new(
                &grid,
                &camera,
                CoverageOptions {
                    depth_precision: DepthPrecision::F64,
                    ..CoverageOptions::VALIDATED
                },
            )
            .expect("coverage builds");

            let (mut agree, mut total, mut band) = (0usize, 0usize, 0usize);
            for (position, _) in grid.iter() {
                total += 1;
                let hidden_narrow = narrow.hidden(position);
                let hidden_wide = wide.hidden(position);
                if hidden_narrow == hidden_wide {
                    agree += 1;
                }
                if hidden_wide && !hidden_narrow {
                    wrong.push(format!(
                        "size {size:?} yaw {yaw} elevation {elevation} seed {seed:#x}: \
                             f32 hid {position:?} that f64 keeps"
                    ));
                }
                // Blocks whose footprint has a cell within EPS of the
                // decision threshold are the ones precision can flip.
                let extent = wide.extent(position);
                let (cu0, cu1, cv0, cv1) = wide.footprint(&extent);
                let threshold = extent.near - wide.eps;
                let near_threshold = (cv0..=cv1).any(|cv| {
                    (cu0..=cu1).any(|cu| {
                        (wide.first_block[cv * wide.cells_u + cu] - threshold).abs() <= wide.eps
                    })
                });
                if near_threshold {
                    band += 1;
                }
            }
            println!(
                "size {size:?} yaw {yaw} elevation {elevation}: \
                     agreement {agree}/{total} band {band} eps {:.6}",
                wide.eps
            );
        }
    }
    assert!(
        wrong.is_empty(),
        "the f32 path hid blocks the f64 reference keeps:\n{}",
        wrong.join("\n")
    );
}

/// A coarse lattice is a **known error**, not a guarantee. This pins one
/// case so the limitation stays visible: if a later change makes the coarse
/// lattice safe, this test fails and the fixture has to be updated
/// deliberately, rather than the limitation disappearing silently.
#[test]
fn a_coarse_lattice_is_a_known_error_and_is_pinned() {
    let scene = random_scene(6, 50, 0xDEAD_BEEF_CAFE_F00D);
    let grid = Grid::new(&scene).expect("grid builds");
    let occluders: Vec<[i64; 3]> = grid
        .iter()
        .filter(|(_, cell)| cell.flags & FLAG_OPAQUE != 0)
        .map(|(position, _)| position)
        .collect();
    let camera = camera(&scene, 0.0, 0.0, None);
    let coarse = CoverageOptions {
        sample_spacing: 2.0,
        sub_samples: 2,
        ..CoverageOptions::VALIDATED
    };
    let (hidden, visible) = false_culls(&grid, &occluders, &camera, coarse);
    assert!(
        hidden > 0,
        "the pinned coarse-lattice false cull is gone ({hidden} of {visible}). \
             If the coarse lattice is now safe, update this fixture deliberately \
             and re-measure the validated default."
    );
}
