use super::*;
#[cfg(feature = "gpu")]
use crate::RenderOptions;
use crate::visibility::grid::Grid;
use blockscope_mesh::{
    ColorBlockCatalog, MeshBuildOptions, MeshLimits, MeshPage, Quad, RenderLayer, Vertex,
    build_mesh_streaming_with_options,
};
use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
use std::collections::BTreeMap;

fn state(name: &str) -> BlockStateKey {
    BlockStateKey::new(name, BTreeMap::new())
}

fn region_of(size: [u32; 3], palette: &[&str], values: &[u32]) -> Region {
    let palette: Vec<BlockStateKey> = palette.iter().map(|name| state(name)).collect();
    let bits = PackedIndices::bits_for_palette(palette.len());
    let states = PackedIndices::from_values(bits, values).expect("indices fit the palette");
    Region {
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
    }
}

fn scene_from(regions: Vec<Region>) -> Scene {
    Scene::new(
        SceneMetadata {
            litematic_version: 7,
            minecraft_data_version: 3700,
            ..Default::default()
        },
        regions,
        Vec::new(),
    )
    .expect("test scene is valid")
}

/// Full cubes, partial models, cutout, translucent, and a fluid, so every
/// layer and both record classes are exercised.
fn mixed_scene() -> Scene {
    let names = [
        "minecraft:stone",
        "minecraft:oak_stairs",
        "minecraft:oak_slab",
        "minecraft:oak_fence",
        "minecraft:glass",
        "minecraft:oak_leaves",
        "minecraft:water",
        "minecraft:dandelion",
        "minecraft:air",
    ];
    let values: Vec<u32> = (0..27).map(|index| (index % names.len()) as u32).collect();
    scene_from(vec![region_of([3, 3, 3], &names, &values)])
}

fn one_block_scene(name: &str) -> Scene {
    scene_from(vec![region_of([1, 1, 1], &[name], &[0])])
}

#[test]
fn a_cell_is_twenty_four_bytes() {
    // The documented memory budget is derived from `size_of`, never from
    // field sizes: the fields add to 23 bytes and the `u64` alignment
    // makes the struct 24. A future field must not change this silently.
    assert_eq!(std::mem::size_of::<Cell>(), 24);
}

#[test]
fn attributed_quads_match_the_mesh_statistics_per_layer() {
    let scene = mixed_scene();
    let mut grid = Grid::new(&scene).expect("grid builds");
    let statistics = attribute(&mut grid, &scene, 1).expect("attribution runs");

    // A vacuous pass would prove nothing, so the mesh has to produce quads
    // in more than one layer.
    assert!(statistics.quads > 0, "the mixed scene meshed no quads");
    assert!(statistics.opaque_quads > 0, "no opaque quads");
    assert!(
        statistics.cutout_quads > 0 || statistics.translucent_quads > 0,
        "no cutout or translucent quads"
    );

    let (mut opaque, mut cutout, mut translucent) = (0u64, 0u64, 0u64);
    let mut face_total = 0u64;
    for (_, cell) in grid.iter() {
        opaque += u64::from(cell.layer_quads(RenderLayer::Opaque));
        cutout += u64::from(cell.layer_quads(RenderLayer::Cutout));
        translucent += u64::from(cell.layer_quads(RenderLayer::Translucent));
        face_total += u64::from(cell.face_quads());
    }
    assert_eq!(opaque, statistics.opaque_quads, "opaque quads");
    assert_eq!(cutout, statistics.cutout_quads, "cutout quads");
    assert_eq!(
        translucent, statistics.translucent_quads,
        "translucent quads"
    );
    assert_eq!(
        opaque + cutout + translucent,
        statistics.quads,
        "every quad is attributed"
    );
    assert_eq!(face_total, statistics.quads, "face-group total");
}

#[test]
fn a_face_on_a_block_boundary_stays_with_the_block_that_owns_it() {
    // A lone stone block emits six faces, each lying exactly on a block
    // boundary. Stepping back along the normal has to keep all six with
    // the block instead of handing the +x, +y, and +z faces to neighbours.
    let scene = one_block_scene("minecraft:stone");
    let mut grid = Grid::new(&scene).expect("grid builds");
    let statistics = attribute(&mut grid, &scene, 1).expect("attribution runs");
    assert!(statistics.quads > 0, "a stone block emitted no quads");

    let cell = grid.cell([0, 0, 0]).expect("the block's own cell");
    assert_eq!(
        u64::from(cell.quads()),
        statistics.quads,
        "every quad belongs to the block that emitted it"
    );
    for neighbour in [
        [1, 0, 0],
        [0, 1, 0],
        [0, 0, 1],
        [-1, 0, 0],
        [0, -1, 0],
        [0, 0, -1],
    ] {
        if let Some(other) = grid.cell(neighbour) {
            assert_eq!(other.quads(), 0, "a face leaked into {neighbour:?}");
        }
    }
}

#[test]
fn face_groups_follow_the_production_axis_order() {
    assert_eq!(face_group([-1.0, 0.0, 0.0]), 0);
    assert_eq!(face_group([1.0, 0.0, 0.0]), 1);
    assert_eq!(face_group([0.0, -1.0, 0.0]), 2);
    assert_eq!(face_group([0.0, 1.0, 0.0]), 3);
    assert_eq!(face_group([0.0, 0.0, -1.0]), 4);
    assert_eq!(face_group([0.0, 0.0, 1.0]), 5);
    // The production rule takes the first axis beyond +-0.5, so a unit
    // diagonal lands in an axis group and only a normal with no dominant
    // axis is unassigned.
    assert_eq!(face_group([0.4, 0.4, 0.4]), 6);
    assert_eq!(face_group([0.577, 0.577, 0.577]), 1);
}

#[test]
#[should_panic(expected = "would exceed 1023")]
fn a_counter_overflow_is_loud_not_saturated() {
    let mut cell = Cell::default();
    for _ in 0..=COUNTER_MAX {
        cell.add_quad(QuadSlot::OpaqueCompact, 0);
    }
}

#[test]
#[should_panic(expected = "face-group counter")]
fn a_face_group_overflow_is_loud_not_saturated() {
    let mut cell = Cell {
        face_counts: [u16::MAX; FACE_GROUP_COUNT],
        ..Cell::default()
    };
    cell.add_quad(QuadSlot::OpaqueCompact, 3);
}

/// With the `gpu` feature the production classifier is available, and the
/// approximation must not claim more compact eligibility than it does. The
/// approximation is an upper bound, so any disagreement has to be in the
/// direction of the approximation calling a quad compact when production
/// does not.
#[cfg(feature = "gpu")]
#[test]
fn the_approximation_never_claims_less_eligibility_than_production() {
    let scene = mixed_scene();
    let options = RenderOptions {
        width: 256,
        height: 256,
        yaw: 45.0,
        elevation: 30.0,
        supersample: 1,
        ..Default::default()
    };
    let mut approximate = Grid::new(&scene).expect("grid builds");
    attribute_with_classes(&mut approximate, &scene, 1, &RecordClasses::Approximate)
        .expect("approximate attribution runs");
    let mut production = Grid::new(&scene).expect("grid builds");
    attribute_with_classes(
        &mut production,
        &scene,
        1,
        &RecordClasses::Production(options),
    )
    .expect("production attribution runs");

    let compact_of = |grid: &Grid| -> u64 {
        grid.iter()
            .map(|(_, cell)| {
                u64::from(
                    cell.counter(QuadSlot::OpaqueCompact)
                        + cell.counter(QuadSlot::CutoutCompact)
                        + cell.counter(QuadSlot::TranslucentCompact),
                )
            })
            .sum()
    };
    let approximate_compact = compact_of(&approximate);
    let production_compact = compact_of(&production);
    assert!(
        approximate_compact >= production_compact,
        "the approximation claimed {approximate_compact} compact quads against production's \
             {production_compact}; it is supposed to be an upper bound"
    );
    assert_eq!(
        approximate
            .iter()
            .map(|(_, cell)| cell.quads())
            .sum::<u32>(),
        production.iter().map(|(_, cell)| cell.quads()).sum::<u32>(),
        "both classifiers must conserve the quad total"
    );
}

/// A unit quad lying on a block's `x` face, built through the public
/// constructor so the normal can point any direction.
fn page_with(face_x: f32, normal: [f32; 3]) -> MeshPage {
    let mut float_positions = Vec::new();
    let mut float_normals = Vec::new();
    let quad = Quad::new(
        [
            Vertex {
                position: [face_x, 0.0, 0.0],
                uv: [0, 0],
            },
            Vertex {
                position: [face_x, 1.0, 0.0],
                uv: [0, 0],
            },
            Vertex {
                position: [face_x, 1.0, 1.0],
                uv: [0, 0],
            },
            Vertex {
                position: [face_x, 0.0, 1.0],
                uv: [0, 0],
            },
        ],
        normal,
        [255; 4],
        [3; 4],
        0,
        RenderLayer::Opaque,
        true,
        &mut float_positions,
        &mut float_normals,
    );
    MeshPage {
        origin: [0, 0, 0],
        quads: vec![quad],
        float_positions,
        float_normals,
        instances: Vec::new(),
    }
}

#[test]
fn an_outward_face_lands_on_the_block_that_emitted_it() {
    // The +x face of block 5 is at x = 6; stepping back along the outward
    // normal reaches 5.5, which floors to 5.
    let page = page_with(6.0, [1.0, 0.0, 0.0]);
    assert_eq!(owner_block(&page, &page.quads[0]), [5, 0, 0]);
    // The -x face of block 5 is at x = 5 with an outward normal of -x.
    let page = page_with(5.0, [-1.0, 0.0, 0.0]);
    assert_eq!(owner_block(&page, &page.quads[0]), [5, 0, 0]);
}

#[test]
fn an_inward_face_on_the_scene_boundary_is_clamped_back_inside() {
    let min = [0i64, 0, 0];
    let size = [6i64, 6, 6];
    // The +x face of the last block with an inward normal steps to 6.5,
    // which floors outside the grid; clamping has to bring it back.
    let page = page_with(6.0, [-1.0, 0.0, 0.0]);
    let raw = owner_block(&page, &page.quads[0]);
    assert_eq!(raw, [6, 0, 0], "the unclamped owner is outside the grid");
    assert_eq!(clamp_to_grid(raw, min, size), [5, 0, 0]);

    // The -x face of the first block with an inward normal steps to -0.5.
    let page = page_with(0.0, [1.0, 0.0, 0.0]);
    let raw = owner_block(&page, &page.quads[0]);
    assert_eq!(raw, [-1, 0, 0], "the unclamped owner is outside the grid");
    assert_eq!(clamp_to_grid(raw, min, size), [0, 0, 0]);
}

#[test]
fn clamping_never_moves_a_position_that_is_already_inside() {
    let min = [0i64, 0, 0];
    let size = [6i64, 6, 6];
    for block in [[0, 0, 0], [3, 3, 3], [5, 5, 5], [0, 5, 0], [5, 0, 5]] {
        assert_eq!(clamp_to_grid(block, min, size), block);
    }
}

#[test]
fn an_inward_face_on_an_interior_boundary_still_lands_on_the_neighbour() {
    // The known limitation of the centroid-minus-normal rule, asserted so it
    // cannot be forgotten. Clamping only fixes positions outside the grid;
    // an inward-facing quad on an interior boundary is attributed to the
    // neighbouring block, which can move it across a visibility boundary.
    let page = page_with(3.0, [-1.0, 0.0, 0.0]);
    let owner = owner_block(&page, &page.quads[0]);
    assert_eq!(owner, [3, 0, 0], "the +x face of block 2 lands on block 3");
    assert_eq!(
        clamp_to_grid(owner, [0, 0, 0], [6, 6, 6]),
        owner,
        "clamping does not touch it, because it is already inside"
    );
}

#[test]
fn attribution_matches_the_meshers_own_block_ranges() {
    // A structured build emits one `BlockInstance` per rendered block with
    // the quad range it owns, which is ground truth for attribution.
    let scene = mixed_scene();
    let catalog = ColorBlockCatalog::default();
    let snapshot = catalog.snapshot(
        scene
            .regions
            .iter()
            .flat_map(|region| region.palette.iter().cloned()),
    );
    let limits = MeshLimits {
        max_pages: usize::MAX,
        max_quads: usize::MAX,
        max_vertices: usize::MAX,
    };
    let options = MeshBuildOptions {
        structured: true,
        ..MeshBuildOptions::default()
    };

    let mut checked = 0u64;
    let mut mismatched: Vec<String> = Vec::new();
    build_mesh_streaming_with_options(&scene, &snapshot, &limits, 1, options, |pages| {
        for page in pages {
            for instance in &page.instances {
                let block = [
                    i64::from(page.origin[0]) + i64::from(instance.position[0]),
                    i64::from(page.origin[1]) + i64::from(instance.position[1]),
                    i64::from(page.origin[2]) + i64::from(instance.position[2]),
                ];
                let (start, end) = instance.quad_range;
                for quad in &page.quads[start as usize..end as usize] {
                    checked += 1;
                    let owner = owner_block(page, quad);
                    if owner != block {
                        mismatched.push(format!("{owner:?} against the mesher's {block:?}"));
                    }
                }
            }
        }
    })
    .expect("the structured build runs");

    assert!(checked > 0, "the structured build produced no instances");
    assert!(
        mismatched.is_empty(),
        "{} of {checked} quads attributed to a different block than the mesher's own \
             quad_range: {}",
        mismatched.len(),
        mismatched
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ")
    );
}
