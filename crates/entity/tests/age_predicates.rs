use blockscope_entity::Predicate;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

#[test]
fn explicit_null_less_than_is_rejected_even_with_another_valid_predicate() {
    for json in [
        r#"{"path":"Age","eq":0,"lt":null}"#,
        r#"{"all":[],"lt":null}"#,
        r#"{"path":"Age","lt":null}"#,
    ] {
        assert!(
            serde_json::from_str::<Predicate>(json).is_err(),
            "explicit null must not disappear from {json}"
        );
    }
    predicate(r#"{"path":"Age","eq":0}"#);
    predicate(r#"{"all":[]}"#);
}

fn entity(age: Option<NbtValue>) -> Entity {
    let mut data = NbtCompound::default();
    if let Some(age) = age {
        data.insert("Age".to_string(), age);
    }
    Entity {
        id: "minecraft:cow".to_string(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn predicate(json: &str) -> Predicate {
    let predicate: Predicate = serde_json::from_str(json).unwrap();
    predicate.validate().unwrap();
    predicate
}

#[test]
fn saved_negative_age_selects_babies_but_zero_and_breeding_cooldown_do_not() {
    let baby = predicate(r#"{"path":"Age","lt":0}"#);
    for age in [-24000, -1, 0, 100] {
        assert_eq!(baby.evaluate(&entity(Some(NbtValue::Int(age)))), age < 0);
    }
}

#[test]
fn missing_or_non_numeric_age_never_matches_less_than() {
    let baby = predicate(r#"{"path":"Age","lt":0}"#);
    for age in [
        None,
        Some(NbtValue::String("-24000".to_string())),
        Some(NbtValue::Compound(NbtCompound::default())),
        Some(NbtValue::ByteArray(vec![255])),
    ] {
        assert!(!baby.evaluate(&entity(age)));
    }
}

#[test]
fn less_than_handles_all_numeric_nbt_types_and_excludes_non_finite_values() {
    let baby = predicate(r#"{"path":"Age","lt":0}"#);
    for age in [
        NbtValue::Byte(-1),
        NbtValue::Short(-1),
        NbtValue::Int(-1),
        NbtValue::Long(-24000),
        NbtValue::Float(-0.5),
        NbtValue::Double(-0.5),
    ] {
        assert!(baby.evaluate(&entity(Some(age))));
    }
    for age in [
        NbtValue::Float(f32::NAN),
        NbtValue::Float(f32::NEG_INFINITY),
        NbtValue::Float(f32::INFINITY),
        NbtValue::Double(f64::NAN),
        NbtValue::Double(f64::NEG_INFINITY),
        NbtValue::Double(f64::INFINITY),
        NbtValue::Double(-0.0),
    ] {
        assert!(!baby.evaluate(&entity(Some(age))));
    }
}

#[test]
fn legacy_is_baby_and_saved_age_can_share_an_any_selector() {
    let baby = predicate(r#"{"any":[{"path":"IsBaby","eq":true},{"path":"Age","lt":0}]}"#);
    let mut legacy = entity(None);
    legacy.data.insert("IsBaby".to_string(), NbtValue::Byte(1));
    assert!(baby.evaluate(&legacy));
    legacy.data.insert("IsBaby".to_string(), NbtValue::Byte(0));
    assert!(!baby.evaluate(&legacy));
    legacy.data.insert("Age".to_string(), NbtValue::Int(-24000));
    assert!(baby.evaluate(&legacy));
    assert!(!baby.evaluate(&entity(None)));
}

#[test]
fn less_than_uses_existing_nested_and_indexed_path_semantics() {
    use blockscope_nbt::{NbtList, NbtTagType};

    let mut entity = entity(Some(NbtValue::Int(100)));
    let mut child = NbtCompound::default();
    child.insert("Age".to_string(), NbtValue::Int(-24000));
    entity.data.insert(
        "Passengers".to_string(),
        NbtValue::List(NbtList::new(
            NbtTagType::Compound,
            vec![NbtValue::Compound(child)],
        )),
    );
    assert!(predicate(r#"{"path":"Passengers[0].Age","lt":0}"#).evaluate(&entity));
    assert!(!predicate(r#"{"path":"Passengers[1].Age","lt":0}"#).evaluate(&entity));
    assert!(!predicate(r#"{"path":"Age.Child","lt":0}"#).evaluate(&entity));
    assert!(!predicate(r#"{"path":"age","lt":0}"#).evaluate(&entity));
}

#[test]
fn less_than_rejects_invalid_shapes_types_and_unknown_operators() {
    for json in [
        r#"{"lt":0}"#,
        r#"{"all":[],"lt":0}"#,
        r#"{"path":"Age","lt":0,"eq":0}"#,
        r#"{"path":"Age","lt":0,"in":[0]}"#,
        r#"{"path":"Age","lt":0,"exists":true}"#,
        r#"{"any":[{"lt":0}]}"#,
        r#"{"path":"Age","lt":null}"#,
        r#"{"path":"Age","lt":true}"#,
        r#"{"path":"Age","lt":"0"}"#,
        r#"{"path":"Age","lt":[]}"#,
        r#"{"path":"Age","lt":1e999}"#,
        r#"{"path":"Age","lte":0}"#,
        r#"{"path":"Age[","lt":0}"#,
    ] {
        let result = serde_json::from_str::<Predicate>(json)
            .map_err(|error| error.to_string())
            .and_then(|predicate| predicate.validate());
        assert!(result.is_err(), "expected {json} to be rejected");
    }
    for bound in [f64::NAN, f64::NEG_INFINITY, f64::INFINITY] {
        let mut invalid = predicate(r#"{"path":"Age","lt":0}"#);
        invalid.lt = Some(bound);
        assert!(invalid.validate().is_err());
        assert!(!invalid.evaluate(&entity(Some(NbtValue::Int(-1)))));
    }
}

#[test]
fn less_than_is_strict_and_preserves_large_integer_precision() {
    for (bound, integer, expected) in [
        (0.5, 0, true),
        (-0.5, 0, false),
        (-0.5, -1, true),
        (9007199254740992.0, 9007199254740991, true),
        (9007199254740992.0, 9007199254740992, false),
        (-9007199254740992.0, -9007199254740993, true),
        (i64::MIN as f64, i64::MIN, false),
        (-(i64::MIN as f64), i64::MAX, true),
        (f64::MAX, i64::MAX, true),
        (-f64::MAX, i64::MIN, false),
    ] {
        let mut selector = predicate(r#"{"path":"Age","lt":0}"#);
        selector.lt = Some(bound);
        selector.validate().unwrap();
        assert_eq!(
            selector.evaluate(&entity(Some(NbtValue::Long(integer)))),
            expected,
            "{integer} < {bound}"
        );
    }
}
