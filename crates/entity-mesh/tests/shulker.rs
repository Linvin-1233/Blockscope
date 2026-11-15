use blockscope_entity_mesh::{EntityMeshInputs, SpecialEntityRegistry, build_entity_mesh};
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn write_png(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255u8; 16 * 16 * 4]).unwrap();
    writer.finish().unwrap();
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}

fn scene(attach_face: i8, peek: i8) -> Scene {
    let mut data = NbtCompound::default();
    data.insert("AttachFace".to_string(), NbtValue::Byte(attach_face));
    data.insert("Peek".to_string(), NbtValue::Byte(peek));
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: 4903,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities: vec![Entity {
            id: "minecraft:shulker".to_string(),
            local_pos: [8.0, 0.0, 8.0],
            rotation: [0.0, 0.0],
            motion: None,
            data,
        }],
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    Scene::new(
        SceneMetadata {
            litematic_version: 7,
            minecraft_data_version: 4903,
            ..Default::default()
        },
        vec![region],
        Vec::new(),
    )
    .unwrap()
}

fn build(attach_face: i8, peek: i8, root: &Path) -> blockscope_entity_mesh::EntityMesh {
    let scene = scene(attach_face, peek);
    let materials = EntityMaterialSet::open(source(root)).unwrap();
    let snapshot = materials.snapshot(&scene);
    let specials = SpecialEntityRegistry::default();
    build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: None,
            entities: &snapshot,
            items: None,
            text: None,
            specials: &specials,
            limits: Default::default(),
        },
    )
    .unwrap()
}

fn bounds(mesh: &blockscope_entity_mesh::EntityMesh) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for page in &mesh.pages {
        for quad in &page.quads {
            for position in page.quad_positions(quad) {
                for axis in 0..3 {
                    min[axis] = min[axis].min(position[axis]);
                    max[axis] = max[axis].max(position[axis]);
                }
            }
        }
    }
    (min, max)
}

#[test]
fn shulker_peek_opens_the_lid_from_the_baked_hinge() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        &dir.path()
            .join("assets/minecraft/textures/entity/shulker/shulker.png"),
    );

    let closed = build(0, 0, dir.path());
    let (closed_min, closed_max) = bounds(&closed);
    assert!((closed_min[1] + 0.75).abs() < 1.0e-5, "{closed_min:?}");
    assert!((closed_max[1] - 1.0).abs() < 1.0e-5, "{closed_max:?}");
    assert!((closed_max[0] - 8.5).abs() < 1.0e-5, "{closed_max:?}");

    let open = build(0, 50, dir.path());
    let (open_min, open_max) = bounds(&open);
    assert!((open_min[1] + 0.5).abs() < 1.0e-5, "{open_min:?}");
    assert!((open_max[1] - 1.5).abs() < 1.0e-5, "{open_max:?}");
    assert!((open_max[0] - 8.653291).abs() < 1.0e-4, "{open_max:?}");
}

#[test]
fn shulker_attach_face_rotates_around_the_block_center() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        &dir.path()
            .join("assets/minecraft/textures/entity/shulker/shulker.png"),
    );

    let ceiling = build(1, 0, dir.path());
    let (min, max) = bounds(&ceiling);
    assert!(min[1].abs() < 1.0e-5, "{min:?}");
    assert!((max[1] - 1.75).abs() < 1.0e-5, "{max:?}");
    assert!((min[0] - 7.5).abs() < 1.0e-5, "{min:?}");
    assert!((max[0] - 8.5).abs() < 1.0e-5, "{max:?}");
}
