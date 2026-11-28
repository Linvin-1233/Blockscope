//! Shared geometry table for block-state instancing.
//!
//! The compact arena stores one record per exposed quad. When a scene has
//! many distinct non-full blocks, 99.7% of those records are copies of the
//! same per-state faces. This table stores each state's model quads once as
//! `CompactQuad` records in model space (a unit cell at the origin); the
//! draw path then places them with one small record per block instance.
//!
//! The encoding reuses [`super::compact::qualify`] through a one-block page
//! so the corner layout, face group, and UV rules are identical to the arena
//! path. States whose model has a quad that does not qualify, or more than
//! [`MAX_STATE_QUADS`] quads, are marked `arena_only` and keep their quads on
//! the fallback arena.

use super::compact::{self, CompactQuad};
use crate::RenderOptions;
use blockscope_mesh::{BlockModel, MeshPage, Quad, Vertex};

/// A state with more quads than fit in the per-instance visibility mask
/// stays on the arena path.
pub(super) const MAX_STATE_QUADS: usize = 32;

/// Per-state slice of the shared record table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StateRange {
    /// First record in `StateTable::records`.
    pub(super) offset: u32,
    /// Number of records. Zero for `arena_only` states and for air.
    pub(super) count: u8,
    /// Model quads in state order mapped to their record index, or `None`
    /// when the quad did not qualify. Kept so the per-instance
    /// `visible_quads` indices (which index `BlockModel::quads`) can be
    /// translated to record indices without a linear search.
    pub(super) quad_to_record: [Option<u8>; MAX_STATE_QUADS],
    pub(super) arena_only: bool,
}

/// One shared geometry table per session.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct StateTable {
    pub(super) records: Vec<CompactQuad>,
    pub(super) ranges: Vec<StateRange>,
}

impl StateTable {
    /// Encode every state's model quads. `models` is indexed by canonical
    /// state id, matching `Mesh::states`.
    pub(super) fn build(models: &[std::sync::Arc<BlockModel>], options: &RenderOptions) -> Self {
        let mut records = Vec::new();
        let mut ranges = Vec::with_capacity(models.len());
        for model in models {
            ranges.push(encode_state(model, options, &mut records));
        }
        Self { records, ranges }
    }

    pub(super) fn range(&self, state_id: u32) -> Option<&StateRange> {
        self.ranges.get(state_id as usize)
    }

    /// Whether a state can be drawn through the instance path.
    pub(super) fn is_instanced(&self, state_id: u32) -> bool {
        self.range(state_id)
            .is_some_and(|range| !range.arena_only && range.count > 0)
    }

    /// Total bytes the table will occupy on the GPU.
    pub(super) fn bytes(&self) -> u64 {
        (self.records.len() * std::mem::size_of::<CompactQuad>()) as u64
    }
}

fn encode_state(
    model: &BlockModel,
    options: &RenderOptions,
    records: &mut Vec<CompactQuad>,
) -> StateRange {
    let mut range = StateRange {
        offset: records.len() as u32,
        count: 0,
        quad_to_record: [None; MAX_STATE_QUADS],
        arena_only: false,
    };
    if model.quads.len() > MAX_STATE_QUADS {
        range.arena_only = true;
        return range;
    }
    // One throwaway page per state so qualify sees exactly what the arena
    // path sees for a block at the origin.
    let mut page = MeshPage {
        origin: [0; 3],
        quads: Vec::with_capacity(model.quads.len()),
        float_positions: Vec::new(),
        float_normals: Vec::new(),
        instances: Vec::new(),
    };
    for model_quad in &model.quads {
        // Model vertices are in 1/16 block units, matching the builder's
        // `corner / 16.0` before it emits a page quad.
        let uv = model_quad.uv.map(blockscope_mesh::encode_uv);
        page.quads.push(Quad::new_with_packing(
            std::array::from_fn(|index| Vertex {
                position: std::array::from_fn(|axis| model_quad.vertices[index][axis] / 16.0),
                uv: uv[index],
            }),
            model_quad.normal,
            model_quad.tint.to_array(),
            [3; 4],
            model_quad.texture,
            model_quad
                .layer
                .unwrap_or(blockscope_mesh::RenderLayer::Opaque),
            model_quad.shade,
            &mut page.float_positions,
            &mut page.float_normals,
            blockscope_mesh::PositionPacking::Exact,
        ));
    }
    for (index, quad) in page.quads.iter().enumerate() {
        match compact::qualify(&page, quad, [0; 3], options) {
            Some(record) => {
                range.quad_to_record[index] = Some(range.count);
                range.count += 1;
                records.push(record);
            }
            None => {
                // Roll back any records already committed for this state so
                // the next state's offset stays correct.
                records.truncate(range.offset as usize);
                range.count = 0;
                range.quad_to_record = [None; MAX_STATE_QUADS];
                range.arena_only = true;
                return range;
            }
        }
    }
    range
}

#[cfg(test)]
mod tests {
    use super::{MAX_STATE_QUADS, StateTable};
    use crate::RenderOptions;
    use blockscope_mesh::{BlockModel, ModelQuad, full_cube_model};
    use std::sync::Arc;

    fn model(quads: Vec<ModelQuad>) -> Arc<BlockModel> {
        Arc::new(BlockModel {
            quads,
            is_full_cube: false,
            ambient_occlusion: false,
        })
    }

    fn face(normal: [f32; 3], min: [f32; 3]) -> ModelQuad {
        let layout = super::super::compact::corner_layout(match normal {
            [-1.0, 0.0, 0.0] => 0,
            [1.0, 0.0, 0.0] => 1,
            [0.0, -1.0, 0.0] => 2,
            [0.0, 1.0, 0.0] => 3,
            [0.0, 0.0, -1.0] => 4,
            _ => 5,
        });
        let normal_axis = (0..3).find(|axis| normal[*axis] != 0.0).unwrap();
        let mut vertices = [[0f32; 3]; 4];
        for (corner, (on_u, on_v)) in layout.signs.iter().enumerate() {
            vertices[corner][normal_axis] = min[normal_axis];
            vertices[corner][layout.u_axis] = min[layout.u_axis] + if *on_u { 1.0 } else { 0.0 };
            vertices[corner][layout.v_axis] = min[layout.v_axis] + if *on_v { 1.0 } else { 0.0 };
        }
        ModelQuad {
            vertices,
            normal,
            face: blockscope_mesh::FaceDirection::Up,
            cullface: None,
            uv: blockscope_mesh::face_uv(
                blockscope_mesh::FaceDirection::Up,
                vertices.map(|v| v.map(|c| c * 16.0)),
            ),
            texture: blockscope_mesh::NO_TEXTURE,
            tint: blockscope_mesh::Rgba::new(10, 20, 30, 255),
            layer: None,
            shade: true,
        }
    }

    #[test]
    fn full_cube_yields_six_records_across_all_face_groups() {
        let table = StateTable::build(&[full_cube_model()], &RenderOptions::default());
        assert!(table.is_instanced(0));
        let range = table.range(0).unwrap();
        assert_eq!(range.count as usize, full_cube_model().quads.len());
        assert_eq!(table.records.len(), full_cube_model().quads.len());
        let groups: std::collections::BTreeSet<usize> = table
            .records
            .iter()
            .map(|record| record.face_group())
            .collect();
        assert_eq!(groups.len(), 6, "every face group present");
        // Model space: every record lies inside the unit cell.
        for record in &table.records {
            for axis in 0..3 {
                assert!(record.origin[axis] >= 0 && record.origin[axis] <= 16);
            }
        }
    }

    #[test]
    fn ranges_are_contiguous_and_cover_the_records() {
        let models = vec![
            full_cube_model(),
            model(vec![face([0.0, 1.0, 0.0], [0.0; 3])]),
        ];
        let table = StateTable::build(&models, &RenderOptions::default());
        let first = table.range(0).unwrap();
        let second = table.range(1).unwrap();
        assert_eq!(first.offset, 0);
        assert_eq!(second.offset as usize, first.count as usize);
        assert_eq!(
            second.offset as usize + second.count as usize,
            table.records.len(),
            "ranges must cover the table exactly with no gaps"
        );
    }

    #[test]
    fn quad_to_record_maps_model_indices_to_records() {
        let table = StateTable::build(&[full_cube_model()], &RenderOptions::default());
        let range = table.range(0).unwrap();
        for (model_index, record) in range.quad_to_record.iter().enumerate() {
            if model_index < range.count as usize {
                assert_eq!(*record, Some(model_index as u8));
            } else {
                assert_eq!(*record, None);
            }
        }
    }

    #[test]
    fn off_grid_quad_makes_the_state_arena_only() {
        let mut quad = face([0.0, 1.0, 0.0], [0.0; 3]);
        quad.vertices[0][0] = 0.3;
        let table = StateTable::build(&[model(vec![quad])], &RenderOptions::default());
        assert!(!table.is_instanced(0));
        assert!(table.range(0).unwrap().arena_only);
        assert_eq!(table.range(0).unwrap().count, 0);
        // Nothing was committed for the rejected state.
        assert!(table.records.is_empty());
    }

    #[test]
    fn too_many_quads_makes_the_state_arena_only() {
        let quads = (0..=MAX_STATE_QUADS)
            .map(|_| face([0.0, 1.0, 0.0], [0.0; 3]))
            .collect();
        let table = StateTable::build(&[model(quads)], &RenderOptions::default());
        assert!(table.range(0).unwrap().arena_only);
        assert!(table.records.is_empty());
    }

    #[test]
    fn empty_model_is_not_arena_only_but_not_instanced() {
        // Air resolves to the empty model. It is not an error; it simply has
        // nothing to draw and no instance ever references it.
        let table = StateTable::build(&[model(vec![])], &RenderOptions::default());
        let range = table.range(0).unwrap();
        assert!(!range.arena_only);
        assert_eq!(range.count, 0);
        assert!(!table.is_instanced(0));
    }

    #[test]
    fn bytes_equal_records_times_32() {
        let table = StateTable::build(&[full_cube_model()], &RenderOptions::default());
        assert_eq!(table.bytes(), (table.records.len() * 32) as u64);
    }

    #[test]
    fn encode_state_rejects_a_state_after_a_partial_commit_rolls_back() {
        // A state whose second quad fails must not leave the first quad's
        // record in the table: the next state's offset would be wrong.
        let good = face([0.0, 1.0, 0.0], [0.0; 3]);
        let mut bad = face([0.0, -1.0, 0.0], [0.0, 0.0, 0.0]);
        bad.vertices[1][1] = 0.5;
        let models = vec![model(vec![good.clone(), bad]), full_cube_model()];
        let table = StateTable::build(&models, &RenderOptions::default());
        assert!(table.range(0).unwrap().arena_only);
        assert_eq!(
            table.range(1).unwrap().offset,
            0,
            "second state starts at zero"
        );
        assert_eq!(table.records.len(), full_cube_model().quads.len());
    }
}
