use blockscope_entity::EntityCatalog;
use blockscope_entity_mesh::{EntityMeshInputs, SpecialEntityRegistry, build_entity_mesh};
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::path::Path;

#[test]
#[ignore = "requires MINECRAFT_CLIENT_JAR"]
fn builds_a_creeper_with_real_entity_textures() {
    let path = std::env::var("MINECRAFT_CLIENT_JAR").expect("MINECRAFT_CLIENT_JAR");
    let mut source = AssetSource::new();
    source.add_jar(Path::new(&path)).unwrap();
    let material_set =
        EntityMaterialSet::open_with_catalog(source, EntityCatalog::builtin().unwrap());
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: 4903,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities: vec![Entity {
            id: "minecraft:creeper".to_string(),
            local_pos: [8.0, 0.0, 8.0],
            rotation: [45.0, 0.0],
            motion: None,
            data: NbtCompound::default(),
        }],
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    let scene = Scene::new(
        SceneMetadata {
            litematic_version: 7,
            minecraft_data_version: 4903,
            ..Default::default()
        },
        vec![region],
        Vec::new(),
    )
    .unwrap();
    let snapshot = material_set.snapshot(&scene);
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
    assert!(mesh.statistics.quads > 0);
    assert_eq!(mesh.statistics.missing_textures, 0);
}

#[test]
#[ignore = "requires MINECRAFT_CLIENT_JAR"]
fn builds_every_humanoid_family_with_real_textures() {
    let path = std::env::var("MINECRAFT_CLIENT_JAR").expect("MINECRAFT_CLIENT_JAR");
    let mut source = AssetSource::new();
    source.add_jar(Path::new(&path)).unwrap();
    let material_set =
        EntityMaterialSet::open_with_catalog(source, EntityCatalog::builtin().unwrap());
    let specials = SpecialEntityRegistry::default();

    let villager_data = |baby: bool, level: i32| {
        let mut data = NbtCompound::default();
        if baby {
            data.insert("IsBaby".to_string(), NbtValue::Byte(1));
        }
        let mut villager = NbtCompound::default();
        villager.insert(
            "type".to_string(),
            NbtValue::String("minecraft:desert".to_string()),
        );
        villager.insert(
            "profession".to_string(),
            NbtValue::String("minecraft:librarian".to_string()),
        );
        villager.insert("level".to_string(), NbtValue::Int(level));
        data.insert("VillagerData".to_string(), NbtValue::Compound(villager));
        data
    };

    let animal_variant = |variant: &str, baby: bool| {
        let mut data = NbtCompound::default();
        if baby {
            data.insert("IsBaby".to_string(), NbtValue::Byte(1));
        }
        data.insert(
            "variant".to_string(),
            NbtValue::String(format!("minecraft:{variant}")),
        );
        data
    };
    let sheep_data = |baby: bool, sheared: bool, color: i8| {
        let mut data = NbtCompound::default();
        if baby {
            data.insert("IsBaby".to_string(), NbtValue::Byte(1));
        }
        if sheared {
            data.insert("Sheared".to_string(), NbtValue::Byte(1));
        }
        data.insert("Color".to_string(), NbtValue::Byte(color));
        data
    };
    let horse_data = |variant: i32, baby: bool| {
        let mut data = NbtCompound::default();
        if baby {
            data.insert("IsBaby".to_string(), NbtValue::Byte(1));
        }
        data.insert("Variant".to_string(), NbtValue::Int(variant));
        data
    };
    let mut charged_creeper = NbtCompound::default();
    charged_creeper.insert("powered".to_string(), NbtValue::Byte(1));

    for (entity_id, data) in [
        ("minecraft:zombie", NbtCompound::default()),
        ("minecraft:husk", NbtCompound::default()),
        ("minecraft:drowned", NbtCompound::default()),
        ("minecraft:zombified_piglin", NbtCompound::default()),
        ("minecraft:skeleton", NbtCompound::default()),
        ("minecraft:stray", NbtCompound::default()),
        ("minecraft:bogged", NbtCompound::default()),
        ("minecraft:parched", NbtCompound::default()),
        ("minecraft:wither_skeleton", NbtCompound::default()),
        ("minecraft:villager", villager_data(false, 3)),
        ("minecraft:villager", villager_data(true, 0)),
        ("minecraft:zombie_villager", villager_data(false, 3)),
        ("minecraft:zombie_villager", villager_data(true, 0)),
        ("minecraft:wandering_trader", NbtCompound::default()),
        ("minecraft:pillager", NbtCompound::default()),
        ("minecraft:vindicator", NbtCompound::default()),
        ("minecraft:evoker", NbtCompound::default()),
        ("minecraft:illusioner", NbtCompound::default()),
        ("minecraft:witch", NbtCompound::default()),
        ("minecraft:piglin", NbtCompound::default()),
        ("minecraft:piglin_brute", NbtCompound::default()),
        ("minecraft:giant", NbtCompound::default()),
        ("minecraft:mannequin", NbtCompound::default()),
        ("minecraft:cow", animal_variant("temperate", false)),
        ("minecraft:cow", animal_variant("cold", false)),
        ("minecraft:cow", animal_variant("warm", true)),
        ("minecraft:pig", animal_variant("cold", false)),
        ("minecraft:pig", animal_variant("warm", true)),
        ("minecraft:chicken", animal_variant("cold", false)),
        ("minecraft:chicken", animal_variant("warm", true)),
        ("minecraft:sheep", sheep_data(false, false, 14)),
        ("minecraft:sheep", sheep_data(false, true, 14)),
        ("minecraft:sheep", sheep_data(true, false, 14)),
        ("minecraft:horse", horse_data(2, false)),
        ("minecraft:horse", horse_data(6, true)),
        ("minecraft:creeper", charged_creeper),
        ("minecraft:spider", NbtCompound::default()),
        ("minecraft:cave_spider", NbtCompound::default()),
        ("minecraft:enderman", NbtCompound::default()),
    ] {
        let region = Region {
            name: "main".to_string(),
            origin: [0, 0, 0],
            size: [1, 1, 1],
            data_version: 4903,
            palette: vec![BlockStateKey::simple("minecraft:air")],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            block_entities: Vec::new(),
            entities: vec![Entity {
                id: entity_id.to_string(),
                local_pos: [8.0, 8.0, 8.0],
                rotation: [0.0, 0.0],
                motion: None,
                data,
            }],
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        };
        let scene = Scene::new(
            SceneMetadata {
                litematic_version: 7,
                minecraft_data_version: 4903,
                ..Default::default()
            },
            vec![region],
            Vec::new(),
        )
        .unwrap();
        let snapshot = material_set.snapshot(&scene);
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
        assert_eq!(mesh.statistics.by_kind.parts, 1, "{entity_id}");
        assert!(mesh.statistics.quads > 0, "{entity_id}");
        assert_eq!(mesh.statistics.missing_textures, 0, "{entity_id}");
    }
}
