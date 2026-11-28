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
//!
//! Below the table, [`InstanceRecord`] is the 16-byte per-block record and
//! [`InstanceSideTable`] holds the two per-instance values that do not fit
//! in it: the visible-quad mask and the per-corner AO.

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

/// One block instance, 16 bytes. The shader adds `position` to each of the
/// state's model-space records and reads the mask and AO for the instance
/// from [`InstanceSideTable`] at `side_offset`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct InstanceRecord {
    /// Region-local block position in 1/16 units. `w` is zero.
    pub(super) position: [i16; 4],
    /// Canonical state id into the state table.
    pub(super) state_id: u32,
    /// Byte offset into the side table for this instance's entry.
    pub(super) side_offset: u32,
}

const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![
    0 => Sint16x4,
    1 => Uint32,
    2 => Uint32
];

pub(super) fn instance_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<InstanceRecord>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &INSTANCE_ATTRIBUTES,
    }
}

/// Per-instance data that does not fit in [`InstanceRecord`]: one visibility
/// bit per model quad and four 2-bit AO levels per visible quad.
///
/// Entries are variable length, so the record stores a byte offset. The
/// shader decodes: `mask_bytes = ceil(state.count / 8)`, then
/// `ao_bytes = visible_count * 4`, where `visible_count` is the popcount of
/// the mask and the AO values are packed in model-quad order skipping
/// culled quads.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct InstanceSideTable {
    pub(super) bytes: Vec<u8>,
}

/// Which resident layout admission picked, with both candidate sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LayoutChoice {
    pub(super) state: bool,
    pub(super) arena_bytes: u64,
    pub(super) state_bytes: u64,
}

/// Encoded instances for one region plus their slice of the side table.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct EncodedInstances {
    pub(super) records: Vec<InstanceRecord>,
    pub(super) side: InstanceSideTable,
    /// Opaque/cutout quads that stay on the arena because their state is
    /// `arena_only`, their block is a fluid, or they are entity geometry.
    /// Each entry is `(page_index, quad_index)`.
    pub(super) arena_quads: Vec<(usize, u32)>,
}

/// Encode the instances of one region plus their slice of the side table.
///
/// `pages` are the region's pages and `page_offset` is the index of the
/// first in `mesh.pages`, so the arena list can name quads by page index.
/// A block whose state is `arena_only` keeps its quads on the arena; an
/// instanced block removes its range from the arena and becomes one
/// 16-byte record plus one side entry.
pub(super) fn encode_instances(
    table: &StateTable,
    pages: &[(usize, &MeshPage)],
    region_origin: [i32; 3],
) -> EncodedInstances {
    let mut encoded = EncodedInstances::default();
    let mut claimed: Vec<Vec<bool>> = pages
        .iter()
        .map(|(_, page)| vec![false; page.quads.len()])
        .collect();

    for ((_, page), page_claimed) in pages.iter().zip(claimed.iter_mut()) {
        for instance in &page.instances {
            let Some(range) = table.range(instance.state_id) else {
                continue;
            };
            if range.arena_only {
                continue;
            }
            let mut position = [0i16; 4];
            for axis in 0..3 {
                let blocks = i64::from(page.origin[axis]) + i64::from(instance.position[axis])
                    - i64::from(region_origin[axis]);
                position[axis] = i16::try_from(blocks * 16).unwrap_or(i16::MAX);
            }
            let side_offset = encoded.side.bytes.len() as u32;
            push_side_entry(
                &mut encoded.side,
                range.count,
                &instance.visible_quads,
                &instance.ao,
            );
            encoded.records.push(InstanceRecord {
                position,
                state_id: instance.state_id,
                side_offset,
            });
            let (start, end) = instance.quad_range;
            for is_claimed in page_claimed[start as usize..end as usize].iter_mut() {
                *is_claimed = true;
            }
        }
    }
    for ((page_index, _), page_claimed) in pages.iter().zip(claimed.iter()) {
        for (quad_index, is_claimed) in page_claimed.iter().enumerate() {
            if !is_claimed {
                encoded.arena_quads.push((*page_index, quad_index as u32));
            }
        }
    }
    encoded
}

fn push_side_entry(side: &mut InstanceSideTable, state_count: u8, visible: &[u8], ao: &[[u8; 4]]) {
    let mask_bytes = (state_count as usize).div_ceil(8);
    let start = side.bytes.len();
    side.bytes.resize(start + mask_bytes, 0);
    for &quad in visible {
        side.bytes[start + (quad / 8) as usize] |= 1 << (quad % 8);
    }
    for quad_ao in ao {
        let packed = quad_ao[0] | (quad_ao[1] << 2) | (quad_ao[2] << 4) | (quad_ao[3] << 6);
        side.bytes.push(packed);
    }
}

impl InstanceSideTable {
    /// Mask bit for `quad` of the entry at `offset`. CPU mirror of the
    /// shader decode for tests.
    pub(super) fn visible(&self, offset: u32, quad: u8) -> bool {
        let index = offset as usize + (quad / 8) as usize;
        self.bytes
            .get(index)
            .is_some_and(|byte| byte & (1 << (quad % 8)) != 0)
    }

    /// AO level 0..=3 for `corner` of the `visible_index`-th visible quad.
    pub(super) fn ao(
        &self,
        offset: u32,
        state_count: u8,
        visible_index: usize,
        corner: usize,
    ) -> u8 {
        let mask_bytes = (state_count as usize).div_ceil(8);
        let index = offset as usize + mask_bytes + visible_index;
        self.bytes
            .get(index)
            .map_or(3, |byte| (byte >> (corner * 2)) & 3)
    }
}

/// Bytes one region's encoded instances need on the GPU, excluding the
/// shared state table.
pub(super) fn instance_layout_bytes(encoded: &EncodedInstances) -> u64 {
    (encoded.records.len() * std::mem::size_of::<InstanceRecord>()) as u64
        + encoded.side.bytes.len() as u64
}

/// Bytes the state layout needs on the GPU for these encoded instances,
/// including the shared table once.
pub(super) fn state_layout_bytes(table: &StateTable, encoded: &EncodedInstances) -> u64 {
    table.bytes() + instance_layout_bytes(encoded)
}

/// Choose the smaller resident layout. `arena_bytes` is what the compact
/// arena would upload for the same mesh; `state_bytes` is the state table
/// plus instances plus side table plus the arena fallback for unclaimed
/// quads. Ties go to the arena because it has no indirection.
pub(super) fn choose_layout(arena_bytes: u64, state_bytes: u64) -> LayoutChoice {
    LayoutChoice {
        state: state_bytes < arena_bytes,
        arena_bytes,
        state_bytes,
    }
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

    /// Build a structured mesh from a small block layout and its state table.
    fn structured(
        size: [u32; 3],
        palette: &[&str],
        values: &[u32],
    ) -> (blockscope_mesh::Mesh, StateTable) {
        use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
        let palette: Vec<BlockStateKey> = palette
            .iter()
            .map(|name| BlockStateKey::simple(*name))
            .collect();
        let bits = PackedIndices::bits_for_palette(palette.len());
        let region = Region {
            name: "main".to_string(),
            origin: [0, 0, 0],
            size,
            data_version: 3700,
            palette,
            states: PackedIndices::from_values(bits, values).unwrap(),
            block_entities: Vec::new(),
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        };
        let scene = Scene::new(
            SceneMetadata {
                litematic_version: 7,
                minecraft_data_version: 3700,
                ..Default::default()
            },
            vec![region],
            Vec::new(),
        )
        .unwrap();
        let mesh = blockscope_mesh::build_mesh_with_options(
            &scene,
            &blockscope_mesh::ColorBlockCatalog::default(),
            &blockscope_mesh::MeshLimits::default(),
            blockscope_mesh::MeshBuildOptions {
                structured: true,
                ..Default::default()
            },
        )
        .unwrap();
        let table = StateTable::build(&mesh.states, &RenderOptions::default());
        (mesh, table)
    }

    #[test]
    fn instance_record_is_16_bytes() {
        assert_eq!(std::mem::size_of::<super::InstanceRecord>(), 16);
        assert_eq!(std::mem::align_of::<super::InstanceRecord>(), 4);
        let layout = super::instance_layout();
        assert_eq!(layout.array_stride, 16);
        assert_eq!(layout.step_mode, wgpu::VertexStepMode::Instance);
    }

    #[test]
    fn encode_instances_places_blocks_in_region_units_and_claims_their_quads() {
        // Four floor stones. Each becomes one record at 1/16 units, and all
        // of the page quads are claimed so the arena fallback is empty.
        let (mesh, table) = structured(
            [2, 1, 2],
            &["minecraft:air", "minecraft:stone"],
            &[1, 1, 1, 1],
        );
        let pages: Vec<(usize, &blockscope_mesh::MeshPage)> =
            mesh.pages.iter().enumerate().collect();
        let encoded = super::encode_instances(&table, &pages, [0; 3]);
        assert_eq!(encoded.records.len(), 4);
        assert!(
            encoded.arena_quads.is_empty(),
            "every quad belongs to an instanced block"
        );
        let positions: Vec<[i16; 3]> = encoded
            .records
            .iter()
            .map(|record| [record.position[0], record.position[1], record.position[2]])
            .collect();
        assert!(positions.contains(&[0, 0, 0]));
        assert!(positions.contains(&[16, 0, 16]));
        let stone = mesh.state_id("minecraft:stone").unwrap();
        assert!(
            encoded
                .records
                .iter()
                .all(|record| record.state_id == stone)
        );
        assert!(encoded.records.iter().all(|record| record.position[3] == 0));
    }

    #[test]
    fn side_table_round_trips_mask_and_ao() {
        let (mesh, table) = structured(
            [2, 1, 2],
            &["minecraft:air", "minecraft:stone"],
            &[1, 1, 1, 1],
        );
        let pages: Vec<(usize, &blockscope_mesh::MeshPage)> =
            mesh.pages.iter().enumerate().collect();
        let encoded = super::encode_instances(&table, &pages, [0; 3]);
        let page = &mesh.pages[0];
        for (record, instance) in encoded.records.iter().zip(&page.instances) {
            let range = table.range(record.state_id).unwrap();
            // Mask: exactly the visible model quads are set.
            for quad in 0..range.count {
                let expected = instance.visible_quads.contains(&quad);
                assert_eq!(
                    encoded.side.visible(record.side_offset, quad),
                    expected,
                    "quad {quad}"
                );
            }
            // AO: each visible quad's four corners decode to the builder's values.
            for (visible_index, quad_ao) in instance.ao.iter().enumerate() {
                for (corner, expected) in quad_ao.iter().enumerate() {
                    assert_eq!(
                        encoded
                            .side
                            .ao(record.side_offset, range.count, visible_index, corner),
                        *expected,
                        "visible {visible_index} corner {corner}"
                    );
                }
            }
        }
    }

    #[test]
    fn arena_only_states_keep_their_quads_on_the_arena() {
        // Replace the stone model with one that cannot qualify so every
        // stone instance is arena_only and its quads stay on the arena.
        let (mesh, _) = structured(
            [2, 1, 2],
            &["minecraft:air", "minecraft:stone"],
            &[1, 1, 1, 1],
        );
        let mut off_grid = (*full_cube_model()).clone();
        off_grid.quads[0].vertices[0][0] = 0.3;
        let models: Vec<Arc<BlockModel>> = mesh
            .states
            .iter()
            .map(|model| {
                if model.quads.is_empty() {
                    Arc::clone(model)
                } else {
                    Arc::new(off_grid.clone())
                }
            })
            .collect();
        let table = StateTable::build(&models, &RenderOptions::default());
        let pages: Vec<(usize, &blockscope_mesh::MeshPage)> =
            mesh.pages.iter().enumerate().collect();
        let encoded = super::encode_instances(&table, &pages, [0; 3]);
        assert!(encoded.records.is_empty());
        assert_eq!(
            encoded.arena_quads.len(),
            mesh.pages[0].quads.len(),
            "every page quad returns to the arena"
        );
    }

    #[test]
    fn choose_layout_picks_the_smaller_and_ties_go_to_the_arena() {
        assert!(super::choose_layout(2_411, 150).state);
        assert!(!super::choose_layout(70, 773).state);
        assert!(
            !super::choose_layout(100, 100).state,
            "tie prefers no indirection"
        );
        assert_eq!(super::choose_layout(2_411, 150).arena_bytes, 2_411);
        assert_eq!(super::choose_layout(2_411, 150).state_bytes, 150);
    }

    #[test]
    fn state_layout_bytes_matches_the_spike_formula() {
        // shared quads * 32 + instances * 16 + side bytes
        let (mesh, table) = structured(
            [2, 1, 2],
            &["minecraft:air", "minecraft:stone"],
            &[1, 1, 1, 1],
        );
        let pages: Vec<(usize, &blockscope_mesh::MeshPage)> =
            mesh.pages.iter().enumerate().collect();
        let encoded = super::encode_instances(&table, &pages, [0; 3]);
        let expected =
            table.bytes() + (encoded.records.len() * 16) as u64 + encoded.side.bytes.len() as u64;
        assert_eq!(super::state_layout_bytes(&table, &encoded), expected);
        // A 6-face state with 4 visible quads costs ceil(6/8)=1 mask byte
        // + 4 AO bytes = 5 bytes per instance.
        assert_eq!(encoded.side.bytes.len(), 4 * 5);
    }
}
