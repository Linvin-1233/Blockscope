use blockscope_entity::EntityCatalog;
use blockscope_entity_mesh::{
    EntityMeshInputs, SpecialEntityRegistry, TextureSources, build_entity_mesh, collect_item_stacks,
};
use blockscope_item::{ItemRenderer, ItemStack};
use blockscope_material::{AssetSource, EntityMaterialSet, MaterialSet};
use blockscope_mesh::NO_TEXTURE;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::collections::BTreeSet;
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
}

fn source(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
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

fn scene() -> Scene {
    let mut item = NbtCompound::default();
    item.insert(
        "id".to_string(),
        NbtValue::String("minecraft:apple".to_string()),
    );
    item.insert("Count".to_string(), NbtValue::Byte(1));
    let mut data = NbtCompound::default();
    data.insert("Item".to_string(), NbtValue::Compound(item));
    data.insert("Facing".to_string(), NbtValue::Byte(3));
    data.insert("ItemRotation".to_string(), NbtValue::Byte(0));
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: 3700,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities: vec![Entity {
            id: "minecraft:item_frame".to_string(),
            local_pos: [8.0, 8.0, 8.0],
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
            minecraft_data_version: 3700,
            ..Default::default()
        },
        vec![region],
        Vec::new(),
    )
    .unwrap()
}

#[test]
fn item_frame_renders_a_body_and_the_item() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let scene = scene();
    let entity_materials =
        EntityMaterialSet::open_with_catalog(source(dir.path()), EntityCatalog::builtin().unwrap());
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

    assert_eq!(mesh.statistics.by_kind.item, 1);
    assert_eq!(mesh.statistics.rendered, 1);
    assert!(mesh.statistics.quads >= 8, "frame body plus item quads");
    assert_eq!(mesh.pages[0].origin, [0, 0, 0]);
    assert_eq!(mesh.statistics.missing_textures, 0);
    assert!(!mesh.textures.is_empty());

    let collected = collect_item_stacks(&scene, EntityCatalog::builtin().unwrap());
    assert_eq!(collected.len(), 1);
    assert_eq!(collected[0].0.id, "minecraft:apple");
}

/// The item pack plus one textured block, so the merged atlas has block
/// textures ahead of the item textures.
fn pack_with_block(root: &Path) {
    pack(root);
    write(
        &root.join("assets/minecraft/blockstates/stone.json"),
        r#"{"variants":{"":{"model":"minecraft:block/stone"}}}"#,
    );
    write(
        &root.join("assets/minecraft/models/block/stone.json"),
        r##"{
            "textures": {"all": "block/stone"},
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
    write_png(&root.join("assets/minecraft/textures/block/stone.png"));
}

#[test]
fn item_quads_sample_the_merged_atlas_through_the_item_offset() {
    let dir = tempfile::tempdir().unwrap();
    pack_with_block(dir.path());
    let scene = scene();
    let materials = MaterialSet::open(source(dir.path())).unwrap();
    let block_snapshot = materials.snapshot([BlockStateKey::simple("minecraft:stone")]);
    let entity_materials =
        EntityMaterialSet::open_with_catalog(source(dir.path()), EntityCatalog::builtin().unwrap());
    let entity_snapshot = entity_materials.snapshot(&scene);

    let stack = item_stack();
    let mut item_renderer = ItemRenderer::open(source(dir.path())).unwrap();
    item_renderer.prepare(&stack, 3700);
    let item_snapshot = item_renderer.snapshot();

    // The block snapshot contributes textures, so the item textures do not
    // start at id 0 in the merged set.
    let merged = TextureSources::merge_snapshots(
        Some(&block_snapshot),
        &entity_snapshot,
        Some(&item_snapshot),
        None,
    )
    .unwrap();
    assert!(
        merged.item_offset > 0,
        "block textures must precede the item textures"
    );
    let item_texture_count = item_snapshot.textures().len();
    assert!(item_texture_count > 0, "the apple model must be textured");

    let specials = SpecialEntityRegistry::default();
    let mesh = build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: Some(&block_snapshot),
            entities: &entity_snapshot,
            items: Some(&item_snapshot),
            text: None,
            specials: &specials,
            limits: Default::default(),
        },
    )
    .unwrap();

    let sampled_in_item_range: BTreeSet<u16> = mesh
        .pages
        .iter()
        .flat_map(|page| page.quads.iter())
        .map(|quad| quad.texture)
        .filter(|texture| *texture != NO_TEXTURE && *texture >= merged.item_offset)
        .collect();
    assert_eq!(
        sampled_in_item_range.len(),
        item_texture_count,
        "item quads must sample the merged atlas at item_offset + their item-local id, \
         not the item-local id alone"
    );
}
