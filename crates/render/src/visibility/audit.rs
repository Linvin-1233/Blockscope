//! Ground-truth attribution audit.
//!
//! A structured build emits one `BlockInstance` per rendered block with the
//! quad range it owns, which is the mesher's own answer to "which block emitted
//! this quad". Comparing [`super::attribution::owner_block`] against it turns
//! the attribution rule from a belief into a measurement.
//!
//! The decisive number is not the mismatch count: it is whether a mismatch
//! crosses a visibility boundary, and how many submitted quads that changes.
//! A misattribution between two blocks that are both visible changes nothing;
//! one that moves a quad from a visible block to a hidden one changes the
//! report.

use super::aggregate::Visibility;
use super::attribution::{clamp_to_grid, face_group, face_visible, owner_block};
use super::grid::Grid;
use blockscope_mesh::{
    ColorBlockCatalog, MeshBuildOptions, MeshLimits, RenderLayer, build_mesh_streaming_with_options,
};
use blockscope_scene::Scene;

/// What the audit measured.
#[derive(Debug, Clone, Default)]
pub struct AuditReport {
    /// Quads covered by a `BlockInstance::quad_range`, so ground truth exists.
    pub checked: u64,
    /// Quads attributed to exactly the block the mesher names.
    pub matched: u64,
    /// Quads attributed to a different block.
    pub mismatched: u64,
    /// Mismatches whose unclamped owner was outside the grid, so clamping is
    /// what put them where they are.
    pub clamped_into_place: u64,
    /// Mismatches that differ on exactly one axis by one block, which is the
    /// interior-boundary inward-normal case.
    pub offset_one_axis: u64,
    /// Mismatches with any other offset, which would be a different defect.
    pub offset_other: u64,
    /// Mismatches whose attributed block has different visibility than the true
    /// block, in either direction.
    pub crossed_visibility: u64,
    /// Quads whose attributed block has different visibility than the true one.
    pub crossed_visibility_quads: u64,
    /// Covered quads the true attribution would submit: true block visible and
    /// the quad's face group passes `face_visible`.
    pub submitted_truth: u64,
    /// Covered quads the reported attribution submits, by the same rule.
    pub submitted_attributed: u64,
    /// Mismatches by render layer: opaque, cutout, translucent.
    pub mismatched_by_layer: [u64; 3],
}

impl AuditReport {
    /// The mismatch rate over the covered quads.
    pub fn mismatch_rate(&self) -> f64 {
        if self.checked == 0 {
            0.0
        } else {
            self.mismatched as f64 / self.checked as f64
        }
    }

    /// How many submitted quads the mismatch costs or invents.
    pub fn submitted_delta(&self) -> i64 {
        self.submitted_attributed as i64 - self.submitted_truth as i64
    }
}

/// Compare attribution against the mesher's own block ranges.
///
/// `visibility` must be the classification the report used, so the audit
/// measures the same visibility boundary the report draws.
pub fn audit(
    grid: &Grid,
    scene: &Scene,
    visibility: &Visibility,
    forward: [f64; 3],
    threads: u32,
) -> Result<AuditReport, String> {
    let min = grid.min();
    let size = grid.size();
    let mut report = AuditReport::default();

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

    build_mesh_streaming_with_options(scene, &snapshot, &limits, threads, options, |pages| {
        for page in pages {
            for instance in &page.instances {
                let truth = [
                    i64::from(page.origin[0]) + i64::from(instance.position[0]),
                    i64::from(page.origin[1]) + i64::from(instance.position[1]),
                    i64::from(page.origin[2]) + i64::from(instance.position[2]),
                ];
                let Some(truth_index) = Grid::index_of(min, size, truth) else {
                    continue;
                };
                let (start, end) = instance.quad_range;
                for quad in &page.quads[start as usize..end as usize] {
                    report.checked += 1;
                    let normal = page.quad_normal(quad);
                    let raw = owner_block(page, quad);
                    let owner = clamp_to_grid(raw, min, size);
                    let group_visible = face_visible(face_group(normal), forward);

                    let truth_visible = visibility.visible[truth_index];
                    let owner_visible = Grid::index_of(min, size, owner)
                        .is_some_and(|index| visibility.visible[index]);
                    if truth_visible && group_visible {
                        report.submitted_truth += 1;
                    }
                    if owner_visible && group_visible {
                        report.submitted_attributed += 1;
                    }
                    if truth_visible != owner_visible {
                        report.crossed_visibility_quads += 1;
                    }

                    if owner == truth {
                        report.matched += 1;
                        continue;
                    }
                    report.mismatched += 1;
                    if raw != owner {
                        report.clamped_into_place += 1;
                    }
                    let delta = [
                        (owner[0] - truth[0]).abs(),
                        (owner[1] - truth[1]).abs(),
                        (owner[2] - truth[2]).abs(),
                    ];
                    if delta.iter().filter(|value| **value == 1).count() == 1
                        && delta.iter().all(|value| *value <= 1)
                    {
                        report.offset_one_axis += 1;
                    } else {
                        report.offset_other += 1;
                    }
                    if truth_visible != owner_visible {
                        report.crossed_visibility += 1;
                    }
                    report.mismatched_by_layer[match quad.layer {
                        RenderLayer::Opaque => 0,
                        RenderLayer::Cutout => 1,
                        RenderLayer::Translucent => 2,
                    }] += 1;
                }
            }
        }
    })
    .map_err(|error| error.to_string())?;

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RenderOptions;
    use crate::visibility::aggregate::visibility;
    use crate::visibility::attribution::attribute;
    use crate::visibility::coverage::{Coverage, CoverageOptions};
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, SceneMetadata};
    use std::collections::BTreeMap;

    fn state(name: &str) -> BlockStateKey {
        BlockStateKey::new(name, BTreeMap::new())
    }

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
        let palette: Vec<BlockStateKey> = names.iter().map(|name| state(name)).collect();
        let bits = PackedIndices::bits_for_palette(palette.len());
        let values: Vec<u32> = (0..27).map(|index| (index % names.len()) as u32).collect();
        let states = PackedIndices::from_values(bits, &values).expect("indices fit the palette");
        let region = Region {
            name: "test".to_string(),
            origin: [0, 0, 0],
            size: [3, 3, 3],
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

    #[test]
    fn a_fully_axis_aligned_scene_attributes_exactly() {
        let scene = mixed_scene();
        let mut grid = Grid::new(&scene).expect("grid builds");
        attribute(&mut grid, &scene, 1).expect("attribution runs");
        let options = RenderOptions {
            width: 256,
            height: 256,
            yaw: 45.0,
            elevation: 30.0,
            supersample: 1,
            ..Default::default()
        };
        let camera = crate::Camera::new(&scene.bounds, &options).expect("camera builds");
        let coverage =
            Coverage::new(&grid, &camera, CoverageOptions::VALIDATED).expect("coverage builds");
        let seen = visibility(&grid, &coverage, 256.0, 256.0);
        let report = audit(&grid, &scene, &seen, camera.forward(), 1).expect("audit runs");

        assert!(report.checked > 0, "the audit covered no quads");
        assert_eq!(
            report.mismatched, 0,
            "{} of {} quads attributed to the wrong block",
            report.mismatched, report.checked
        );
        assert_eq!(report.submitted_delta(), 0, "the mismatch changed nothing");
        assert_eq!(report.mismatch_rate(), 0.0);
    }

    #[test]
    fn an_empty_report_has_a_zero_rate_rather_than_a_nan() {
        let report = AuditReport::default();
        assert_eq!(report.mismatch_rate(), 0.0);
        assert_eq!(report.submitted_delta(), 0);
    }
}
