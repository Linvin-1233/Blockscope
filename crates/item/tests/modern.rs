use blockscope_item::{
    ItemDisplayContext, ItemMeshKind, ItemRenderContext, ItemRenderer, ItemStack,
};
use blockscope_material::AssetSource;
use blockscope_nbt::{NbtCompound, NbtValue};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn write_png(path: &Path, size: u32, color: [u8; 4]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), size, size);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&color.repeat((size * size) as usize))
        .unwrap();
    writer.finish().unwrap();
}

fn write_generated_chain(root: &Path) {
    write(
        &root.join("assets/minecraft/models/item/generated.json"),
        r#"{ "parent": "builtin/generated", "gui_light": "front" }"#,
    );
}

fn write_item_model(root: &Path, item: &str, texture: &str, size: u32, color: [u8; 4]) {
    write(
        &root.join(format!("assets/minecraft/models/item/{item}.json")),
        &format!(
            r#"{{ "parent": "item/generated", "textures": {{ "layer0": "item/{texture}" }} }}"#
        ),
    );
    write_png(
        &root.join(format!("assets/minecraft/textures/item/{texture}.png")),
        size,
        color,
    );
}

fn write_definition(root: &Path, item: &str, model: &str) {
    write(
        &root.join(format!("assets/minecraft/items/{item}.json")),
        &format!(r#"{{ "model": {model} }}"#),
    );
}

fn stack(id: &str, components: NbtCompound) -> ItemStack {
    let mut compound = NbtCompound::default();
    compound.insert("id".to_string(), NbtValue::String(id.to_string()));
    compound.insert("count".to_string(), NbtValue::Int(1));
    compound.insert("components".to_string(), NbtValue::Compound(components));
    ItemStack::from_compound(&compound).unwrap()
}

fn renderer(root: &Path) -> ItemRenderer {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    ItemRenderer::open(source).unwrap()
}

fn texture_size(snapshot: &blockscope_item::ItemSnapshot, texture: u16) -> u32 {
    snapshot.textures().get(texture).unwrap().width
}

#[test]
fn modern_model_definition_and_item_model_component() {
    let dir = tempfile::tempdir().unwrap();
    write_generated_chain(dir.path());
    write_item_model(dir.path(), "apple", "apple", 16, [255, 0, 0, 255]);
    write_definition(
        dir.path(),
        "apple",
        r#"{ "type": "minecraft:model", "model": "minecraft:item/apple" }"#,
    );
    write_item_model(dir.path(), "custom", "custom", 8, [0, 255, 0, 255]);
    write_definition(
        dir.path(),
        "custom_item",
        r#"{ "type": "minecraft:model", "model": "minecraft:item/custom" }"#,
    );

    let mut renderer = renderer(dir.path());
    let apple = stack("minecraft:apple", NbtCompound::default());
    renderer.prepare(&apple, 4189);
    let snapshot = renderer.snapshot();
    let mesh = snapshot.resolve(&apple, 4189, &ItemRenderContext::default());
    assert_eq!(mesh.kind, ItemMeshKind::Generated);
    assert!(!mesh.quads.is_empty());
    assert_eq!(texture_size(&snapshot, mesh.quads[0].texture), 16);

    let mut components = NbtCompound::default();
    components.insert(
        "minecraft:item_model".to_string(),
        NbtValue::String("minecraft:custom_item".to_string()),
    );
    let custom = stack("minecraft:paper", components);
    renderer.prepare(&custom, 4189);
    let snapshot = renderer.snapshot();
    let mesh = snapshot.resolve(&custom, 4189, &ItemRenderContext::default());
    assert_eq!(mesh.kind, ItemMeshKind::Generated);
    assert_eq!(texture_size(&snapshot, mesh.quads[0].texture), 8);
}

#[test]
fn condition_selects_using_item_model() {
    let dir = tempfile::tempdir().unwrap();
    write_generated_chain(dir.path());
    write_item_model(dir.path(), "bow", "bow", 16, [255, 0, 0, 255]);
    write_item_model(
        dir.path(),
        "bow_pulling_0",
        "bow_pulling_0",
        8,
        [0, 255, 0, 255],
    );
    write_definition(
        dir.path(),
        "bow",
        r#"{
            "type": "minecraft:condition",
            "property": "minecraft:using_item",
            "on_true": { "type": "minecraft:model", "model": "minecraft:item/bow_pulling_0" },
            "on_false": { "type": "minecraft:model", "model": "minecraft:item/bow" }
        }"#,
    );

    let mut renderer = renderer(dir.path());
    let bow = stack("minecraft:bow", NbtCompound::default());
    renderer.prepare(&bow, 4189);
    let snapshot = renderer.snapshot();
    let idle = snapshot.resolve(&bow, 4189, &ItemRenderContext::default());
    let using = snapshot.resolve(
        &bow,
        4189,
        &ItemRenderContext {
            using_item: true,
            ..ItemRenderContext::default()
        },
    );
    assert_eq!(texture_size(&snapshot, idle.quads[0].texture), 16);
    assert_eq!(texture_size(&snapshot, using.quads[0].texture), 8);
}

#[test]
fn range_dispatch_uses_scaled_context_value() {
    let dir = tempfile::tempdir().unwrap();
    write_generated_chain(dir.path());
    write_item_model(dir.path(), "compass_16", "compass_16", 16, [255, 0, 0, 255]);
    write_item_model(dir.path(), "compass_17", "compass_17", 8, [0, 255, 0, 255]);
    write_definition(
        dir.path(),
        "compass",
        r#"{
            "type": "minecraft:range_dispatch",
            "property": "minecraft:compass",
            "scale": 32.0,
            "entries": [
                { "threshold": 0, "model": { "type": "minecraft:model", "model": "minecraft:item/compass_16" } },
                { "threshold": 1, "model": { "type": "minecraft:model", "model": "minecraft:item/compass_17" } }
            ]
        }"#,
    );

    let mut renderer = renderer(dir.path());
    let compass = stack("minecraft:compass", NbtCompound::default());
    renderer.prepare(&compass, 4189);
    let snapshot = renderer.snapshot();
    let mesh = snapshot.resolve(
        &compass,
        4189,
        &ItemRenderContext {
            compass_angle: 0.05,
            ..ItemRenderContext::default()
        },
    );
    assert_eq!(texture_size(&snapshot, mesh.quads[0].texture), 8);
}

#[test]
fn baked_cluster_uses_the_first_active_layer_through_nested_selectors() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_generated_chain(root);
    write_item_model(root, "base", "base", 16, [255, 0, 0, 255]);
    write_png(
        &root.join("assets/minecraft/textures/item/transparent.png"),
        16,
        [0; 4],
    );
    write(
        &root.join("assets/minecraft/models/item/flat.json"),
        r#"{"parent":"item/base","textures":{"layer0":"item/transparent"},
         "display":{"ground":{"scale":[0.5,0.5,0.5]}}}"#,
    );
    write_definition(
        root,
        "clock",
        r#"{
            "type":"minecraft:select",
            "property":"minecraft:display_context",
            "cases":[{"when":"ground","model":{
                "type":"minecraft:condition","property":"minecraft:using_item",
                "on_true":{"type":"minecraft:empty"},
                "on_false":{
                    "type":"minecraft:composite","models":[
                        {"type":"minecraft:empty"},
                        {"type":"minecraft:range_dispatch","property":"minecraft:compass",
                         "entries":[{"threshold":0.5,"model":{"type":"minecraft:model","model":"minecraft:item/flat"}}],
                         "fallback":{"type":"minecraft:model","model":"minecraft:item/base"}},
                        {"type":"minecraft:model","model":"minecraft:item/base"}
                    ]
                }
            }}],
            "fallback":{"type":"minecraft:model","model":"minecraft:item/base"}
        }"#,
    );
    let mut renderer = renderer(root);
    let clock = stack("minecraft:clock", NbtCompound::default());
    renderer.prepare(&clock, 4189);
    let snapshot = renderer.snapshot();
    let ground = ItemRenderContext {
        display_context: ItemDisplayContext::Ground,
        compass_angle: 0.75,
        ..Default::default()
    };
    assert_eq!(
        snapshot.baked_stack_step(&clock, 4189, &ground),
        Some(Some(0.046875))
    );
    assert_eq!(
        snapshot.baked_stack_step(
            &clock,
            4189,
            &ItemRenderContext {
                compass_angle: 0.25,
                ..ground.clone()
            }
        ),
        Some(Some(0.09375))
    );
    assert_eq!(
        snapshot.baked_stack_step(
            &clock,
            4189,
            &ItemRenderContext {
                using_item: true,
                ..ground
            }
        ),
        None
    );
}

#[test]
fn select_uses_display_context_and_fallback() {
    let dir = tempfile::tempdir().unwrap();
    write_generated_chain(dir.path());
    write_item_model(dir.path(), "paper", "paper", 16, [255, 255, 255, 255]);
    write_item_model(dir.path(), "paper_gui", "paper_gui", 8, [0, 0, 255, 255]);
    write_definition(
        dir.path(),
        "paper",
        r#"{
            "type": "minecraft:select",
            "property": "minecraft:display_context",
            "cases": [
                { "when": "gui", "model": { "type": "minecraft:model", "model": "minecraft:item/paper_gui" } }
            ],
            "fallback": { "type": "minecraft:model", "model": "minecraft:item/paper" }
        }"#,
    );

    let mut renderer = renderer(dir.path());
    let paper = stack("minecraft:paper", NbtCompound::default());
    renderer.prepare(&paper, 4189);
    let snapshot = renderer.snapshot();
    let fixed = snapshot.resolve(&paper, 4189, &ItemRenderContext::default());
    let gui = snapshot.resolve(
        &paper,
        4189,
        &ItemRenderContext {
            display_context: ItemDisplayContext::Gui,
            ..ItemRenderContext::default()
        },
    );
    assert_eq!(texture_size(&snapshot, fixed.quads[0].texture), 16);
    assert_eq!(texture_size(&snapshot, gui.quads[0].texture), 8);
}

#[test]
fn select_custom_model_data_and_block_state() {
    let dir = tempfile::tempdir().unwrap();
    write_generated_chain(dir.path());
    write_item_model(dir.path(), "paper", "paper", 16, [255, 255, 255, 255]);
    write_item_model(dir.path(), "paper_mode", "paper_mode", 8, [0, 0, 255, 255]);
    write_definition(
        dir.path(),
        "paper",
        r#"{
            "type": "minecraft:select",
            "property": "minecraft:custom_model_data",
            "index": 0,
            "cases": [
                { "when": "mode", "model": { "type": "minecraft:model", "model": "minecraft:item/paper_mode" } }
            ],
            "fallback": { "type": "minecraft:model", "model": "minecraft:item/paper" }
        }"#,
    );
    write_item_model(
        dir.path(),
        "beehive_empty",
        "beehive_empty",
        16,
        [255, 255, 255, 255],
    );
    write_item_model(
        dir.path(),
        "beehive_full",
        "beehive_full",
        8,
        [255, 128, 0, 255],
    );
    write_definition(
        dir.path(),
        "beehive",
        r#"{
            "type": "minecraft:select",
            "property": "minecraft:block_state",
            "block_state_property": "honey_level",
            "cases": [
                { "when": "5", "model": { "type": "minecraft:model", "model": "minecraft:item/beehive_full" } }
            ],
            "fallback": { "type": "minecraft:model", "model": "minecraft:item/beehive_empty" }
        }"#,
    );

    let mut renderer = renderer(dir.path());
    let mut custom = NbtCompound::default();
    let mut custom_model_data = NbtCompound::default();
    custom_model_data.insert(
        "strings".to_string(),
        NbtValue::List(blockscope_nbt::NbtList::new(
            blockscope_nbt::NbtTagType::String,
            vec![NbtValue::String("mode".to_string())],
        )),
    );
    custom.insert(
        "minecraft:custom_model_data".to_string(),
        NbtValue::Compound(custom_model_data),
    );
    let paper = stack("minecraft:paper", custom);
    renderer.prepare(&paper, 4189);

    let mut block_state = NbtCompound::default();
    block_state.insert("honey_level".to_string(), NbtValue::String("5".to_string()));
    let mut bee_components = NbtCompound::default();
    bee_components.insert(
        "minecraft:block_state".to_string(),
        NbtValue::Compound(block_state),
    );
    let bee = stack("minecraft:beehive", bee_components);
    renderer.prepare(&bee, 4189);

    let snapshot = renderer.snapshot();
    let paper = snapshot.resolve(&paper, 4189, &ItemRenderContext::default());
    let bee = snapshot.resolve(&bee, 4189, &ItemRenderContext::default());
    assert_eq!(texture_size(&snapshot, paper.quads[0].texture), 8);
    assert_eq!(texture_size(&snapshot, bee.quads[0].texture), 8);
}

#[test]
fn special_model_emits_geometry_with_base_display() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path()
            .join("assets/minecraft/models/item/template_chest.json"),
        r#"{
            "display": { "fixed": { "translation": [1, 2, 3] } }
        }"#,
    );
    write_definition(
        dir.path(),
        "chest",
        r#"{
            "type": "minecraft:special",
            "base": "minecraft:item/template_chest",
            "model": { "type": "minecraft:chest", "texture": "normal" }
        }"#,
    );

    let mut renderer = renderer(dir.path());
    let chest = stack("minecraft:chest", NbtCompound::default());
    renderer.prepare(&chest, 4189);
    let snapshot = renderer.snapshot();
    let mesh = snapshot.resolve(&chest, 4189, &ItemRenderContext::default());

    assert_eq!(mesh.kind, ItemMeshKind::Special);
    assert_eq!(mesh.quads.len(), 18);
    assert_eq!(mesh.diagnostics.missing_special_handlers, 0);
    assert!(mesh.special.is_none());
    assert!((mesh.bounds[0] + 0.375).abs() < 0.00001);
    assert!((mesh.bounds[1] + 0.375).abs() < 0.00001);
    assert!((mesh.bounds[2] + 0.25).abs() < 0.00001);
}
