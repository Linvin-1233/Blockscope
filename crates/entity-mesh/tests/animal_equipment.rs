use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
use blockscope_entity_mesh::{PartsInput, Transform, build_parts};
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_mesh::BlockCatalog;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::fs;
use std::path::Path;

#[path = "animal_equipment/attachments.rs"]
mod attachments;
#[path = "animal_equipment/historical.rs"]
mod historical;
#[path = "animal_equipment/modern.rs"]
mod modern;

fn compound(fields: &[(&str, NbtValue)]) -> NbtValue {
    NbtValue::Compound(NbtCompound {
        entries: fields
            .iter()
            .map(|(key, value)| ((*key).into(), value.clone()))
            .collect(),
    })
}
fn stack(id: &str) -> NbtValue {
    compound(&[
        ("id", NbtValue::String(format!("minecraft:{id}"))),
        ("count", NbtValue::Int(1)),
    ])
}
fn entity(id: &str, baby: bool, fields: &[(&str, NbtValue)]) -> Entity {
    let mut data = NbtCompound::default();
    data.insert("Age".into(), NbtValue::Int(if baby { -1 } else { 0 }));
    for (key, value) in fields {
        data.insert((*key).into(), value.clone());
    }
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}
fn scene(entity: Entity) -> Scene {
    scene_version(entity, 4903)
}
fn scene_version(entity: Entity, version: i32) -> Scene {
    Scene::new(
        SceneMetadata {
            minecraft_data_version: version,
            ..Default::default()
        },
        vec![Region {
            name: "main".into(),
            origin: [0; 3],
            size: [1; 3],
            data_version: version,
            palette: vec![BlockStateKey::simple("minecraft:air")],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            block_entities: vec![],
            entities: vec![entity],
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        vec![],
    )
    .unwrap()
}
fn png(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255; 4])
        .unwrap();
}
fn pack(entity: &Entity) -> tempfile::TempDir {
    pack_version(entity, 4903)
}
fn pack_version(entity: &Entity, version: i32) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let resolved = EntityCatalog::builtin().unwrap().resolve(entity, version);
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts required")
    };
    for texture in parts.textures.iter().chain(
        parts
            .texture_selectors
            .iter()
            .flat_map(|selector| selector.cases.values().chain(selector.default.iter())),
    ) {
        png(&dir
            .path()
            .join(format!("assets/minecraft/textures/{texture}.png")));
    }
    dir
}
fn build(
    entity: &Entity,
    source: AssetSource,
) -> (
    blockscope_entity_mesh::PartsOutput,
    Vec<blockscope_material::EntityTexture>,
) {
    build_version(entity, source, 4903)
}
fn build_version(
    entity: &Entity,
    source: AssetSource,
    version: i32,
) -> (
    blockscope_entity_mesh::PartsOutput,
    Vec<blockscope_material::EntityTexture>,
) {
    let materials = EntityMaterialSet::open(source).unwrap();
    let snapshot = materials.snapshot(&scene_version(entity.clone(), version));
    let resolved = snapshot.resolved(entity, version);
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("parts required")
    };
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("parts required")
    };
    let material = snapshot.resolve(entity, version).unwrap();
    let output = build_parts(&PartsInput {
        entity,
        state: &resolved.state,
        family,
        parts,
        material: &material,
        pose: &resolved.pose,
        textures: snapshot.textures(),
        texture_offset: 0,
        root: Transform::IDENTITY,
    });
    assert_eq!(output.missing_textures, 0);
    (output, material.textures.clone())
}
fn synthetic(
    entity: &Entity,
) -> (
    blockscope_entity_mesh::PartsOutput,
    Vec<blockscope_material::EntityTexture>,
) {
    let dir = pack(entity);
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    build(entity, source)
}
fn close(actual: [f64; 3], expected: [f64; 3]) {
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 2e-5),
        "{actual:?} != {expected:?}"
    );
}
