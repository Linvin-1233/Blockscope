use blockscope_entity::EntityCatalog;
use blockscope_entity_mesh::{EntityMeshInputs, SpecialEntityRegistry, build_entity_mesh};
use blockscope_item::{ItemRenderer, ItemStack};
use blockscope_material::{AssetSource, EntityMaterialSet, MaterialSet};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn write_png(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255u8; 16 * 16 * 4]).unwrap();
    writer.finish().unwrap();
}

fn pack(root: &Path) {
    write(
        &root.join("assets/minecraft/models/item/generated.json"),
        r#"{"parent":"builtin/generated"}"#,
    );
    write(
        &root.join("assets/minecraft/models/item/apple.json"),
        r#"{"parent":"item/generated","textures":{"layer0":"item/apple"}}"#,
    );
    write_png(&root.join("assets/minecraft/textures/item/apple.png"));
    write(
        &root.join("assets/minecraft/blockstates/test_block.json"),
        r#"{"variants":{"":{"model":"minecraft:block/test_block"}}}"#,
    );
    write(
        &root.join("assets/minecraft/models/block/test_block.json"),
        r##"{
            "textures": {"all": "block/test_block"},
            "elements": [{
                "from": [0, 0, 0],
                "to": [16, 16, 16],
                "faces": {
                    "down": {"texture": "#all"},
                    "up": {"texture": "#all"},
                    "north": {"texture": "#all"},
                    "south": {"texture": "#all"},
                    "west": {"texture": "#all"},
                    "east": {"texture": "#all"}
                }
            }]
        }"##,
    );
    write_png(&root.join("assets/minecraft/textures/block/test_block.png"));
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

fn scene(entities: Vec<Entity>) -> Scene {
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: 3700,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities,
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
    .unwrap()
}

fn item_stack() -> ItemStack {
    let mut compound = NbtCompound::default();
    compound.insert(
        "id".to_string(),
        NbtValue::String("minecraft:apple".to_string()),
    );
    compound.insert("Count".to_string(), NbtValue::Byte(1));
    ItemStack::from_compound(&compound).unwrap()
}

#[test]
fn item_display_applies_transformation_after_the_item_transform() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut item = NbtCompound::default();
    item.insert(
        "id".to_string(),
        NbtValue::String("minecraft:apple".to_string()),
    );
    item.insert("Count".to_string(), NbtValue::Byte(1));
    let mut transformation = NbtCompound::default();
    transformation.insert(
        "translation".to_string(),
        NbtValue::List(NbtList::new(
            NbtTagType::Float,
            vec![
                NbtValue::Float(1.0),
                NbtValue::Float(2.0),
                NbtValue::Float(3.0),
            ],
        )),
    );
    let mut data = NbtCompound::default();
    data.insert("item".to_string(), NbtValue::Compound(item));
    data.insert(
        "item_display".to_string(),
        NbtValue::String("fixed".to_string()),
    );
    data.insert(
        "transformation".to_string(),
        NbtValue::Compound(transformation),
    );
    let scene = scene(vec![Entity {
        id: "minecraft:item_display".to_string(),
        local_pos: [8.0, 8.0, 8.0],
        rotation: [0.0, 0.0],
        motion: None,
        data,
    }]);
    let entity_materials = EntityMaterialSet::open(source(dir.path())).unwrap();
    let entity_snapshot = entity_materials.snapshot(&scene);
    let stack = item_stack();
    let mut item_renderer = ItemRenderer::open(source(dir.path())).unwrap();
    item_renderer.prepare(&stack, 3700);
    let item_snapshot = item_renderer.snapshot();
    let specials = SpecialEntityRegistry::default();
    let mesh = build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: None,
            entities: &entity_snapshot,
            items: Some(&item_snapshot),
            text: None,
            specials: &specials,
            limits: Default::default(),
        },
    )
    .unwrap();
    assert_eq!(mesh.statistics.by_kind.display, 1);
    assert!(mesh.statistics.quads >= 2);
    assert!(mesh.bounds.max_exclusive[1] >= 10);
}

#[test]
fn block_displays_keep_the_last_state_with_the_same_canonical_name() {
    let display = |split: bool| {
        let mut props = NbtCompound::default();
        if split {
            props.insert("type".into(), NbtValue::String("bottom".into()));
            props.insert("waterlogged".into(), NbtValue::String("false".into()));
        } else {
            props.insert(
                "type".into(),
                NbtValue::String("bottom,waterlogged=false".into()),
            );
        }
        let mut state = NbtCompound::default();
        state.insert(
            "Name".into(),
            NbtValue::String("minecraft:stone_slab".into()),
        );
        state.insert("Properties".into(), NbtValue::Compound(props));
        Entity {
            id: "minecraft:block_display".into(),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data: NbtCompound {
                entries: [("block_state".into(), NbtValue::Compound(state))].into(),
            },
        }
    };
    for order in [
        [true, false, true],
        [false, true, false],
        [true, true, false],
    ] {
        let scene = scene(order.map(display).into());
        let mesh = blockscope_entity_mesh::prepare_entity_mesh(
            &scene,
            None,
            None,
            &Default::default(),
            Default::default(),
            u64::MAX,
        )
        .unwrap()
        .mesh;
        let page = &mesh.pages[0];
        let mut missing = Vec::new();
        for (index, split) in order.into_iter().enumerate() {
            let (color, height) = if split == order[2] {
                ([127, 127, 127, 255], 0.5)
            } else {
                missing.push((index, "ENTITY_MESH_MISSING_ITEM"));
                ([255, 0, 255, 255], 1.0)
            };
            let faces = &page.quads[index * 6..][..6];
            assert!(faces.iter().all(|q| q.color == color));
            let top = faces
                .iter()
                .flat_map(|q| page.quad_positions(q))
                .map(|p| p[1])
                .fold(f32::NEG_INFINITY, f32::max);
            assert_eq!(top, height);
        }
        assert_eq!(
            mesh.diagnostics
                .iter()
                .map(|d| (d.entity_index, d.code))
                .collect::<Vec<_>>(),
            missing
        );
    }
}

#[test]
fn block_display_applies_transformation_to_block_geometry() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let state = BlockStateKey::simple("minecraft:test_block");
    let materials = MaterialSet::open(source(dir.path())).unwrap();
    let material_snapshot = materials.snapshot([state.clone()]);
    let mut block_state = NbtCompound::default();
    block_state.insert(
        "Name".to_string(),
        NbtValue::String("minecraft:test_block".to_string()),
    );
    let mut transformation = NbtCompound::default();
    transformation.insert(
        "scale".to_string(),
        NbtValue::List(NbtList::new(
            NbtTagType::Float,
            vec![
                NbtValue::Float(2.0),
                NbtValue::Float(2.0),
                NbtValue::Float(2.0),
            ],
        )),
    );
    let mut data = NbtCompound::default();
    data.insert("block_state".to_string(), NbtValue::Compound(block_state));
    data.insert(
        "transformation".to_string(),
        NbtValue::Compound(transformation),
    );
    let scene = scene(vec![Entity {
        id: "minecraft:block_display".to_string(),
        local_pos: [8.0, 8.0, 8.0],
        rotation: [0.0, 0.0],
        motion: None,
        data,
    }]);
    let entity_materials =
        EntityMaterialSet::open_with_catalog(source(dir.path()), EntityCatalog::builtin().unwrap());
    let entity_snapshot = entity_materials.snapshot(&scene);
    let specials = SpecialEntityRegistry::default();
    let mesh = build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: Some(&material_snapshot),
            entities: &entity_snapshot,
            items: None,
            text: None,
            specials: &specials,
            limits: Default::default(),
        },
    )
    .unwrap();
    assert_eq!(mesh.statistics.by_kind.display, 1);
    assert_eq!(mesh.statistics.quads, 6);
    let positions = mesh.pages[0]
        .quads
        .iter()
        .flat_map(|quad| mesh.pages[0].quad_positions(quad))
        .collect::<Vec<_>>();
    let max_x = positions
        .iter()
        .map(|position| position[0])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!((max_x - 10.0).abs() < 1e-5);
}
