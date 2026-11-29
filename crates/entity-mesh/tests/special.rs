use blockscope_entity::EntityCatalog;
use blockscope_entity_mesh::{
    EntityMeshInputs, EntityQuad, SpecialEntityContext, SpecialEntityHandler,
    SpecialEntityRegistry, Transform, build_entity_mesh,
};
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_mesh::{RenderLayer, Rgba};
use blockscope_nbt::NbtCompound;
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use serde_json::json;

struct TestHandler;

impl SpecialEntityHandler for TestHandler {
    fn build(&self, _context: &SpecialEntityContext<'_>) -> Vec<EntityQuad> {
        vec![EntityQuad::new(
            [
                [-8.0, 0.0, 0.0],
                [8.0, 0.0, 0.0],
                [8.0, 16.0, 0.0],
                [-8.0, 16.0, 0.0],
            ],
            [0.0, 0.0, 1.0],
            [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            blockscope_mesh::NO_TEXTURE,
            Rgba::rgb(1, 2, 3),
            RenderLayer::Opaque,
            false,
        )]
    }
}

fn catalog() -> &'static EntityCatalog {
    let versions = json!({
        "schemaVersion": 1,
        "versions": [{ "label": "1.20", "dataVersion": 3700 }]
    })
    .to_string();
    let models = json!({"schemaVersion": 1, "families": []}).to_string();
    let entities = json!({
        "schemaVersion": 1,
        "entities": [{
            "id": "minecraft:test_special",
            "versions": { "min": 0, "max": null },
            "category": "misc",
            "dimensions": { "width": 1.0, "height": 2.0 },
            "defaultVariant": "default",
            "variants": [{
                "id": "default",
                "model": { "kind": "special", "handler": "test" },
                "reviewed": false,
                "sourceVersion": "1.20"
            }]
        }]
    })
    .to_string();
    Box::leak(Box::new(
        EntityCatalog::from_json(&versions, &[&entities], &[&models]).unwrap(),
    ))
}

fn scene() -> Scene {
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [1, 1, 1],
        data_version: 3700,
        palette: vec![BlockStateKey::simple("minecraft:air")],
        states: PackedIndices::new(1, vec![0], 1).unwrap(),
        block_entities: Vec::new(),
        entities: vec![Entity {
            id: "minecraft:test_special".to_string(),
            local_pos: [8.0, 0.0, 8.0],
            rotation: [0.0, 0.0],
            motion: None,
            data: NbtCompound::default(),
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

fn build(registry: &SpecialEntityRegistry) -> blockscope_entity_mesh::EntityMesh {
    let dir = tempfile::tempdir().unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let scene = scene();
    let set = EntityMaterialSet::open_with_catalog(source, catalog());
    let snapshot = set.snapshot(&scene);
    build_entity_mesh(
        &scene,
        &EntityMeshInputs {
            materials: None,
            entities: &snapshot,
            items: None,
            text: None,
            specials: registry,
            limits: Default::default(),
        },
    )
    .unwrap()
}

#[test]
fn unregistered_special_uses_a_placeholder_box() {
    let registry = SpecialEntityRegistry::default();
    let mesh = build(&registry);
    assert_eq!(mesh.statistics.by_kind.special, 1);
    assert_eq!(mesh.statistics.missing_special_handlers, 1);
    assert_eq!(mesh.statistics.quads, 6);
    assert!(
        mesh.pages
            .iter()
            .flat_map(|page| &page.quads)
            .all(|quad| quad.color == Rgba::MAGENTA.to_array())
    );
}

#[test]
fn registered_special_handler_receives_context() {
    let mut registry = SpecialEntityRegistry::default();
    registry.register("test", TestHandler);
    let mesh = build(&registry);
    assert_eq!(mesh.statistics.missing_special_handlers, 0);
    assert_eq!(mesh.statistics.quads, 1);
    assert_eq!(mesh.pages[0].quads[0].color, Rgba::rgb(1, 2, 3).to_array());
    assert!(Transform::IDENTITY.is_identity());
}
