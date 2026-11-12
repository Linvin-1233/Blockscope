use blockscope_entity::{EntityCatalog, EntityCatalogErrorCode};
use serde_json::{Value, json};

fn versions() -> String {
    json!({
        "schemaVersion": 1,
        "versions": [{ "label": "1.20", "dataVersion": 3463 }]
    })
    .to_string()
}

fn model() -> Value {
    json!({
        "schemaVersion": 1,
        "families": [
            {
                "id": "box",
                "textureSize": [64, 64],
                "parts": [
                    {
                        "name": "body",
                        "boxes": [
                            { "from": [0, 0, 0], "to": [16, 16, 16], "uv": [0, 0] }
                        ]
                    }
                ],
                "reviewed": false,
                "sourceVersion": "1.20"
            }
        ]
    })
}

fn entity() -> Value {
    json!({
        "schemaVersion": 1,
        "entities": [
            {
                "id": "minecraft:test",
                "versions": { "min": 3463, "max": null },
                "category": "misc",
                "dimensions": { "width": 1.0, "height": 1.0 },
                "defaultVariant": "default",
                "variants": [
                    {
                        "id": "default",
                        "model": {
                            "kind": "parts",
                            "family": "box",
                            "textures": ["entity/test"]
                        },
                        "reviewed": false,
                        "sourceVersion": "1.20"
                    }
                ]
            }
        ]
    })
}

fn load(entity: &Value, model: &Value) -> Result<EntityCatalog, EntityCatalogErrorCode> {
    EntityCatalog::from_json(&versions(), &[&entity.to_string()], &[&model.to_string()])
        .map_err(|error| error.code)
}

#[test]
fn rejects_duplicate_model_families() {
    let mut model = model();
    let family = model["families"][0].clone();
    model["families"].as_array_mut().unwrap().push(family);

    assert_eq!(
        load(&entity(), &model).unwrap_err(),
        EntityCatalogErrorCode::DuplicateModelFamily
    );
}

#[test]
fn rejects_unknown_model_family() {
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"]["family"] = json!("missing");

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::UnknownModelFamily
    );
}

#[test]
fn rejects_unknown_default_variant() {
    let mut entity = entity();
    entity["entities"][0]["defaultVariant"] = json!("missing");

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::UnknownDefaultVariant
    );
}

#[test]
fn rejects_duplicate_variants() {
    let mut entity = entity();
    let variant = entity["entities"][0]["variants"][0].clone();
    entity["entities"][0]["variants"]
        .as_array_mut()
        .unwrap()
        .push(variant);

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::DuplicateVariant
    );
}

#[test]
fn rejects_overlapping_version_ranges() {
    let mut entity = entity();
    let mut second = entity["entities"][0].clone();
    second["versions"] = json!({ "min": 3600, "max": 4000 });
    entity["entities"].as_array_mut().unwrap().push(second);

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::OverlappingVersionRange
    );
}

#[test]
fn rejects_invalid_predicates() {
    let mut entity = entity();
    let mut other = entity["entities"][0]["variants"][0].clone();
    other["id"] = json!("other");
    other["when"] = json!({ "all": [], "path": "Variant" });
    entity["entities"][0]["variants"]
        .as_array_mut()
        .unwrap()
        .push(other);

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::InvalidPredicate
    );
}

#[test]
fn rejects_texture_indices_outside_the_variant_textures() {
    let mut model = model();
    model["families"][0]["parts"][0]["boxes"][0]["texture"] = json!(1);

    assert_eq!(
        load(&entity(), &model).unwrap_err(),
        EntityCatalogErrorCode::InvalidTextureIndex
    );
}

#[test]
fn rejects_inverted_boxes() {
    let mut model = model();
    model["families"][0]["parts"][0]["boxes"][0]["from"] = json!([17, 0, 0]);

    assert_eq!(
        load(&entity(), &model).unwrap_err(),
        EntityCatalogErrorCode::InvalidModel
    );
}

#[test]
fn rejects_invalid_pose_parts() {
    let mut model = model();
    model["families"][0]["pose"] = json!({ "headPart": "missing" });

    assert_eq!(
        load(&entity(), &model).unwrap_err(),
        EntityCatalogErrorCode::InvalidPose
    );
}

#[test]
fn rejects_unknown_json_fields() {
    let mut entity = entity();
    entity["entities"][0]["extra"] = json!(true);

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::InvalidJson
    );
}

#[test]
fn accepts_texture_tints_within_bounds() {
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"]["textures"] = json!(["entity/a", "entity/b"]);
    entity["entities"][0]["variants"][0]["model"]["textureTints"] =
        json!([null, { "kind": "dye", "path": "Color" }]);

    assert!(load(&entity, &model()).is_ok());
}

#[test]
fn rejects_more_texture_tints_than_textures() {
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"]["textures"] = json!(["entity/a", "entity/b"]);
    entity["entities"][0]["variants"][0]["model"]["textureTints"] = json!([null, null, null]);

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::InvalidModel
    );
}

#[test]
fn rejects_invalid_fixed_tints() {
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"]["textureTints"] =
        json!([{ "kind": "fixed", "color": "not-a-color" }]);

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::InvalidModel
    );
}

#[test]
fn rejects_wrong_schema_versions() {
    let mut entity = entity();
    entity["schemaVersion"] = json!(2);

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::UnsupportedSchemaVersion
    );
}
