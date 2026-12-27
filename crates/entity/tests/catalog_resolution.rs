use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use serde_json::json;

fn entity(species: &str) -> Entity {
    Entity {
        id: format!("minecraft:{species}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: NbtCompound::default(),
    }
}

fn custom_catalog(species: &str, family: &str) -> EntityCatalog {
    let entities = json!({
        "schemaVersion": 1,
        "entities": [{
            "id": format!("minecraft:{species}"),
            "versions": {"min": 4189, "max": 4556},
            "category": "animal",
            "dimensions": {"width": 0.8, "height": 1.0},
            "defaultVariant": "default",
            "variants": [{
                "id": "default",
                "model": {
                    "kind": "parts",
                    "family": family,
                    "textures": ["example:entity/cartoon"],
                    "scale": 2.0
                },
                "reviewed": false,
                "sourceVersion": "custom"
            }]
        }]
    });
    let models = json!({
        "schemaVersion": 1,
        "families": [{
            "id": family,
            "textureSize": [16, 16],
            "reviewed": false,
            "sourceVersion": "custom",
            "parts": [{
                "name": "body",
                "boxes": [{"from": [1, 2, 3], "to": [4, 5, 6], "uv": [0, 0]}]
            }]
        }]
    });
    EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[&entities.to_string()],
        &[&models.to_string()],
    )
    .unwrap()
}

#[test]
fn builtin_ranges_only_verify_released_data_versions() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut verified_unknown_versions = Vec::new();
    for (species, unknown, released) in [
        ("fox", 4555, 4554),
        ("horse", 4555, 4554),
        ("bogged", 3838, 3837),
        ("pale_oak_boat", 4081, 4080),
        ("nautilus", 4672, 4671),
    ] {
        let entity = entity(species);
        let official = catalog.resolve(&entity, released);
        assert!(official.known && !official.version_fallback, "{species}");
        let unlisted = catalog.resolve(&entity, unknown);
        assert_eq!(unlisted.entity_type.id, entity.id);
        assert!(unlisted.known && !unlisted.variant_fallback, "{species}");
        if !unlisted.version_fallback {
            verified_unknown_versions.push((species, unknown));
        }
    }
    assert_eq!(verified_unknown_versions, []);
}

#[test]
fn custom_ranges_accept_unlisted_versions_between_their_bounds() {
    let catalog = custom_catalog("donkey", "my_cartoon");
    let donkey = entity("donkey");
    assert!(!catalog.resolve(&donkey, 4555).version_fallback);
    assert!(catalog.resolve(&donkey, 4557).version_fallback);
}

fn assert_custom_model(catalog: &EntityCatalog, entity: &Entity, version: i32, family_id: &str) {
    let resolved = catalog.resolve(entity, version);
    assert!(resolved.known && !resolved.version_fallback && !resolved.variant_fallback);
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("expected parts model");
    };
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("expected parts variant");
    };
    assert_eq!(parts.textures, ["example:entity/cartoon"]);
    assert_eq!(family.id, family_id);
    assert_eq!(family.texture_size, [16, 16]);
    assert_eq!(family.parts.len(), 1);
    assert_eq!(family.parts[0].name, "body");
    assert_eq!(family.parts[0].boxes[0].from, [1.0, 2.0, 3.0]);
    assert_eq!(resolved.pose.scale, 2.0);
    assert_eq!(parts.scale, 2.0);
}

#[test]
fn custom_donkey_retains_its_own_atlas_and_geometry() {
    let catalog = custom_catalog("donkey", "my_cartoon");
    assert_custom_model(&catalog, &entity("donkey"), 4435, "my_cartoon");
}

#[test]
fn custom_cat_retains_its_own_coat_and_saved_sitting_pose() {
    let catalog = custom_catalog("cat", "cat_adult");
    let mut cat = entity("cat");
    cat.data.insert("Sitting".into(), NbtValue::Byte(1));
    cat.data
        .insert("variant".into(), NbtValue::String("minecraft:black".into()));
    assert_custom_model(&catalog, &cat, 4435, "cat_adult");
    let resolved = catalog.resolve(&cat, 4435);
    assert_eq!(resolved.pose.part_rotations["body"], [-45.0, 0.0, 0.0]);
}
