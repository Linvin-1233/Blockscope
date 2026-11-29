use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{
    BlockStateKey, Entity, Manifest, PackedIndices, Region, Scene, SceneMetadata, sha256,
};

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

fn entity(data: NbtCompound) -> Entity {
    Entity {
        id: "minecraft:armor_stand".to_string(),
        local_pos: [0.5, 0.0, 0.5],
        rotation: [90.0, 15.0],
        motion: Some([0.0, -0.0784, 0.0]),
        data,
    }
}

fn scene(entities: Vec<Entity>) -> Scene {
    Scene::new(metadata(), vec![region(entities)], Vec::new()).unwrap()
}

fn tagged_data(value: &str) -> NbtCompound {
    let mut data = NbtCompound::default();
    data.insert(
        "CustomName".to_string(),
        NbtValue::String(value.to_string()),
    );
    data
}

#[test]
fn entities_are_counted_in_statistics_and_manifest() {
    let scene = scene(vec![entity(tagged_data("first"))]);
    let manifest = Manifest::from_scene(&scene, sha256(b"input"), "0.5.0");

    assert_eq!(scene.statistics.entities, 1);
    assert_eq!(manifest.regions[0].entities, 1);
    assert_eq!(manifest.statistics.entities, 1);
}

#[test]
fn changing_entity_data_changes_the_scene_hash() {
    let left = scene(vec![entity(tagged_data("left"))]);
    let right = scene(vec![entity(tagged_data("right"))]);

    assert_ne!(left.scene_hash(), right.scene_hash());
}

#[test]
fn changing_entity_position_changes_the_scene_hash() {
    let mut moved = entity(tagged_data("same"));
    moved.local_pos = [1.5, 0.0, 0.5];

    assert_ne!(
        scene(vec![entity(tagged_data("same"))]).scene_hash(),
        scene(vec![moved]).scene_hash()
    );
}

#[test]
fn entity_free_scene_hash_is_unchanged() {
    assert_eq!(
        scene(Vec::new()).scene_hash().to_hex(),
        "86418c50334b64bd51c69ea1dba2d2ff32d0d821edf936961c82fde5602f8cd6"
    );
}

#[test]
fn heap_bytes_include_entity_nbt() {
    let without_entity = scene(Vec::new());
    let with_entity = scene(vec![entity(tagged_data("a long custom name payload"))]);

    assert!(with_entity.heap_bytes() > without_entity.heap_bytes());
}
