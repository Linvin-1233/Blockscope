use blockscope_entity::EntityCatalog;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

fn catalog(binding: &str) -> EntityCatalog {
    let models = r#"{"schemaVersion":1,"families":[{"id":"test","textureSize":[16,16],"parts":[{"name":"body"}],"reviewed":false,"sourceVersion":"test"}]}"#;
    let entities = format!(
        r#"{{"schemaVersion":1,"entities":[{{"id":"minecraft:test","versions":{{"min":1}},"category":"monster","dimensions":{{"width":1,"height":1}},"defaultVariant":"default","variants":[{{"id":"default","model":{{"kind":"parts","family":"test","textures":["test"],"scale":2,"pose":{{"scaleBindings":[{{"source":"boost","equals":1,"scale":3}}],"numericScaleBindings":[{binding}]}}}},"reviewed":false,"sourceVersion":"test"}}]}}]}}"#
    );
    EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[&entities],
        &[models],
    )
    .unwrap()
}

fn scale(catalog: &EntityCatalog, value: Option<NbtValue>, boost: bool) -> f32 {
    let mut data = NbtCompound::default();
    if let Some(value) = value {
        data.insert("Size".into(), value);
    }
    if boost {
        data.insert("boost".into(), NbtValue::Int(1));
    }
    catalog
        .resolve(
            &Entity {
                id: "minecraft:test".into(),
                local_pos: [0.0; 3],
                rotation: [0.0; 2],
                motion: None,
                data,
            },
            4903,
        )
        .pose
        .scale
}

#[test]
fn numeric_scale_accepts_integer_nbt_and_composes_with_existing_scale_bindings() {
    let catalog = catalog(
        r#"{"source":"Size","default":0,"offset":1,"clamp":[1,127],"multiplier":1,"addend":0}"#,
    );
    for value in [
        NbtValue::Byte(3),
        NbtValue::Short(3),
        NbtValue::Int(3),
        NbtValue::Long(3),
    ] {
        assert_eq!(scale(&catalog, Some(value.clone()), false), 8.0);
        assert_eq!(scale(&catalog, Some(value), true), 24.0);
    }
}

#[test]
fn numeric_scale_uses_default_for_missing_and_non_integer_values() {
    let catalog = catalog(
        r#"{"source":"Size","default":2,"offset":1,"clamp":[1,127],"multiplier":1,"addend":0}"#,
    );
    for value in [
        None,
        Some(NbtValue::Float(4.0)),
        Some(NbtValue::Double(f64::NAN)),
        Some(NbtValue::String("4".into())),
        Some(NbtValue::Compound(NbtCompound::default())),
    ] {
        assert_eq!(scale(&catalog, value, false), 6.0);
    }
}

#[test]
fn numeric_scale_saturates_offset_before_clamping_without_integer_overflow() {
    let positive = catalog(
        r#"{"source":"Size","default":0,"offset":1,"clamp":[1,127],"multiplier":1,"addend":0}"#,
    );
    assert_eq!(
        scale(&positive, Some(NbtValue::Long(i64::MAX)), false),
        254.0
    );
    assert_eq!(scale(&positive, Some(NbtValue::Long(i64::MIN)), false), 2.0);
    let negative = catalog(
        r#"{"source":"Size","default":0,"offset":-1,"clamp":[0,64],"multiplier":0.15,"addend":1}"#,
    );
    assert_eq!(scale(&negative, Some(NbtValue::Long(i64::MIN)), false), 2.0);
    assert!((scale(&negative, Some(NbtValue::Long(i64::MAX)), false) - 21.2).abs() < 1e-5);
}
