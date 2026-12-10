use blockscope_entity::Predicate;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

#[test]
fn packed_predicates_extract_integer_bits_without_rounding_or_accepting_floats() {
    let predicate: Predicate =
        serde_json::from_str(r#"{"path":"Variant","mask":65535,"shift":0,"eq":1281}"#).unwrap();
    predicate.validate().unwrap();
    let mut entity = Entity {
        id: "minecraft:test".into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: NbtCompound::default(),
    };
    for value in [NbtValue::Int(0x0f0e0501), NbtValue::Long(i64::MAX - 64254)] {
        entity.data.insert("Variant".into(), value);
        assert!(predicate.evaluate(&entity));
    }
    entity
        .data
        .insert("Variant".into(), NbtValue::Float(1281.0));
    assert!(!predicate.evaluate(&entity));
}

#[test]
fn packed_predicate_validation_rejects_undefined_or_meaningless_extraction() {
    for json in [
        r#"{"path":"Variant","mask":0,"eq":0}"#,
        r#"{"path":"Variant","mask":255,"shift":64,"eq":0}"#,
        r#"{"path":"Variant","shift":1,"eq":0}"#,
        r#"{"mask":255,"all":[]}"#,
        r#"{"path":"Variant","mask":255,"exists":true}"#,
    ] {
        let parsed = serde_json::from_str::<Predicate>(json);
        assert!(
            parsed.is_err() || parsed.unwrap().validate().is_err(),
            "{json}"
        );
    }
}
