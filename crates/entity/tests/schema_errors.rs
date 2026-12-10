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
fn fixed_hidden_parts_are_validated_in_family_and_variant_poses() {
    let mut model = model();
    model["families"][0]["pose"] = json!({"hiddenParts":["body"]});
    assert!(load(&entity(), &model).is_ok());
    model["families"][0]["pose"] = json!({"hiddenParts":["missing"]});
    assert_eq!(
        load(&entity(), &model).unwrap_err(),
        EntityCatalogErrorCode::InvalidPose
    );
    model["families"][0]["pose"] = json!({});
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"]["pose"] = json!({"hiddenParts":["missing"]});
    assert_eq!(
        load(&entity, &model).unwrap_err(),
        EntityCatalogErrorCode::InvalidPose
    );
}

#[test]
fn rejects_overlay_texture_indices_outside_the_variant_textures() {
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"]["textureOverlays"] = json!([{ "texture": 1 }]);
    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::InvalidTextureIndex
    );
}

#[test]
fn rejects_non_finite_billboard_offsets() {
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"] = json!({
        "kind": "billboard",
        "texture": "entity/test",
        "size": [1.0, 1.0],
        "offset": [0.0, 0.0, 1.0e39]
    });
    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::InvalidModel
    );
}

#[test]
fn rejects_invalid_texture_selector_masks_and_shifts() {
    for (mask, shift) in [(0, 0), (1, 64)] {
        let mut entity = entity();
        entity["entities"][0]["variants"][0]["model"]["textureSelectors"] = json!([{
            "slot": 0,
            "source": "Variant",
            "mask": mask,
            "shift": shift,
            "cases": { "0": "entity/a" }
        }]);
        assert_eq!(
            load(&entity, &model()).unwrap_err(),
            EntityCatalogErrorCode::InvalidModel
        );
    }
}

#[test]
fn rejects_zero_dimensions_in_per_slot_texture_sizes() {
    let mut model = model();
    model["families"][0]["textureSizes"] = json!({ "0": [0, 128] });
    assert_eq!(
        load(&entity(), &model).unwrap_err(),
        EntityCatalogErrorCode::InvalidModel
    );
}

#[test]
fn rejects_invalid_numeric_scale_rules_on_families_and_variants() {
    for rule in [
        json!({"source":"Size","default":0,"offset":1,"clamp":[127,1],"multiplier":1,"addend":0}),
        json!({"source":"Size","default":0,"offset":0,"clamp":[0,64],"multiplier":0,"addend":0}),
        json!({"source":"Size","default":0,"offset":0,"clamp":[0,64],"multiplier":-1,"addend":1}),
    ] {
        for on_family in [true, false] {
            let mut model = model();
            let mut entity = entity();
            let pose = json!({"numericScaleBindings": [rule.clone()]});
            if on_family {
                model["families"][0]["pose"] = pose;
            } else {
                entity["entities"][0]["variants"][0]["model"]["pose"] = pose;
            }
            assert_eq!(
                load(&entity, &model).unwrap_err(),
                EntityCatalogErrorCode::InvalidPose
            );
        }
    }
}

#[test]
fn rejects_numeric_scale_composition_overflow_and_underflow() {
    for (base_scale, multiplier) in [(2.0, 3e38), (1e-30, 1e-30)] {
        for on_family in [true, false] {
            let mut model = model();
            let mut entity = entity();
            entity["entities"][0]["variants"][0]["model"]["scale"] = json!(base_scale);
            let pose = json!({"numericScaleBindings": [{
                "source": "Size", "default": 1, "offset": 0, "clamp": [1, 1],
                "multiplier": multiplier, "addend": 0
            }]});
            if on_family {
                model["families"][0]["pose"] = pose;
            } else {
                entity["entities"][0]["variants"][0]["model"]["pose"] = pose;
            }
            assert_eq!(
                load(&entity, &model).unwrap_err(),
                EntityCatalogErrorCode::InvalidPose,
                "base {base_scale}, multiplier {multiplier}, family {on_family}"
            );
        }
    }
}

#[test]
fn rejects_unsafe_conditional_and_numeric_scale_composition() {
    for (base_scale, conditional, numeric) in
        [(1.0, 2.0, 3e38), (1.0, 1e-30, 1e-30), (3e38, 0.5, 2.0)]
    {
        for on_family in [true, false] {
            let mut model = model();
            let mut entity = entity();
            entity["entities"][0]["variants"][0]["model"]["scale"] = json!(base_scale);
            let pose = json!({
                "scaleBindings": [{"source": "boost", "equals": 1, "scale": conditional}],
                "numericScaleBindings": [{
                    "source": "Size", "default": 1, "offset": 0, "clamp": [1, 1],
                    "multiplier": numeric, "addend": 0
                }]
            });
            if on_family {
                model["families"][0]["pose"] = pose;
            } else {
                entity["entities"][0]["variants"][0]["model"]["pose"] = pose;
            }
            assert_eq!(
                load(&entity, &model).unwrap_err(),
                EntityCatalogErrorCode::InvalidPose
            );
        }
    }
}

#[test]
fn rejects_unsafe_intermediate_numeric_scale_even_if_later_factors_compensate() {
    for factors in [[3e38, 2.0, 1e-30], [1e-30, 1e-30, 1e30]] {
        let mut entity = entity();
        entity["entities"][0]["variants"][0]["model"]["pose"] = json!({
            "numericScaleBindings": factors.map(|factor| json!({
                "source": "Size", "default": 1, "offset": 0, "clamp": [1, 1],
                "multiplier": factor, "addend": 0
            }))
        });
        assert_eq!(
            load(&entity, &model()).unwrap_err(),
            EntityCatalogErrorCode::InvalidPose
        );
    }
}

#[test]
fn accepts_safe_numeric_scale_composition_and_variant_pose_override() {
    let mut model = model();
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"]["scale"] = json!(2);
    model["families"][0]["pose"] = json!({"numericScaleBindings": [{
        "source": "Size", "default": 1, "offset": 0, "clamp": [1, 1],
        "multiplier": 3e38, "addend": 0
    }]});
    entity["entities"][0]["variants"][0]["model"]["pose"] = json!({
        "scaleBindings": [{"source": "boost", "equals": 1, "scale": 0.5}],
        "numericScaleBindings": [{
            "source": "Size", "default": 1, "offset": 0, "clamp": [1, 4],
            "multiplier": -1, "addend": 5
        }]
    });
    assert!(load(&entity, &model).is_ok());
}

#[test]
fn rejects_zero_part_scale_on_each_axis() {
    for axis in 0..3 {
        let mut model = model();
        let mut scale = [1.0; 3];
        scale[axis] = 0.0;
        model["families"][0]["parts"][0]["scale"] = json!(scale);
        assert!(load(&entity(), &model).is_err());
    }
}

#[test]
fn accepts_negative_part_scale_for_reflected_geometry() {
    let mut model = model();
    model["families"][0]["parts"][0]["scale"] = json!([-1, 1, -1]);
    assert!(load(&entity(), &model).is_ok());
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

#[test]
fn rejects_texture_selector_slot_out_of_range() {
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"]["textureSelectors"] = json!([{
        "slot": 1,
        "source": "VillagerData.profession",
        "cases": { "farmer": "entity/farmer" }
    }]);

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::InvalidTextureIndex
    );
}

#[test]
fn rejects_duplicate_texture_selector_slots() {
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"]["textureSelectors"] = json!([
        { "slot": 0, "source": "A", "cases": { "x": "entity/x" } },
        { "slot": 0, "source": "B", "cases": { "y": "entity/y" } }
    ]);

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::InvalidModel
    );
}

#[test]
fn rejects_empty_texture_selector_case() {
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"]["textureSelectors"] = json!([{
        "slot": 0,
        "source": "A",
        "cases": { "": "entity/x" }
    }]);

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::InvalidModel
    );
}

#[test]
fn rejects_texture_selector_without_cases_or_default() {
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"]["textureSelectors"] = json!([{
        "slot": 0,
        "source": "A",
        "cases": {}
    }]);

    assert_eq!(
        load(&entity, &model()).unwrap_err(),
        EntityCatalogErrorCode::InvalidModel
    );
}

#[test]
fn accepts_optional_texture_selector() {
    let mut entity = entity();
    entity["entities"][0]["variants"][0]["model"]["textureSelectors"] = json!([{
        "slot": 0,
        "source": "VillagerData.level",
        "cases": { "1": "entity/level_stone" },
        "default": null
    }]);

    assert!(load(&entity, &model()).is_ok());
}
