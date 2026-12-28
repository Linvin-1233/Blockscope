use super::{MAX_STATE_QUADS, StateTable};
use crate::RenderOptions;
use blockscope_mesh::{BlockModel, ModelQuad, StateGeometry, full_cube_model};
use std::sync::Arc;

fn geometry(quads: Vec<ModelQuad>) -> StateGeometry {
    StateGeometry {
        name: "test".to_string(),
        model: Arc::new(BlockModel {
            quads,
            is_full_cube: false,
            ambient_occlusion: false,
        }),
        color: blockscope_mesh::Rgba::new(125, 125, 125, 255),
    }
}

fn cube() -> StateGeometry {
    StateGeometry {
        name: "cube".to_string(),
        model: full_cube_model(),
        color: blockscope_mesh::Rgba::new(125, 125, 125, 255),
    }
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
    let table = StateTable::build(&[cube()], &RenderOptions::default());
    assert!(table.is_instanced(0));
    let range = table.range(0).unwrap();
    assert_eq!(range.count as usize, cube().model.quads.len());
    assert_eq!(table.records.len(), cube().model.quads.len());
    let groups: std::collections::BTreeSet<usize> = table
        .records
        .iter()
        .map(|record| record.face_group())
        .collect();
    assert_eq!(groups.len(), 6, "every face group present");
    // Model space: every record lies inside the unit cell.
    for record in &table.records {
        assert!(
            record
                .origin
                .iter()
                .all(|value| *value >= 0 && *value <= 16)
        );
    }
}

#[test]
fn ranges_are_contiguous_and_cover_the_records() {
    let models = vec![cube(), geometry(vec![face([0.0, 1.0, 0.0], [0.0; 3])])];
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
    let table = StateTable::build(&[cube()], &RenderOptions::default());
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
    let table = StateTable::build(&[geometry(vec![quad])], &RenderOptions::default());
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
    let table = StateTable::build(&[geometry(quads)], &RenderOptions::default());
    assert!(table.range(0).unwrap().arena_only);
    assert!(table.records.is_empty());
}

#[test]
fn empty_model_is_not_arena_only_but_not_instanced() {
    // Air resolves to the empty model. It is not an error; it simply has
    // nothing to draw and no instance ever references it.
    let table = StateTable::build(&[geometry(vec![])], &RenderOptions::default());
    let range = table.range(0).unwrap();
    assert!(!range.arena_only);
    assert_eq!(range.count, 0);
    assert!(!table.is_instanced(0));
}

#[test]
fn bytes_equal_records_times_32() {
    let table = StateTable::build(&[cube()], &RenderOptions::default());
    assert_eq!(table.bytes(), (table.records.len() * 32) as u64);
}

#[test]
fn encode_state_rejects_a_state_after_a_partial_commit_rolls_back() {
    // A state whose second quad fails must not leave the first quad's
    // record in the table: the next state's offset would be wrong.
    let good = face([0.0, 1.0, 0.0], [0.0; 3]);
    let mut bad = face([0.0, -1.0, 0.0], [0.0, 0.0, 0.0]);
    bad.vertices[1][1] = 0.5;
    let models = vec![geometry(vec![good.clone(), bad]), cube()];
    let table = StateTable::build(&models, &RenderOptions::default());
    assert!(table.range(0).unwrap().arena_only);
    assert_eq!(
        table.range(1).unwrap().offset,
        0,
        "second state starts at zero"
    );
    assert_eq!(table.records.len(), cube().model.quads.len());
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
    let pages: Vec<(usize, &blockscope_mesh::MeshPage)> = mesh.pages.iter().enumerate().collect();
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
    let pages: Vec<(usize, &blockscope_mesh::MeshPage)> = mesh.pages.iter().enumerate().collect();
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
    let states: Vec<StateGeometry> = mesh
        .states
        .iter()
        .map(|state| StateGeometry {
            name: state.name.clone(),
            model: if state.model.quads.is_empty() {
                std::sync::Arc::clone(&state.model)
            } else {
                Arc::new(off_grid.clone())
            },
            color: state.color,
        })
        .collect();
    let table = StateTable::build(&states, &RenderOptions::default());
    let pages: Vec<(usize, &blockscope_mesh::MeshPage)> = mesh.pages.iter().enumerate().collect();
    let encoded = super::encode_instances(&table, &pages, [0; 3]);
    assert!(encoded.records.is_empty());
    assert_eq!(
        encoded.arena_quads.len(),
        mesh.pages[0].quads.len(),
        "every page quad returns to the arena"
    );
}

#[test]
fn choose_layout_prefers_the_arena_when_it_fits() {
    // The state layout can be smaller in bytes and still lose: it costs
    // 9x the GPU time. The arena wins whenever it fits the budget.
    let fits = true;
    assert!(!super::choose_layout(2_411, 150, fits).state);
    assert!(!super::choose_layout(70, 773, fits).state);
    assert!(!super::choose_layout(100, 100, fits).state);
    assert_eq!(super::choose_layout(2_411, 150, fits).arena_bytes, 2_411);
    assert_eq!(super::choose_layout(2_411, 150, fits).state_bytes, 150);
}

#[test]
fn choose_layout_falls_back_to_state_when_the_arena_does_not_fit() {
    // The arena over budget: the state layout is what makes the scene
    // renderable, whatever its size. The caller's budget check refuses
    // if even the state layout does not fit.
    let does_not_fit = false;
    assert!(super::choose_layout(2_411, 150, does_not_fit).state);
    assert!(super::choose_layout(70, 773, does_not_fit).state);
}

#[test]
fn state_layout_bytes_matches_the_spike_formula() {
    // shared quads * 32 + instances * 16 + side bytes
    let (mesh, table) = structured(
        [2, 1, 2],
        &["minecraft:air", "minecraft:stone"],
        &[1, 1, 1, 1],
    );
    let pages: Vec<(usize, &blockscope_mesh::MeshPage)> = mesh.pages.iter().enumerate().collect();
    let encoded = super::encode_instances(&table, &pages, [0; 3]);
    // table + expanded (visible-quad) records + side bytes
    let expected = table.bytes()
        + (super::expanded_record_count(&table, &encoded) * 16) as u64
        + encoded.side.bytes.len() as u64;
    assert_eq!(super::state_layout_bytes(&table, &encoded), expected);
    // A 6-face state with 4 visible quads costs ceil(6/8)=1 mask byte
    // + 4 AO bytes = 5 bytes per instance; four floor blocks.
    assert_eq!(encoded.side.bytes.len(), 4 * 5);
    // 4 blocks x 4 visible faces = 16 expanded records, not 4 x 6.
    assert_eq!(super::expanded_record_count(&table, &encoded), 16);
}
