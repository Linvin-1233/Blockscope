use blockscope_entity_mesh::{EntityMesh, append_block_entity_details};
use blockscope_item::ItemRenderer;
use blockscope_material::AssetSource;
use blockscope_mesh::{NO_TEXTURE, RenderLayer};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::{BlockEntity, BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};

fn compound<const N: usize>(fields: [(&str, NbtValue); N]) -> NbtCompound {
    NbtCompound {
        entries: fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    }
}

fn string(text: &str) -> NbtValue {
    NbtValue::String(text.to_owned())
}

fn marker(pos: [i32; 3]) -> NbtValue {
    NbtValue::Compound(compound([
        ("pos", NbtValue::IntArray(pos.to_vec())),
        (
            "text",
            NbtValue::Compound(compound([("text", string("private witness label"))])),
        ),
    ]))
}

fn record(markers: Vec<NbtValue>) -> NbtCompound {
    compound([(
        "errors",
        NbtValue::List(NbtList::new(NbtTagType::Compound, markers)),
    )])
}

fn mesh(version: i32, original_origin: Option<[i32; 3]>, data: NbtCompound) -> EntityMesh {
    let block = "minecraft:test_instance_block";
    let scene = Scene::new(
        SceneMetadata {
            original_origin,
            ..Default::default()
        },
        vec![Region {
            name: "test instance".into(),
            origin: [10, 4, -6],
            size: [1; 3],
            data_version: version,
            palette: vec![BlockStateKey::simple(block)],
            states: PackedIndices::from_values(1, &[0]).unwrap(),
            block_entities: vec![BlockEntity {
                local_pos: [0; 3],
                id: block.into(),
                data,
            }],
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        Vec::new(),
    )
    .unwrap();
    let source = AssetSource::new();
    let items = ItemRenderer::open(AssetSource::new()).unwrap().snapshot();
    let mut mesh = EntityMesh {
        pages: Vec::new(),
        textures: Default::default(),
        statistics: Default::default(),
        bounds: scene.bounds,
        diagnostics: Vec::new(),
    };
    let replacements = append_block_entity_details(
        &scene,
        &source,
        &items,
        None,
        &mut mesh,
        &Default::default(),
    )
    .unwrap();
    assert!(replacements.is_empty());
    mesh
}

#[test]
fn saved_marker_uses_absolute_source_position_and_vanilla_red_fill() {
    for version in [4554, 5023] {
        let output = mesh(
            version,
            Some([100, 64, -200]),
            record(vec![marker([116, 70, -205])]),
        );
        assert_eq!(output.statistics.translucent_quads, 6);
        assert_eq!(output.bounds.max_exclusive, [18, 8, -3]);

        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for page in &output.pages {
            for quad in &page.quads {
                assert_eq!(quad.layer, RenderLayer::Translucent);
                assert_eq!(quad.texture, NO_TEXTURE);
                assert_eq!(quad.color, [255, 0, 0, 95]);
                for point in quad.positions(page) {
                    for axis in 0..3 {
                        let scene_coordinate = point[axis] + page.origin[axis] as f32;
                        min[axis] = min[axis].min(scene_coordinate);
                        max[axis] = max[axis].max(scene_coordinate);
                    }
                }
            }
        }
        for axis in 0..3 {
            assert!((min[axis] - [15.98, 5.98, -5.02][axis]).abs() < 1e-5);
            assert!((max[axis] - [17.02, 7.02, -3.98][axis]).abs() < 1e-5);
        }
        assert_eq!(output.diagnostics.len(), 1);
        assert!(output.diagnostics[0].message.contains("errors[].text"));
        assert!(!output.diagnostics[0].message.contains("private witness"));
    }
}

#[test]
fn unplaced_marker_and_active_test_layers_report_missing_context_without_labels() {
    let mut data = record(vec![marker([1, 1, 1])]);
    data.insert(
        "data".into(),
        NbtValue::Compound(compound([
            ("size", NbtValue::IntArray(vec![2, 2, 2])),
            ("rotation", string("none")),
            ("ignore_entities", NbtValue::Byte(0)),
            ("status", string("running")),
        ])),
    );
    let output = mesh(5023, None, data);
    assert!(output.pages.is_empty());
    for path in ["data.size", "data.status", "errors[].pos"] {
        assert!(output.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "ENTITY_MESH_MISSING_CONTEXT" && diagnostic.message.contains(path)
        }));
    }
    assert!(
        output
            .diagnostics
            .iter()
            .all(|diagnostic| !diagnostic.message.contains("private witness"))
    );
}

#[test]
fn old_clients_ignore_marker_field_and_invalid_entries_do_not_make_cuboids() {
    let invalid = NbtValue::Compound(compound([
        ("pos", NbtValue::IntArray(vec![2, 2, 2])),
        ("text", NbtValue::Int(1)),
    ]));
    let data = record(vec![invalid, marker([1, 1, 1])]);
    let old = mesh(4440, Some([0; 3]), data.clone());
    assert!(old.pages.is_empty());
    assert!(old.diagnostics.is_empty());
    let modern = mesh(5023, Some([0; 3]), data);
    assert_eq!(modern.statistics.translucent_quads, 6);
    assert!(modern.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE"
            && diagnostic.message.contains("errors[].text")
    }));
}
