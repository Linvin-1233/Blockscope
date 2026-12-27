use blockscope_entity::EntityCatalog;
use blockscope_entity_mesh::{
    EntityMeshInputs, SpecialEntityRegistry, build_entity_mesh, collect_block_states,
};
use blockscope_material::{AssetSource, EntityMaterialSet, MaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::fs;
use std::path::Path;

fn equipped(id: &str, slot: &str, item: &str, count: i32, properties: &[(&str, &str)]) -> Entity {
    let mut state = NbtCompound::default();
    for &(key, value) in properties {
        state.insert(key.into(), NbtValue::String(value.into()));
    }
    let mut components = NbtCompound::default();
    components.insert("minecraft:block_state".into(), NbtValue::Compound(state));
    let mut stack = NbtCompound::default();
    stack.insert("id".into(), NbtValue::String(format!("minecraft:{item}")));
    stack.insert("count".into(), NbtValue::Int(count));
    stack.insert("components".into(), NbtValue::Compound(components));
    let mut equipment = NbtCompound::default();
    equipment.insert(slot.into(), NbtValue::Compound(stack));
    let mut data = NbtCompound::default();
    data.insert("equipment".into(), NbtValue::Compound(equipment));
    data.insert("Size".into(), NbtValue::Int(1));
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [8.0, 0.0, 8.0],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn scene(version: i32, entities: Vec<Entity>) -> Scene {
    Scene::new(
        SceneMetadata {
            litematic_version: 7,
            minecraft_data_version: version,
            ..Default::default()
        },
        vec![Region {
            name: "equipment".into(),
            origin: [0, 0, 0],
            size: [1, 1, 1],
            data_version: version,
            palette: vec![BlockStateKey::simple("minecraft:air")],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            block_entities: Vec::new(),
            entities,
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }],
        Vec::new(),
    )
    .unwrap()
}

#[test]
fn collects_only_actual_equipped_block_items_with_vanilla_properties() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [4554, 4556, 4671, 4786, 4788, 4790, 4903, 5023] {
        let golem = "copper_golem";
        let scene = scene(
            version,
            vec![
                equipped(
                    golem,
                    "saddle",
                    "oak_log",
                    1,
                    &[("axis", "x"), ("bogus", "y")],
                ),
                equipped(golem, "saddle", "oak_log", 1, &[("axis", "invalid")]),
                equipped(golem, "saddle", "stick", 1, &[]),
                equipped(golem, "saddle", "emerald_block", 0, &[]),
                equipped(golem, "body", "iron_block", 1, &[]),
            ],
        );
        let states = collect_block_states(&scene, catalog);
        let names: Vec<_> = states.iter().map(BlockStateKey::canonical).collect();
        assert_eq!(
            names,
            ["minecraft:oak_log[axis=x]", "minecraft:oak_log[axis=y]"],
            "{version}"
        );
    }
}

fn write_pack(root: &Path) {
    let assets = root.join("assets/minecraft");
    let blockstates = assets.join("blockstates");
    let models = assets.join("models/block");
    let textures = assets.join("textures/block");
    for dir in [&blockstates, &models, &textures] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(
        blockstates.join("gold_block.json"),
        r#"{"variants":{"":{"model":"minecraft:block/equipped_gold"}}}"#,
    )
    .unwrap();
    fs::write(
        models.join("equipped_gold.json"),
        r##"{"textures":{"gold":"minecraft:block/equipped_gold"},"elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{"up":{"texture":"#gold"}}}]}"##,
    )
    .unwrap();
    let out = fs::File::create(textures.join("equipped_gold.png")).unwrap();
    let mut png = png::Encoder::new(out, 1, 1);
    png.set_color(png::ColorType::Rgba);
    png.write_header()
        .unwrap()
        .write_image_data(&[255, 194, 48, 255])
        .unwrap();
}

#[test]
fn sulfur_cube_replaces_its_inner_shell_with_the_body_block_only() {
    let dir = tempfile::tempdir().unwrap();
    write_pack(dir.path());
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source.fork().unwrap()).unwrap();
    let catalog = EntityCatalog::builtin().unwrap();
    let entities = EntityMaterialSet::open_with_catalog(source, catalog);
    let specials = SpecialEntityRegistry::default();
    let gold = BlockStateKey::simple("minecraft:gold_block");

    for version in [4903, 5023] {
        for (slot, item, expected) in [
            ("body", "gold_block", true),
            ("body", "stick", false),
            ("saddle", "gold_block", false),
        ] {
            let scene = scene(version, vec![equipped("sulfur_cube", slot, item, 1, &[])]);
            let states = collect_block_states(&scene, catalog);
            assert_eq!(states.contains(&gold), expected, "{version} {slot} {item}");
            let snapshot = materials.snapshot(states);
            let mesh = build_entity_mesh(
                &scene,
                &EntityMeshInputs {
                    materials: Some(&snapshot),
                    entities: &entities.snapshot(&scene),
                    items: None,
                    text: None,
                    specials: &specials,
                    limits: Default::default(),
                },
            )
            .unwrap();
            assert_eq!(mesh.statistics.attachments, u64::from(expected));
            assert_eq!(mesh.statistics.boxes, if expected { 1 } else { 2 });
            if expected {
                // The synthetic block publishes only the top face, above the inner floor.
                let page = &mesh.pages[0];
                let block_top = page.quads.last().unwrap();
                for p in page.quad_positions(block_top) {
                    assert!((p[1] - 1.0655 * 0.999).abs() < 1e-4, "{p:?}");
                }
            }
        }
    }
}
