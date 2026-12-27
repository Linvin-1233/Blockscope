use blockscope_entity::{AttachmentKind, EntityCatalog, VariantModel};
use blockscope_material::{
    AssetSource, EntityMaterialKind, EntityMaterialSet, MaterialKind, MaterialSet,
};
use blockscope_mesh::BlockCatalog;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0],
        motion: None,
        data,
    }
}

fn set() -> EntityMaterialSet {
    EntityMaterialSet::open(AssetSource::new()).unwrap()
}

#[test]
fn legacy_entity_texture_paths_follow_the_versioned_alias_table() {
    let set = set();

    let bat_1_20 = set.resolve(&entity("minecraft:bat", NbtCompound::default()), 3465);
    assert_eq!(bat_1_20.textures[0].path, "entity/bat");
    let bat_1_21_11 = set.resolve(&entity("minecraft:bat", NbtCompound::default()), 4671);
    assert_eq!(bat_1_21_11.textures[0].path, "entity/bat");
    let bat_26_2 = set.resolve(&entity("minecraft:bat", NbtCompound::default()), 4903);
    assert_eq!(bat_26_2.textures[0].path, "entity/bat/bat");

    let chicken_1_20 = set.resolve(&entity("minecraft:chicken", NbtCompound::default()), 3465);
    assert_eq!(chicken_1_20.textures[0].path, "entity/chicken");
    let chicken_1_21_11 = set.resolve(&entity("minecraft:chicken", NbtCompound::default()), 4671);
    assert_eq!(
        chicken_1_21_11.textures[0].path,
        "entity/chicken/temperate_chicken"
    );

    let sheep_1_20 = set.resolve(&entity("minecraft:sheep", NbtCompound::default()), 3465);
    assert_eq!(sheep_1_20.textures[1].path, "entity/sheep/sheep_fur");
    let sheep_1_21_11 = set.resolve(&entity("minecraft:sheep", NbtCompound::default()), 4671);
    assert_eq!(sheep_1_21_11.textures[1].path, "entity/sheep/sheep_wool");

    let mut carpet = NbtCompound::default();
    carpet.insert(
        "id".into(),
        NbtValue::String("minecraft:white_carpet".into()),
    );
    let mut legacy = NbtCompound::default();
    legacy.insert("DecorItem".into(), NbtValue::Compound(carpet.clone()));
    let llama_1_20 = set.resolve(&entity("minecraft:llama", legacy), 3465);
    assert_eq!(llama_1_20.textures[1].path, "entity/llama/decor/white");
    let mut equipment = NbtCompound::default();
    equipment.insert("body".into(), NbtValue::Compound(carpet));
    let mut modern = NbtCompound::default();
    modern.insert("equipment".into(), NbtValue::Compound(equipment));
    let llama_26_2 = set.resolve(&entity("minecraft:llama", modern), 4903);
    assert_eq!(
        llama_26_2.textures[1].path,
        "entity/equipment/llama_body/white"
    );
}

#[test]
fn legacy_baby_and_personality_textures_resolve_to_existing_sprites() {
    let set = set();
    let baby = |id: &str, version| {
        let mut data = NbtCompound::default();
        data.insert("Age".to_string(), NbtValue::Int(-1));
        set.resolve(&entity(id, data), version)
    };

    for (id, path_1_20, path_1_21_11) in [
        (
            "minecraft:cow",
            "entity/cow/cow",
            "entity/cow/temperate_cow",
        ),
        (
            "minecraft:pig",
            "entity/pig/pig",
            "entity/pig/temperate_pig",
        ),
        (
            "minecraft:chicken",
            "entity/chicken",
            "entity/chicken/temperate_chicken",
        ),
        (
            "minecraft:rabbit",
            "entity/rabbit/brown",
            "entity/rabbit/brown",
        ),
        ("minecraft:wolf", "entity/wolf/wolf", "entity/wolf/wolf"),
        ("minecraft:cat", "entity/cat/black", "entity/cat/black"),
    ] {
        assert_eq!(baby(id, 3465).textures[0].path, path_1_20, "{id} 1.20.1");
        assert_eq!(
            baby(id, 4671).textures[0].path,
            path_1_21_11,
            "{id} 1.21.11"
        );
    }

    let mut brown = NbtCompound::default();
    brown.insert(
        "MainGene".to_string(),
        NbtValue::String("brown".to_string()),
    );
    brown.insert(
        "HiddenGene".to_string(),
        NbtValue::String("brown".to_string()),
    );
    let panda_1_20 = set.resolve(&entity("minecraft:panda", brown.clone()), 3465);
    assert_eq!(panda_1_20.textures[0].path, "entity/panda/panda");
    let panda_1_21_11 = set.resolve(&entity("minecraft:panda", brown), 4671);
    assert_eq!(panda_1_21_11.textures[0].path, "entity/panda/brown_panda");
}

#[test]
fn experience_orb_texture_path_is_versioned() {
    let set = set();

    let legacy = set.resolve(
        &entity("minecraft:experience_orb", NbtCompound::default()),
        3465,
    );
    assert_eq!(legacy.textures[0].path, "entity/experience_orb");

    let current = set.resolve(
        &entity("minecraft:experience_orb", NbtCompound::default()),
        4903,
    );
    assert_eq!(current.textures[0].path, "entity/experience/experience_orb");
}

#[test]
fn armor_stand_uses_the_vanilla_armor_stand_texture() {
    let set = set();

    let full = set.resolve(
        &entity("minecraft:armor_stand", NbtCompound::default()),
        4903,
    );
    assert_eq!(full.textures[0].path, "entity/armorstand/armorstand");

    let mut small = NbtCompound::default();
    small.insert("Small".to_string(), NbtValue::Byte(1));
    let small = set.resolve(&entity("minecraft:armor_stand", small), 4903);
    assert_eq!(small.textures[0].path, "entity/armorstand/armorstand");
}

#[test]
fn boats_and_chest_boats_select_their_wood_textures() {
    let set = set();
    let boats = [
        ("acacia_boat", "acacia"),
        ("birch_boat", "birch"),
        ("cherry_boat", "cherry"),
        ("dark_oak_boat", "dark_oak"),
        ("jungle_boat", "jungle"),
        ("mangrove_boat", "mangrove"),
        ("oak_boat", "oak"),
        ("pale_oak_boat", "pale_oak"),
        ("spruce_boat", "spruce"),
        ("bamboo_raft", "bamboo"),
    ];
    for (entity_id, texture) in boats {
        let material = set.resolve(
            &entity(&format!("minecraft:{entity_id}"), NbtCompound::default()),
            4903,
        );
        assert_eq!(
            material.textures[0].path,
            format!("entity/boat/{texture}"),
            "{entity_id}"
        );
    }

    let chest_boats = [
        ("acacia_chest_boat", "acacia"),
        ("birch_chest_boat", "birch"),
        ("cherry_chest_boat", "cherry"),
        ("dark_oak_chest_boat", "dark_oak"),
        ("jungle_chest_boat", "jungle"),
        ("mangrove_chest_boat", "mangrove"),
        ("oak_chest_boat", "oak"),
        ("pale_oak_chest_boat", "pale_oak"),
        ("spruce_chest_boat", "spruce"),
        ("bamboo_chest_raft", "bamboo"),
    ];
    for (entity_id, texture) in chest_boats {
        let material = set.resolve(
            &entity(&format!("minecraft:{entity_id}"), NbtCompound::default()),
            4903,
        );
        assert_eq!(
            material.textures[0].path,
            format!("entity/chest_boat/{texture}"),
            "{entity_id}"
        );
    }
}

#[test]
fn minecarts_use_the_vanilla_minecart_texture() {
    let set = set();
    for entity_id in [
        "minecart",
        "chest_minecart",
        "furnace_minecart",
        "tnt_minecart",
        "hopper_minecart",
        "spawner_minecart",
        "command_block_minecart",
    ] {
        let material = set.resolve(
            &entity(&format!("minecraft:{entity_id}"), NbtCompound::default()),
            4903,
        );
        assert_eq!(
            material.textures[0].path, "entity/minecart/minecart",
            "{entity_id}"
        );
    }
}

#[test]
fn projectiles_use_their_vanilla_textures() {
    let set = set();

    let arrow = set.resolve(&entity("minecraft:arrow", NbtCompound::default()), 4903);
    assert_eq!(arrow.textures[0].path, "entity/projectiles/arrow");

    let spectral = set.resolve(
        &entity("minecraft:spectral_arrow", NbtCompound::default()),
        4903,
    );
    assert_eq!(
        spectral.textures[0].path,
        "entity/projectiles/arrow_spectral"
    );

    let trident = set.resolve(&entity("minecraft:trident", NbtCompound::default()), 4903);
    assert_eq!(trident.textures[0].path, "entity/trident/trident");

    let fangs = set.resolve(
        &entity("minecraft:evoker_fangs", NbtCompound::default()),
        4903,
    );
    assert_eq!(fangs.textures[0].path, "entity/illager/evoker_fangs");
}

#[test]
fn wither_skull_dangerous_variant_uses_the_invulnerable_texture() {
    let set = set();

    let normal = set.resolve(
        &entity("minecraft:wither_skull", NbtCompound::default()),
        4903,
    );
    assert_eq!(normal.textures[0].path, "entity/wither/wither");

    let mut data = NbtCompound::default();
    data.insert("dangerous".to_string(), NbtValue::Byte(1));
    let dangerous = set.resolve(&entity("minecraft:wither_skull", data), 4903);
    assert_eq!(
        dangerous.textures[0].path,
        "entity/wither/wither_invulnerable"
    );
}

#[test]
fn billboard_misc_entities_resolve_their_entity_textures() {
    let set = set();

    let dragon = set.resolve(
        &entity("minecraft:dragon_fireball", NbtCompound::default()),
        4903,
    );
    assert_eq!(
        dragon.textures[0].path,
        "entity/enderdragon/dragon_fireball"
    );

    let hook = set.resolve(
        &entity("minecraft:fishing_bobber", NbtCompound::default()),
        4903,
    );
    assert_eq!(hook.textures[0].path, "entity/fishing/fishing_hook");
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

fn write_payload_pack(root: &Path, names: &[&str]) {
    for name in names {
        let block_name = name.strip_prefix("minecraft:").unwrap_or(name);
        fs::create_dir_all(root.join("assets/minecraft/blockstates")).unwrap();
        fs::write(
            root.join(format!("assets/minecraft/blockstates/{block_name}.json")),
            r#"{"variants":{"":{"model":"minecraft:block/test_payload"}}}"#,
        )
        .unwrap();
        fs::create_dir_all(root.join("assets/minecraft/models/block")).unwrap();
        fs::write(
            root.join("assets/minecraft/models/block/test_payload.json"),
            r##"{
                "textures": {"all": "block/test_payload"},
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
        )
        .unwrap();
        write_texture(&root.join("assets/minecraft/textures/block/test_payload.png"));
    }
}

fn parse_state(raw: &str) -> BlockStateKey {
    let (name, rest) = raw.split_once('[').unwrap_or((raw, ""));
    let mut properties = BTreeMap::new();
    for entry in rest
        .trim_end_matches(']')
        .split(',')
        .filter(|entry| !entry.is_empty())
    {
        let (key, value) = entry.split_once('=').unwrap();
        properties.insert(key.to_string(), value.to_string());
    }
    BlockStateKey::new(name.to_string(), properties)
}

#[test]
fn payload_minecart_default_states_resolve_real_block_models() {
    let cases = [
        (
            "chest_minecart",
            "minecraft:chest[facing=north,type=single,waterlogged=false]",
        ),
        (
            "furnace_minecart",
            "minecraft:furnace[facing=north,lit=false]",
        ),
        (
            "hopper_minecart",
            "minecraft:hopper[enabled=true,facing=down]",
        ),
        ("tnt_minecart", "minecraft:tnt[unstable=false]"),
        ("spawner_minecart", "minecraft:spawner"),
        (
            "command_block_minecart",
            "minecraft:command_block[conditional=false,facing=north]",
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    write_payload_pack(
        dir.path(),
        &cases.map(|(_, state)| state.split('[').next().unwrap()),
    );
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let states = cases.map(|(_, state)| parse_state(state));
    let snapshot = materials.snapshot(states.clone());

    let catalog = EntityCatalog::builtin().unwrap();
    let entity_materials = EntityMaterialSet::open_with_catalog(
        {
            let mut source = AssetSource::new();
            source.add_dir(dir.path()).unwrap();
            source
        },
        catalog,
    );
    for (index, (entity_id, default_state)) in cases.iter().enumerate() {
        let resolved = catalog.resolve(
            &entity(&format!("minecraft:{entity_id}"), NbtCompound::default()),
            4903,
        );
        let material = entity_materials.resolve(
            &entity(&format!("minecraft:{entity_id}"), NbtCompound::default()),
            4903,
        );
        assert_eq!(material.kind, EntityMaterialKind::Parts, "{entity_id}");
        assert_eq!(
            material.textures[0].path, "entity/minecart/minecart",
            "{entity_id}"
        );

        match &resolved.variant.model {
            VariantModel::Parts(parts) => {
                let attachment = &parts.attachments[0];
                assert_eq!(attachment.kind, AttachmentKind::Block);
                assert_eq!(
                    attachment.default_state.as_deref(),
                    Some(*default_state),
                    "{entity_id}"
                );
            }
            _ => panic!("expected parts variant for {entity_id}"),
        }

        let state = &states[index];
        assert!(snapshot.contains(state), "{entity_id} default state");
        assert_eq!(
            snapshot.info_for(state).map(|info| info.kind),
            Some(MaterialKind::PackModel),
            "{entity_id} default block model"
        );
        assert_eq!(
            snapshot.resolve(state).model.quads.len(),
            6,
            "{entity_id} default block has six faces"
        );
    }
}

#[test]
#[ignore = "requires MINECRAFT_CLIENT_JAR"]
fn payload_default_states_resolve_in_the_26_2_jar() {
    let path = std::env::var("MINECRAFT_CLIENT_JAR").expect("MINECRAFT_CLIENT_JAR");
    let mut source = AssetSource::new();
    source.add_jar(Path::new(&path)).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let states = [
        "minecraft:chest[facing=north,type=single,waterlogged=false]",
        "minecraft:furnace[facing=north,lit=false]",
        "minecraft:hopper[enabled=true,facing=down]",
        "minecraft:tnt[unstable=false]",
        "minecraft:spawner",
        "minecraft:command_block[conditional=false,facing=north]",
    ]
    .map(parse_state);
    let snapshot = materials.snapshot(states.clone());
    for state in &states {
        assert!(
            snapshot.contains(state),
            "{} is missing from the snapshot",
            state.name
        );
        assert!(
            !snapshot.resolve(state).model.quads.is_empty(),
            "{} resolved no quads",
            state.name
        );
        assert!(
            snapshot.info_for(state).is_some(),
            "{} has no material info",
            state.name
        );
    }
}

#[test]
fn glow_item_frame_resolves_an_item_material_without_entity_textures() {
    let set = set();
    let material = set.resolve(
        &entity("minecraft:glow_item_frame", NbtCompound::default()),
        4903,
    );
    assert_eq!(material.kind, EntityMaterialKind::Item);
    assert!(material.textures.is_empty());
}

#[test]
fn legacy_boat_and_potion_entities_resolve_at_1_20_1() {
    let set = set();

    let mut data = NbtCompound::default();
    data.insert("Type".to_string(), NbtValue::String("spruce".to_string()));
    let boat = set.resolve(&entity("minecraft:boat", data.clone()), 3465);
    assert_eq!(boat.textures[0].path, "entity/boat/spruce");

    data.insert("Type".to_string(), NbtValue::String("cherry".to_string()));
    let chest_boat = set.resolve(&entity("minecraft:chest_boat", data.clone()), 3465);
    assert_eq!(chest_boat.textures[0].path, "entity/chest_boat/cherry");

    data.insert("Type".to_string(), NbtValue::String("bamboo".to_string()));
    let raft = set.resolve(&entity("minecraft:boat", data.clone()), 3465);
    assert_eq!(raft.textures[0].path, "entity/boat/bamboo");
    let chest_raft = set.resolve(&entity("minecraft:chest_boat", data), 3465);
    assert_eq!(chest_raft.textures[0].path, "entity/chest_boat/bamboo");

    let mut stack = NbtCompound::default();
    stack.insert(
        "id".to_string(),
        NbtValue::String("minecraft:lingering_potion".to_string()),
    );
    stack.insert("Count".to_string(), NbtValue::Byte(1));
    let mut data = NbtCompound::default();
    data.insert("Item".to_string(), NbtValue::Compound(stack));
    let potion = set.resolve(&entity("minecraft:potion", data), 3465);
    assert_eq!(potion.kind, EntityMaterialKind::Item);
    assert!(potion.textures.is_empty());
}

#[test]
fn painting_variant_selects_motive_and_size_at_1_20_1() {
    let set = set();
    let mut data = NbtCompound::default();
    data.insert(
        "variant".to_string(),
        NbtValue::String("minecraft:wanderer".to_string()),
    );
    let material = set.resolve(&entity("minecraft:painting", data), 3465);
    assert_eq!(
        material.kind,
        EntityMaterialKind::Painting {
            width: 1,
            height: 2
        }
    );
    assert_eq!(material.textures[0].path, "painting/wanderer");
}

#[test]
fn thrown_projectiles_have_no_entity_texture_slots() {
    let set = set();
    for entity_id in [
        "snowball",
        "egg",
        "ender_pearl",
        "eye_of_ender",
        "experience_bottle",
        "splash_potion",
        "lingering_potion",
        "fireball",
        "small_fireball",
        "firework_rocket",
    ] {
        let material = set.resolve(
            &entity(&format!("minecraft:{entity_id}"), NbtCompound::default()),
            4903,
        );
        assert!(
            material.textures.is_empty(),
            "{entity_id} renders an item stack, not an entity texture"
        );
    }
}
