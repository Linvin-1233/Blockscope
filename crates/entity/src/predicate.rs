use crate::path::NbtPath;
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use serde::Deserialize;

/// A scalar value used by variant predicates.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum ScalarValue {
    Bool(bool),
    Number(f64),
    String(String),
}

impl ScalarValue {
    pub fn matches(&self, value: &NbtValue) -> bool {
        match (self, value) {
            (Self::Bool(expected), NbtValue::Byte(actual)) => (*actual != 0) == *expected,
            (Self::Number(expected), NbtValue::Byte(actual)) => {
                (*actual as f64 - expected).abs() < 1.0e-6
            }
            (Self::Number(expected), NbtValue::Short(actual)) => {
                (*actual as f64 - expected).abs() < 1.0e-6
            }
            (Self::Number(expected), NbtValue::Int(actual)) => {
                (*actual as f64 - expected).abs() < 1.0e-6
            }
            (Self::Number(expected), NbtValue::Long(actual)) => {
                (*actual as f64 - expected).abs() < 1.0e-6
            }
            (Self::Number(expected), NbtValue::Float(actual)) => {
                (*actual as f64 - expected).abs() < 1.0e-6
            }
            (Self::Number(expected), NbtValue::Double(actual)) => {
                (*actual - expected).abs() < 1.0e-6
            }
            (Self::String(expected), NbtValue::String(actual)) => expected == actual,
            _ => false,
        }
    }
}

/// A variant selector evaluated against entity NBT.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Predicate {
    #[serde(default)]
    pub all: Option<Vec<Predicate>>,
    #[serde(default)]
    pub any: Option<Vec<Predicate>>,
    #[serde(default)]
    pub not: Option<Box<Predicate>>,
    #[serde(default)]
    pub path: Option<NbtPath>,
    #[serde(default)]
    pub eq: Option<ScalarValue>,
    #[serde(default, rename = "in")]
    pub in_values: Option<Vec<ScalarValue>>,
    #[serde(default)]
    pub exists: Option<bool>,
    /// Strict numeric upper bound; missing, nonnumeric, and non-finite NBT do not match.
    #[serde(default, deserialize_with = "deserialize_lt")]
    pub lt: Option<f64>,
}

fn deserialize_lt<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    f64::deserialize(deserializer).map(Some)
}

impl Predicate {
    pub fn validate(&self) -> Result<(), String> {
        let forms = [
            self.all.is_some(),
            self.any.is_some(),
            self.not.is_some(),
            self.path.is_some(),
        ];
        if forms.into_iter().filter(|present| *present).count() != 1 {
            return Err("predicate must contain exactly one of all, any, not, or path".to_string());
        }

        if let Some(all) = &self.all {
            for child in all {
                child.validate()?;
            }
        }
        if let Some(any) = &self.any {
            for child in any {
                child.validate()?;
            }
        }
        if let Some(not) = &self.not {
            not.validate()?;
        }

        if self.path.is_some() {
            let tests = [
                self.eq.is_some(),
                self.in_values.is_some(),
                self.exists.is_some(),
                self.lt.is_some(),
            ];
            if tests.into_iter().filter(|present| *present).count() != 1 {
                return Err("path predicate needs exactly one of eq, in, exists, or lt".to_string());
            }
        } else if self.eq.is_some()
            || self.in_values.is_some()
            || self.exists.is_some()
            || self.lt.is_some()
        {
            return Err("eq/in/exists/lt require a path".to_string());
        }
        if self.lt.is_some_and(|bound| !bound.is_finite()) {
            return Err("lt requires a finite numeric bound".to_string());
        }

        Ok(())
    }

    pub fn evaluate(&self, entity: &Entity) -> bool {
        if let Some(all) = &self.all {
            return all.iter().all(|child| child.evaluate(entity));
        }
        if let Some(any) = &self.any {
            return any.iter().any(|child| child.evaluate(entity));
        }
        if let Some(not) = &self.not {
            return !not.evaluate(entity);
        }

        let Some(path) = &self.path else {
            return false;
        };
        let value = path.get(&entity.data);

        if let Some(expected) = &self.eq {
            return value.is_some_and(|value| expected.matches(value));
        }
        if let Some(expected) = &self.in_values {
            return value.is_some_and(|value| expected.iter().any(|item| item.matches(value)));
        }
        if let Some(expected) = self.exists {
            return value.is_some() == expected;
        }
        if let Some(expected) = self.lt {
            return value.is_some_and(|value| numeric_less_than(value, expected));
        }

        false
    }
}

fn numeric_less_than(value: &NbtValue, bound: f64) -> bool {
    if !bound.is_finite() {
        return false;
    }
    let integer = match value {
        NbtValue::Byte(value) => i64::from(*value),
        NbtValue::Short(value) => i64::from(*value),
        NbtValue::Int(value) => i64::from(*value),
        NbtValue::Long(value) => *value,
        NbtValue::Float(value) => return value.is_finite() && f64::from(*value) < bound,
        NbtValue::Double(value) => return value.is_finite() && *value < bound,
        _ => return false,
    };
    // Compare integers without rounding large longs through f64. For an integer n,
    // n < bound is equivalent to n < ceil(bound), within the i64 range.
    if bound <= i64::MIN as f64 {
        false
    } else if bound >= -(i64::MIN as f64) {
        true
    } else {
        integer < bound.ceil() as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_nbt::{NbtCompound, NbtValue};

    fn entity() -> Entity {
        let mut data = NbtCompound::default();
        data.insert("Variant".to_string(), NbtValue::Int(2));
        data.insert(
            "Profession".to_string(),
            NbtValue::String("minecraft:farmer".to_string()),
        );
        data.insert("IsBaby".to_string(), NbtValue::Byte(0));
        data.insert("Sheared".to_string(), NbtValue::Byte(1));

        Entity {
            id: "minecraft:test".to_string(),
            local_pos: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0],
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
    fn compares_numbers_strings_and_booleans() {
        let entity = entity();

        assert!(predicate(r#"{"path":"Variant","eq":2}"#).evaluate(&entity));
        assert!(!predicate(r#"{"path":"Variant","eq":3}"#).evaluate(&entity));
        assert!(predicate(r#"{"path":"Profession","eq":"minecraft:farmer"}"#).evaluate(&entity));
        assert!(predicate(r#"{"path":"IsBaby","eq":false}"#).evaluate(&entity));
        assert!(predicate(r#"{"path":"Sheared","eq":true}"#).evaluate(&entity));
    }

    #[test]
    fn supports_in_exists_all_any_and_not() {
        let entity = entity();

        assert!(
            predicate(r#"{"path":"Profession","in":["minecraft:farmer","minecraft:librarian"]}"#)
                .evaluate(&entity)
        );
        assert!(predicate(r#"{"path":"Variant","exists":true}"#).evaluate(&entity));
        assert!(predicate(r#"{"path":"Missing","exists":false}"#).evaluate(&entity));
        assert!(
            predicate(r#"{"all":[{"path":"Variant","eq":2},{"path":"IsBaby","eq":false}]}"#)
                .evaluate(&entity)
        );
        assert!(
            predicate(r#"{"any":[{"path":"Variant","eq":9},{"path":"Sheared","eq":true}]}"#)
                .evaluate(&entity)
        );
        assert!(predicate(r#"{"not":{"path":"IsBaby","eq":true}}"#).evaluate(&entity));
    }

    #[test]
    fn missing_paths_do_not_match_comparisons() {
        let entity = entity();

        assert!(!predicate(r#"{"path":"Missing","eq":0}"#).evaluate(&entity));
        assert!(!predicate(r#"{"path":"Missing","in":[0,1]}"#).evaluate(&entity));
    }

    #[test]
    fn rejects_ambiguous_predicates() {
        let cases = [
            r#"{"path":"Variant"}"#,
            r#"{"path":"Variant","eq":1,"exists":true}"#,
            r#"{"all":[],"path":"Variant"}"#,
            r#"{"eq":1}"#,
        ];

        for json in cases {
            let predicate: Predicate = serde_json::from_str(json).unwrap();
            assert!(predicate.validate().is_err(), "expected {json} to fail");
        }
    }
}
