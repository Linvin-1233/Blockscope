use blockscope_entity::{EntityCatalog, VariantModel};
use blockscope_entity_mesh::item_frame_quads;
use blockscope_item::{ItemRenderer, ItemStack};
use blockscope_material::AssetSource;
use blockscope_mesh::NO_TEXTURE;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::fs;
use std::io::BufWriter;
use std::path::Path;

fn pack(root: &Path) {
    let model = root.join("assets/minecraft/models/item/apple.json");
    fs::create_dir_all(model.parent().unwrap()).unwrap();
    fs::write(
        &model,
        r#"{"parent":"item/generated","textures":{"layer0":"item/apple"}}"#,
    )
    .unwrap();
    let parent = root.join("assets/minecraft/models/item/generated.json");
    fs::write(&parent, r#"{"parent":"builtin/generated"}"#).unwrap();
    let texture = root.join("assets/minecraft/textures/item/apple.png");
    fs::create_dir_all(texture.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(fs::File::create(texture).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255u8; 16 * 16 * 4]).unwrap();
    writer.finish().unwrap();
}

fn entity(invisible: bool) -> Entity {
    let mut item = NbtCompound::default();
    item.insert(
        "id".to_string(),
        NbtValue::String("minecraft:apple".to_string()),
    );
    item.insert("count".to_string(), NbtValue::Int(1));
    let mut data = NbtCompound::default();
    data.insert("Item".to_string(), NbtValue::Compound(item));
    data.insert("Facing".to_string(), NbtValue::Byte(3));
    data.insert("ItemRotation".to_string(), NbtValue::Byte(0));
    if invisible {
        data.insert("Invisible".to_string(), NbtValue::Byte(1));
    }
    Entity {
        id: "minecraft:item_frame".to_string(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn frames(dir: &Path) -> (usize, usize, f64, f64) {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir).unwrap();
    let mut renderer = ItemRenderer::open(source).unwrap();
    let mut stack = NbtCompound::default();
    stack.insert(
        "id".to_string(),
        NbtValue::String("minecraft:apple".to_string()),
    );
    stack.insert("count".to_string(), NbtValue::Int(1));
    renderer.prepare(&ItemStack::from_compound(&stack).unwrap(), 3700);
    let snapshot = renderer.snapshot();
    let mut result = (0, 0, 0.0, 0.0);
    for (index, invisible) in [false, true].into_iter().enumerate() {
        let entity = entity(invisible);
        let resolved = catalog.resolve(&entity, 3700);
        let VariantModel::Item(variant) = &resolved.variant.model else {
            panic!("item frame must resolve to an item variant");
        };
        let output = item_frame_quads(&entity, variant, Some(&snapshot), 0, 3700, [0.0; 3]);
        assert!(!output.missing_item);
        let body = output
            .quads
            .iter()
            .filter(|quad| quad.texture == NO_TEXTURE)
            .count();
        let items = output.quads.len() - body;
        let max_z = output
            .quads
            .iter()
            .filter(|quad| quad.texture != NO_TEXTURE)
            .flat_map(|quad| quad.positions)
            .map(|position| position[2])
            .fold(f64::NEG_INFINITY, f64::max);
        if index == 0 {
            result.0 = body;
            result.1 = items;
            result.2 = max_z;
        } else {
            result.3 = max_z;
        }
    }
    result
}

/// Vanilla `ItemFrameRenderer`: an invisible frame draws no frame model and
/// pushes the item half a block out instead of 7/16.
#[test]
fn invisible_item_frame_drops_the_frame_body_and_moves_the_item_out() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let (visible_body, visible_items, visible_z, invisible_z) = frames(dir.path());
    assert_eq!(visible_body, 6, "a visible frame draws its body box");
    assert!(visible_items > 0, "the frame must still draw the item");
    assert!(
        (invisible_z - visible_z - 0.0625).abs() < 1e-9,
        "invisible item offset {} must be 1/16 further than the visible one {}",
        invisible_z,
        visible_z
    );
}
