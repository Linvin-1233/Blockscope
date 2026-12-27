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
    equipped_with_count(id, slot, item, Some(NbtValue::Int(count)), properties)
}

fn equipped_with_count(
    id: &str,
    slot: &str,
    item: &str,
    count: Option<NbtValue>,
    properties: &[(&str, &str)],
) -> Entity {
    let mut state = NbtCompound::default();
    for &(key, value) in properties {
        state.insert(key.into(), NbtValue::String(value.into()));
    }
    let mut components = NbtCompound::default();
    components.insert("minecraft:block_state".into(), NbtValue::Compound(state));
    let mut stack = NbtCompound::default();
    stack.insert("id".into(), NbtValue::String(format!("minecraft:{item}")));
    if let Some(count) = count {
        stack.insert("count".into(), count);
    }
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

#[test]
fn equipment_counts_follow_the_saved_stack_codec_boundary() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (version, accepts_invalid) in [
        (4554, true),
        (4556, true),
        (4671, true),
        (4786, true),
        (4788, true),
        (4790, true),
        (4903, false),
        (5023, false),
    ] {
        for (count, accepted) in [
            (None, true),
            (Some(NbtValue::Int(1)), true),
            (Some(NbtValue::Int(99)), true),
            (Some(NbtValue::Int(100)), accepts_invalid),
            (Some(NbtValue::Int(0)), accepts_invalid),
            (Some(NbtValue::Int(-1)), accepts_invalid),
            (Some(NbtValue::String("1".into())), accepts_invalid),
        ] {
            let entity =
                equipped_with_count("copper_golem", "saddle", "gold_block", count.clone(), &[]);
            assert_eq!(
                collect_block_states(&scene(version, vec![entity]), catalog),
                if accepted {
                    vec![BlockStateKey::simple("minecraft:gold_block")]
                } else {
                    vec![]
                },
                "{version} {count:?}",
            );
        }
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
    fs::write(
        blockstates.join("pink_petals.json"),
        r#"{"variants":{"":{"model":"minecraft:block/petals_quarter"}}}"#,
    )
    .unwrap();
    fs::write(
        models.join("petals_quarter.json"),
        r##"{"textures":{"petals":"minecraft:block/equipped_gold"},"elements":[{"from":[0,0,0],"to":[8,1,8],"faces":{"up":{"texture":"#petals"}}}]}"##,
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
        for (slot, item, expected, boxes) in [
            ("body", "gold_block", true, 1),
            ("body", "stick", false, 2),
            ("saddle", "gold_block", false, 2),
            (
                "body",
                "player_head",
                false,
                if version == 5023 { 1 } else { 2 },
            ),
        ] {
            let scene = scene(version, vec![equipped("sulfur_cube", slot, item, 1, &[])]);
            let states = collect_block_states(&scene, catalog);
            assert_eq!(states.contains(&gold), expected, "{version} {slot} {item}");
            if item == "player_head" {
                assert_eq!(
                    states
                        .iter()
                        .any(|state| state.name == "minecraft:player_head"),
                    version == 4903,
                    "{version}"
                );
            }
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
            if item != "player_head" || version == 5023 {
                assert_eq!(mesh.statistics.attachments, u64::from(expected));
                assert_eq!(mesh.statistics.boxes, boxes, "{version} {slot} {item}");
            }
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

#[test]
fn antenna_flower_bed_quarter_is_centred_at_its_final_vertices() {
    let dir = tempfile::tempdir().unwrap();
    write_pack(dir.path());
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source.fork().unwrap()).unwrap();
    let catalog = EntityCatalog::builtin().unwrap();
    let entities = EntityMaterialSet::open_with_catalog(source, catalog);
    let specials = SpecialEntityRegistry::default();
    for version in [4554, 4671, 4786, 4903, 5023] {
        let scene = scene(
            version,
            vec![equipped("copper_golem", "saddle", "pink_petals", 1, &[])],
        );
        let snapshot = materials.snapshot(collect_block_states(&scene, catalog));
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
        assert_eq!(mesh.statistics.attachments, 1);
        let page = &mesh.pages[0];
        let mut corners = page.quad_positions(page.quads.last().unwrap());
        corners.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[2].total_cmp(&b[2])));
        assert_eq!(
            corners,
            [
                [7.75, 1.5, 7.75],
                [7.75, 1.5, 8.25],
                [8.25, 1.5, 7.75],
                [8.25, 1.5, 8.25],
            ],
            "{version}"
        );
    }
}
