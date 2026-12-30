use blockscope_entity::EntityCatalog;
use blockscope_material::{
    AssetSource, EntityMaterialKind, EntityMaterialSet, EntitySnapshot, key_for,
};
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use serde_json::json;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;
use std::sync::Arc;

fn write_texture(root: &Path, path: &str, color: [u8; 4]) {
    let path = root
        .join("assets/minecraft/textures")
        .join(path)
        .with_extension("png");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for _ in 0..16 * 16 {
        rgba.extend_from_slice(&color);
    }
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&rgba).unwrap();
    writer.finish().unwrap();
}

fn catalog() -> &'static EntityCatalog {
    let versions = json!({
        "schemaVersion": 1,
        "versions": [{ "label": "1.20", "dataVersion": 3463 }]
    })
    .to_string();

    let models = json!({
        "schemaVersion": 1,
        "families": [
            {
                "id": "test_model",
                "textureSize": [16, 16],
                "parts": [
                    {
                        "name": "body",
                        "boxes": [
                            { "from": [0, 0, 0], "to": [8, 16, 8], "uv": [0, 0], "texture": 0 },
                            { "from": [8, 0, 0], "to": [16, 16, 8], "uv": [0, 0], "texture": 1 }
                        ]
                    }
                ],
                "reviewed": false,
                "sourceVersion": "1.20"
            },
            {
                "id": "test_model_single",
                "textureSize": [16, 16],
                "parts": [
                    {
                        "name": "body",
                        "boxes": [
                            { "from": [0, 0, 0], "to": [16, 16, 16], "uv": [0, 0], "texture": 0 }
                        ]
                    }
                ],
                "reviewed": false,
                "sourceVersion": "1.20"
            },
            {
                "id": "test_selector_model",
                "textureSize": [16, 16],
                "parts": [
                    {
                        "name": "body",
                        "boxes": [
                            { "from": [0, 0, 0], "to": [4, 4, 4], "uv": [0, 0], "texture": 0 },
                            { "from": [4, 0, 0], "to": [8, 4, 4], "uv": [0, 0], "texture": 1 },
                            { "from": [8, 0, 0], "to": [12, 4, 4], "uv": [0, 0], "texture": 2 }
                        ]
                    }
                ],
                "reviewed": false,
                "sourceVersion": "1.20"
            }
        ]
    })
    .to_string();

    let entities = json!({
        "schemaVersion": 1,
        "entities": [
            {
                "id": "minecraft:test_parts",
                "versions": { "min": 0, "max": null },
                "category": "misc",
                "dimensions": { "width": 1.0, "height": 1.0 },
                "defaultVariant": "default",
                "variants": [{
                    "id": "default",
                    "model": {
                        "kind": "parts",
                        "family": "test_model",
                        "textures": ["entity/test_a", "entity/test_b"],
                        "textureTints": [null, { "kind": "dye", "path": "Color" }]
                    },
                    "reviewed": false,
                    "sourceVersion": "1.20"
                }]
            },
            {
                "id": "minecraft:test_parts_missing",
                "versions": { "min": 0, "max": null },
                "category": "misc",
                "dimensions": { "width": 1.0, "height": 1.0 },
                "defaultVariant": "default",
                "variants": [{
                    "id": "default",
                    "model": {
                        "kind": "parts",
                        "family": "test_model_single",
                        "textures": ["entity/missing"]
                    },
                    "reviewed": false,
                    "sourceVersion": "1.20"
                }]
            },
            {
                "id": "minecraft:test_selector",
                "versions": { "min": 0, "max": null },
                "category": "misc",
                "dimensions": { "width": 1.0, "height": 1.0 },
                "defaultVariant": "default",
                "variants": [{
                    "id": "default",
                    "model": {
                        "kind": "parts",
                        "family": "test_selector_model",
                        "textures": [
                            "entity/selector/plains",
                            "entity/selector/farmer",
                            "entity/selector/level_stone"
                        ],
                        "textureSelectors": [
                            {
                                "slot": 0,
                                "source": "VillagerData.type",
                                "cases": {
                                    "desert": "entity/selector/desert",
                                    "plains": "entity/selector/plains"
                                },
                                "default": "entity/selector/plains"
                            },
                            {
                                "slot": 1,
                                "source": "VillagerData.profession",
                                "cases": {
                                    "farmer": "entity/selector/farmer",
                                    "librarian": "entity/selector/librarian"
                                },
                                "default": "entity/selector/nitwit"
                            },
                            {
                                "slot": 2,
                                "source": "VillagerData.level",
                                "cases": {
                                    "1": "entity/selector/level_stone",
                                    "2": "entity/selector/level_iron"
                                }
                            }
                        ]
                    },
                    "reviewed": false,
                    "sourceVersion": "1.20"
                }]
            },
            {
                "id": "minecraft:test_painting",
                "versions": { "min": 0, "max": null },
                "category": "misc",
                "dimensions": { "width": 1.0, "height": 1.0 },
                "defaultVariant": "default",
                "variants": [{
                    "id": "default",
                    "model": {
                        "kind": "painting",
                        "motive": "Motive",
                        "defaultMotive": "kebab",
                        "motives": {
                            "kebab": { "texture": "painting/kebab", "width": 1, "height": 1 },
                            "wanderer": { "texture": "painting/wanderer", "width": 1, "height": 2 }
                        }
                    },
                    "reviewed": false,
                    "sourceVersion": "1.20"
                }]
            },
            {
                "id": "minecraft:test_billboard",
                "versions": { "min": 0, "max": null },
                "category": "misc",
                "dimensions": { "width": 0.5, "height": 0.5 },
                "defaultVariant": "default",
                "variants": [{
                    "id": "default",
                    "model": {
                        "kind": "billboard",
                        "texture": "entity/orb",
                        "size": [0.5, 0.5],
                        "tint": { "kind": "fixed", "color": "FF0000" }
                    },
                    "reviewed": false,
                    "sourceVersion": "1.20"
                }]
            },
            {
                "id": "minecraft:test_block",
                "versions": { "min": 0, "max": null },
                "category": "misc",
                "dimensions": { "width": 1.0, "height": 1.0 },
                "defaultVariant": "default",
                "variants": [{
                    "id": "default",
                    "model": { "kind": "block", "state": "BlockState" },
                    "reviewed": false,
                    "sourceVersion": "1.20"
                }]
            },
            {
                "id": "minecraft:test_item",
                "versions": { "min": 0, "max": null },
                "category": "misc",
                "dimensions": { "width": 1.0, "height": 1.0 },
                "defaultVariant": "default",
                "variants": [{
                    "id": "default",
                    "model": { "kind": "item", "stack": "Item" },
                    "reviewed": false,
                    "sourceVersion": "1.20"
                }]
            },
            {
                "id": "minecraft:test_display",
                "versions": { "min": 0, "max": null },
                "category": "misc",
                "dimensions": { "width": 0.0, "height": 0.0 },
                "defaultVariant": "default",
                "variants": [{
                    "id": "default",
                    "model": {
                        "kind": "display",
                        "displayKind": "block",
                        "source": "block_state",
                        "transform": "transformation"
                    },
                    "reviewed": false,
                    "sourceVersion": "1.20"
                }]
            },
            {
                "id": "minecraft:test_special",
                "versions": { "min": 0, "max": null },
                "category": "misc",
                "dimensions": { "width": 1.0, "height": 1.0 },
                "defaultVariant": "default",
                "variants": [{
                    "id": "default",
                    "model": { "kind": "special", "handler": "test_handler" },
                    "reviewed": false,
                    "sourceVersion": "1.20"
                }]
            }
        ]
    })
    .to_string();

    Box::leak(Box::new(
        EntityCatalog::from_json(&versions, &[&entities], &[&models]).unwrap(),
    ))
}

fn source() -> (tempfile::TempDir, AssetSource) {
    let dir = tempfile::tempdir().unwrap();
    write_texture(dir.path(), "entity/test_a", [255, 0, 0, 255]);
    write_texture(dir.path(), "entity/test_b", [0, 255, 0, 128]);
    write_texture(dir.path(), "painting/kebab", [255, 255, 0, 255]);
    write_texture(dir.path(), "painting/wanderer", [255, 128, 0, 255]);
    write_texture(dir.path(), "entity/orb", [255, 0, 255, 255]);
    for (name, color) in [
        ("plains", [0, 255, 0, 255]),
        ("desert", [255, 255, 0, 255]),
        ("farmer", [0, 0, 255, 255]),
        ("librarian", [255, 0, 0, 255]),
        ("nitwit", [128, 128, 128, 255]),
        ("level_stone", [64, 64, 64, 255]),
        ("level_iron", [192, 192, 192, 255]),
    ] {
        write_texture(dir.path(), &format!("entity/selector/{name}"), color);
    }

    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    (dir, source)
}

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0],
        motion: None,
        data,
    }
}

fn metadata() -> SceneMetadata {
    SceneMetadata {
        litematic_version: 7,
        minecraft_data_version: 3700,
        ..Default::default()
    }
}

fn region(entities: Vec<Entity>) -> Region {
    Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: 3700,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities,
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    }
}

fn scene(entities: Vec<Entity>) -> Scene {
    Scene::new(metadata(), vec![region(entities)], Vec::new()).unwrap()
}

#[test]
fn minecart_uses_the_sheet_available_in_the_pack() {
    for (version, sheet) in [
        (3463, "entity/minecart/minecart"),
        (5023, "entity/minecart"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        write_texture(dir.path(), sheet, [12, 34, 56, 255]);
        let mut source = AssetSource::new();
        source.add_dir(dir.path()).unwrap();
        let set = EntityMaterialSet::open(source).unwrap();
        let cart = entity("minecraft:minecart", NbtCompound::default());
        let material = set.resolve(&cart, version);
        assert!(material.textures[0].texture.is_some(), "{sheet}");
        assert!(set.textures().missing_paths().is_empty());
    }
}

#[test]
fn old_armor_stand_can_use_the_renamed_sheet() {
    let dir = tempfile::tempdir().unwrap();
    write_texture(
        dir.path(),
        "entity/armorstand/armorstand",
        [12, 34, 56, 255],
    );
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let set = EntityMaterialSet::open(source).unwrap();
    let stand = entity("minecraft:armor_stand", NbtCompound::default());
    let material = set.resolve(&stand, 3465);
    assert!(material.textures[0].texture.is_some());
    assert!(set.textures().missing_paths().is_empty());
}

#[test]
fn resolves_parts_textures_and_per_texture_tints() {
    let (_dir, source) = source();
    let set = EntityMaterialSet::open_with_catalog(source, catalog());
    let mut data = NbtCompound::default();
    data.insert("Color".to_string(), NbtValue::Byte(14));

    let material = set.resolve(&entity("minecraft:test_parts", data), 3700);

    assert_eq!(material.kind, EntityMaterialKind::Parts);
    assert_eq!(material.textures.len(), 2);
    assert_eq!(material.textures[0].path, "entity/test_a");
    assert!(material.textures[0].texture.is_some());
    assert_eq!(material.textures[0].tint, Rgba::WHITE);
    assert!(!material.textures[0].transparent);
    assert_eq!(material.textures[1].tint, Rgba::rgb(0xA1, 0x27, 0x22));
    assert!(material.textures[1].transparent);
    assert!(!material.textures[1].missing);
}

#[test]
fn missing_known_texture_uses_neutral_gray() {
    let (_dir, source) = source();
    let set = EntityMaterialSet::open_with_catalog(source, catalog());

    let material = set.resolve(
        &entity("minecraft:test_parts_missing", NbtCompound::default()),
        3700,
    );

    assert_eq!(material.fallback_color, Rgba::rgb(0x9E, 0x9E, 0x9E));
    assert!(material.textures[0].missing);
    assert!(material.textures[0].texture.is_none());
    assert_eq!(set.diagnostics().missing_textures, 1);
}

#[test]
fn unknown_entity_uses_magenta_fallback() {
    let (_dir, source) = source();
    let set = EntityMaterialSet::open_with_catalog(source, catalog());

    let material = set.resolve(&entity("example:unknown", NbtCompound::default()), 3700);

    assert!(!material.known);
    assert_eq!(material.fallback_color, Rgba::MAGENTA);
    assert_eq!(set.diagnostics().fallback_materials, 1);
}

#[test]
fn resolves_painting_motive_and_size() {
    let (_dir, source) = source();
    let set = EntityMaterialSet::open_with_catalog(source, catalog());
    let mut data = NbtCompound::default();
    data.insert(
        "Motive".to_string(),
        NbtValue::String("minecraft:wanderer".to_string()),
    );

    let material = set.resolve(&entity("minecraft:test_painting", data), 3700);

    assert_eq!(
        material.kind,
        EntityMaterialKind::Painting {
            width: 1,
            height: 2
        }
    );
    assert_eq!(material.textures[0].path, "painting/wanderer");
    assert!(material.textures[0].texture.is_some());
}

#[test]
fn missing_painting_motive_falls_back_to_default() {
    let (_dir, source) = source();
    let set = EntityMaterialSet::open_with_catalog(source, catalog());
    let mut data = NbtCompound::default();
    data.insert(
        "Motive".to_string(),
        NbtValue::String("minecraft:missing".to_string()),
    );

    let material = set.resolve(&entity("minecraft:test_painting", data), 3700);

    assert_eq!(
        material.kind,
        EntityMaterialKind::Painting {
            width: 1,
            height: 1
        }
    );
    assert_eq!(material.textures[0].path, "painting/kebab");
}

#[test]
fn resolves_billboard() {
    let (_dir, source) = source();
    let set = EntityMaterialSet::open_with_catalog(source, catalog());

    let billboard = set.resolve(
        &entity("minecraft:test_billboard", NbtCompound::default()),
        3700,
    );
    assert_eq!(
        billboard.kind,
        EntityMaterialKind::Billboard {
            width: 0.5,
            height: 0.5
        }
    );
    assert_eq!(billboard.textures[0].tint, Rgba::rgb(0xFF, 0, 0));
}

#[test]
fn non_texture_kinds_have_no_slots() {
    let (_dir, source) = source();
    let set = EntityMaterialSet::open_with_catalog(source, catalog());

    for (id, expected) in [
        ("minecraft:test_block", EntityMaterialKind::Block),
        ("minecraft:test_item", EntityMaterialKind::Item),
        ("minecraft:test_display", EntityMaterialKind::Display),
        ("minecraft:test_special", EntityMaterialKind::Special),
    ] {
        let material = set.resolve(&entity(id, NbtCompound::default()), 3700);
        assert_eq!(material.kind, expected);
        assert!(material.textures.is_empty());
    }
}

#[test]
fn snapshot_is_send_sync_and_reusable() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<EntitySnapshot>();

    let (_dir, source) = source();
    let set = EntityMaterialSet::open_with_catalog(source, catalog());
    let test_entity = entity("minecraft:test_parts", NbtCompound::default());
    let scene = scene(vec![test_entity.clone()]);
    let snapshot = Arc::new(set.snapshot(&scene));

    assert!(snapshot.resolve(&test_entity, 3700).is_some());
    assert!(snapshot.resolve(&test_entity, 3700).is_some());
    assert!(snapshot.textures().len() >= 2);

    let mut threads = Vec::new();
    for _ in 0..4 {
        let snapshot = Arc::clone(&snapshot);
        let entity = test_entity.clone();
        threads.push(std::thread::spawn(move || {
            assert!(snapshot.resolve(&entity, 3700).is_some());
        }));
    }
    for thread in threads {
        thread.join().unwrap();
    }
}

#[test]
fn snapshot_resolves_with_the_per_region_data_version() {
    let (_dir, source) = source();
    let set = EntityMaterialSet::open_with_catalog(source, catalog());
    let test_entity = entity("minecraft:test_parts", NbtCompound::default());
    let mut scene = scene(vec![test_entity.clone()]);
    // A region may carry its own `DataVersion`, and the mesh builder resolves
    // entities with that version. The snapshot has to be keyed the same way or
    // every entity in the region disappears from the mesh.
    scene.regions[0].data_version = 4903;

    let snapshot = set.snapshot(&scene);

    assert!(
        snapshot.resolve(&test_entity, 4903).is_some(),
        "the snapshot must answer for the version the mesh builder asks with"
    );
}

#[test]
fn report_counts_kinds() {
    let (_dir, source) = source();
    let set = EntityMaterialSet::open_with_catalog(source, catalog());
    let scene = scene(vec![
        entity("minecraft:test_parts", NbtCompound::default()),
        entity("minecraft:test_painting", NbtCompound::default()),
        entity("minecraft:test_billboard", NbtCompound::default()),
        entity("minecraft:test_block", NbtCompound::default()),
        entity("minecraft:test_item", NbtCompound::default()),
        entity("minecraft:test_display", NbtCompound::default()),
        entity("minecraft:test_special", NbtCompound::default()),
    ]);

    let report = set.report(&scene);

    assert_eq!(report.total_entities, 7);
    assert_eq!(report.parts, 1);
    assert_eq!(report.painting, 1);
    assert_eq!(report.billboard, 1);
    assert_eq!(report.block, 1);
    assert_eq!(report.item, 1);
    assert_eq!(report.display, 1);
    assert_eq!(report.special, 1);
    assert_eq!(report.textured, 3);
}

fn selector_entity(profession: &str, level: i32) -> Entity {
    let mut villager = NbtCompound::default();
    villager.insert("type".to_string(), NbtValue::String("plains".to_string()));
    villager.insert(
        "profession".to_string(),
        NbtValue::String(profession.to_string()),
    );
    villager.insert("level".to_string(), NbtValue::Int(level));
    let mut data = NbtCompound::default();
    data.insert("VillagerData".to_string(), NbtValue::Compound(villager));
    entity("minecraft:test_selector", data)
}

#[test]
fn texture_selectors_resolve_paths_and_optional_slots() {
    let (_dir, source) = source();
    let set = EntityMaterialSet::open_with_catalog(source, catalog());

    let farmer = selector_entity("farmer", 1);
    let material = set.resolve(&farmer, 3700);
    assert_eq!(material.textures[0].path, "entity/selector/plains");
    assert_eq!(material.textures[1].path, "entity/selector/farmer");
    assert_eq!(material.textures[2].path, "entity/selector/level_stone");
    assert!(
        material
            .textures
            .iter()
            .all(|texture| texture.texture.is_some())
    );
    assert!(!material.textures.iter().any(|texture| texture.optional));

    let librarian = selector_entity("librarian", 2);
    let material = set.resolve(&librarian, 3700);
    assert_eq!(material.textures[1].path, "entity/selector/librarian");
    assert_eq!(material.textures[2].path, "entity/selector/level_iron");

    let level_zero = selector_entity("farmer", 0);
    let material = set.resolve(&level_zero, 3700);
    assert_eq!(material.textures[2].path, "");
    assert!(material.textures[2].texture.is_none());
    assert!(material.textures[2].optional);
    assert!(!material.textures[2].missing);

    let unknown = selector_entity("mason", 1);
    let material = set.resolve(&unknown, 3700);
    assert_eq!(material.textures[1].path, "entity/selector/nitwit");

    let farmer_key = key_for(&catalog().resolve(&farmer, 3700), &farmer, 3700);
    let librarian_key = key_for(&catalog().resolve(&librarian, 3700), &librarian, 3700);
    let level_key = key_for(&catalog().resolve(&level_zero, 3700), &level_zero, 3700);
    assert_ne!(farmer_key, librarian_key);
    assert_ne!(farmer_key, level_key);
}
