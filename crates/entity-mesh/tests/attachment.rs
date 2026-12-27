use blockscope_entity::{
    Attachment, AttachmentKind, EntityState, NbtPath, PartsVariant, TransformSpec,
};
use blockscope_entity_mesh::{Transform, build_attachments};
use blockscope_material::{AssetSource, MaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn write_texture(path: &Path) {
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
    write_texture(&root.join("assets/minecraft/textures/block/test_block.png"));
}

#[test]
fn carried_enderman_vertices_match_the_original_layer_chain_on_all_audited_versions() {
    use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
    use blockscope_mesh::BlockCatalog;
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    write(
        &dir.path()
            .join("assets/minecraft/models/block/test_block.json"),
        r##"{
        "textures":{"all":"block/test_block"},
        "elements":[{"from":[2,3,4],"to":[7,11,13],"faces":{
            "down":{"texture":"#all"},"up":{"texture":"#all"},
            "north":{"texture":"#all"},"south":{"texture":"#all"},
            "west":{"texture":"#all"},"east":{"texture":"#all"}
        }}]}"##,
    );
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let block = BlockStateKey::simple("minecraft:test_block");
    let snapshot = materials.snapshot([block.clone()]);
    let style = snapshot.resolve(&block);
    let model = style.model.as_ref();
    for version in [3465, 4671, 4903] {
        for yaw in [0.0, 37.0, 180.0] {
            let mut data = NbtCompound::default();
            let mut carried = NbtCompound::default();
            carried.insert("Name".into(), NbtValue::String(block.name.clone()));
            data.insert("carriedBlockState".into(), NbtValue::Compound(carried));
            let entity = Entity {
                id: "minecraft:enderman".into(),
                local_pos: [0.0; 3],
                rotation: [yaw, 0.0],
                motion: None,
                data,
            };
            let resolved = EntityCatalog::builtin().unwrap().resolve(&entity, version);
            let ResolvedModel::Parts { .. } = &resolved.model else {
                panic!("enderman parts")
            };
            let VariantModel::Parts(parts) = &resolved.variant.model else {
                panic!("enderman parts")
            };
            let world = [3.0, 5.0, -7.0];
            let root = Transform::scale([1.0 / 16.0; 3])
                .then(Transform::rotation_y(180.0 - f64::from(yaw)))
                .then(Transform::translation(world));
            let output = build_attachments(
                &entity,
                &resolved.state,
                parts,
                &BTreeMap::new(),
                Some(&snapshot),
                None,
                None,
                root,
                0,
                0,
                version,
            );
            assert!(!output.missing_block);
            assert_eq!(output.quads.len(), 6);
            for (actual, original) in output.quads.iter().zip(&model.quads) {
                for vertex in &original.vertices {
                    let [x, y, z] = vertex.map(|value| f64::from(value) / 16.0);
                    // Apply vanilla's rightmost transform first, independently
                    // of TransformSpec's collapsed Euler angles and centering.
                    let [x, y, z] = [-z * 0.5 + 0.25, -y * 0.5 + 0.1875, -x * 0.5 + 0.25];
                    let (s, c) = 45.0f64.to_radians().sin_cos();
                    let [x, y, z] = [c * x + s * z, y, -s * x + c * z];
                    let (s, c) = 20.0f64.to_radians().sin_cos();
                    let [x, y, z] = [x, c * y - s * z, s * y + c * z];
                    let [x, y, z] = [x, 1.5 - (y + 0.6875), z - 0.75];
                    let (s, c) = (180.0 - f64::from(yaw)).to_radians().sin_cos();
                    let expected = [
                        c * x + s * z + world[0],
                        y + world[1],
                        -s * x + c * z + world[2],
                    ];
                    assert!(
                        actual.positions.iter().any(|point| point
                            .iter()
                            .zip(expected)
                            .all(|(a, b)| (*a - b).abs() < 2e-6)),
                        "version={version}, yaw={yaw}, missing={expected:?}, quad={actual:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn block_attachment_translation_uses_model_units_once() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let state = BlockStateKey::simple("minecraft:test_block");
    let materials = MaterialSet::open(source).unwrap();
    let snapshot = materials.snapshot([state]);

    let mut data = NbtCompound::default();
    let mut block = NbtCompound::default();
    block.insert(
        "Name".to_string(),
        NbtValue::String("minecraft:test_block".to_string()),
    );
    data.insert("Block".to_string(), NbtValue::Compound(block));
    let entity = Entity {
        id: "minecraft:test".to_string(),
        local_pos: [0.0; 3],
        rotation: [0.0, 0.0],
        motion: None,
        data,
    };
    let parts = PartsVariant {
        family: "test".to_string(),
        textures: vec!["entity/test".to_string()],
        texture_selectors: Vec::new(),
        texture_overlays: Vec::new(),
        texture_tints: Vec::new(),
        tint: None,
        scale: 1.0,
        pose: None,
        attachments: vec![Attachment {
            part: Some("body".to_string()),
            kind: AttachmentKind::Block,
            source: NbtPath::parse("Block").unwrap(),
            when: None,
            transform: TransformSpec {
                translation: [16.0, 0.0, 0.0],
                rotation: [0.0; 3],
                scale: [1.0; 3],
            },
            default_state: None,
            fixed_state: None,
            display_offset: None,
            centered: true,
            item_context: Default::default(),
        }],
    };
    let root = Transform::scale([1.0 / 16.0; 3]).then(Transform::translation([1.0, 0.0, 0.0]));
    let mut part_transforms = BTreeMap::new();
    part_transforms.insert("body".to_string(), root);

    let output = build_attachments(
        &entity,
        &EntityState::Default,
        &parts,
        &part_transforms,
        Some(&snapshot),
        None,
        None,
        root,
        0,
        0,
        3700,
    );

    assert_eq!(output.attachments, 1);
    assert!(output.quads.len() == 6);
    let min_x = output
        .quads
        .iter()
        .flat_map(|quad| quad.positions)
        .map(|position| position[0])
        .fold(f64::INFINITY, f64::min);
    let max_x = output
        .quads
        .iter()
        .flat_map(|quad| quad.positions)
        .map(|position| position[0])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!((min_x - 1.5).abs() < 1e-9, "min x {min_x}");
    assert!((max_x - 2.5).abs() < 1e-9, "max x {max_x}");
}
