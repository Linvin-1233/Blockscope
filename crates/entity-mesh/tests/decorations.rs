use blockscope_entity_mesh::{EntityMeshInputs, SpecialEntityRegistry, build_entity_mesh};
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_mesh::{BillboardMode, decode_uv};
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

fn pack(root: &Path) {
    write_png(&root.join("assets/minecraft/textures/painting/kebab.png"));
    write_png(&root.join("assets/minecraft/textures/entity/experience_orb.png"));
    write_png(&root.join("assets/minecraft/textures/entity/experience/experience_orb.png"));
}

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [8.0, 8.0, 8.0],
        rotation: [0.0, 0.0],
        motion: None,
        data,
    }
}

fn scene_at(entities: Vec<Entity>, data_version: i32) -> Scene {
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version,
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
            minecraft_data_version: data_version,
            ..Default::default()
        },
        vec![region],
        Vec::new(),
    )
    .unwrap()
}

fn scene(entities: Vec<Entity>) -> Scene {
    scene_at(entities, 3700)
}

#[test]
fn painting_builds_front_back_and_four_edges() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut data = NbtCompound::default();
    data.insert("Motive".to_string(), NbtValue::String("kebab".to_string()));
    data.insert("Facing".to_string(), NbtValue::Byte(0));
    let scene = scene(vec![entity("minecraft:painting", data)]);
    let set = EntityMaterialSet::open(source(dir.path())).unwrap();
    let snapshot = set.snapshot(&scene);
    let specials = SpecialEntityRegistry::default();
    let mesh = build_entity_mesh(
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
    .unwrap();
    assert_eq!(mesh.statistics.by_kind.painting, 1);
    assert_eq!(mesh.statistics.quads, 6);
    assert_eq!(mesh.pages[0].origin, [0, 0, 0]);
}

#[test]
fn billboard_is_marked_for_camera_orientation() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let scene = scene(vec![entity(
        "minecraft:experience_orb",
        NbtCompound::default(),
    )]);
    let set = EntityMaterialSet::open(source(dir.path())).unwrap();
    let snapshot = set.snapshot(&scene);
    let specials = SpecialEntityRegistry::default();
    let mesh = build_entity_mesh(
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
    .unwrap();
    assert_eq!(mesh.statistics.by_kind.billboard, 1);
    assert_eq!(mesh.statistics.billboards, 1);
    assert_eq!(mesh.pages[0].quads.len(), 1);
    assert_eq!(mesh.pages[0].quads[0].billboard, BillboardMode::Center);
}

#[test]
fn experience_orb_uses_its_value_sprite_and_vanilla_scale() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut data = NbtCompound::default();
    data.insert("Value".to_string(), NbtValue::Short(7));
    let scene = scene_at(vec![entity("minecraft:experience_orb", data)], 4903);
    let set = EntityMaterialSet::open(source(dir.path())).unwrap();
    let snapshot = set.snapshot(&scene);
    let specials = SpecialEntityRegistry::default();
    let mesh = build_entity_mesh(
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
    .unwrap();

    let quad = &mesh.pages[0].quads[0];
    let uv = quad.uvs.map(decode_uv);
    let min_u = uv.iter().map(|uv| uv[0]).fold(f32::INFINITY, f32::min);
    let max_u = uv.iter().map(|uv| uv[0]).fold(f32::NEG_INFINITY, f32::max);
    let min_v = uv.iter().map(|uv| uv[1]).fold(f32::INFINITY, f32::min);
    let max_v = uv.iter().map(|uv| uv[1]).fold(f32::NEG_INFINITY, f32::max);
    assert!((min_u - 0.5).abs() < 1.0e-4);
    assert!((max_u - 0.75).abs() < 1.0e-4);
    assert!(min_v.abs() < 1.0e-4);
    assert!((max_v - 0.25).abs() < 1.0e-4);

    let positions = mesh.pages[0].quad_positions(quad);
    let min_x = positions.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
    let max_x = positions
        .iter()
        .map(|p| p[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let min_y = positions.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let max_y = positions
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!((min_x - 7.85).abs() < 1.0e-4);
    assert!((max_x - 8.15).abs() < 1.0e-4);
    assert!((min_y - 8.025).abs() < 1.0e-4);
    assert!((max_y - 8.325).abs() < 1.0e-4);
}
