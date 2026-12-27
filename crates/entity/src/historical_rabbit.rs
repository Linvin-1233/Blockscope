use crate::{EntityVariant, ResolvedPose, VariantModel};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use serde_json::Value;
use std::sync::Arc;

pub(crate) fn apply(
    entity: &Entity,
    data_version: i32,
    builtin: bool,
    family: &str,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
) {
    match family {
        "rabbit_historical_flat_adult_1_20"
        | "rabbit_historical_flat_baby_1_20"
        | "rabbit_historical_flat_adult"
        | "rabbit_historical_flat_baby" => {
            // Before 1.21.4, the renderer sets each head piece's pitch
            // independently; ear yaw is applied after the local pitch.
            for (part, yaw) in [("right_ear", -15.0), ("left_ear", 15.0), ("nose", 0.0)] {
                pose.part_rotations
                    .insert(part.into(), [-pose.pitch, yaw, 0.0]);
            }
        }
        "rabbit_historical_nested_adult" | "rabbit_historical_nested_baby" => {}
        _ => return,
    }

    if builtin
        && is_toast(entity.data.get("CustomName"), data_version)
        && let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model
        && let Some(texture) = parts.textures.first_mut()
    {
        *texture = "entity/rabbit/toast".into();
        parts
            .texture_selectors
            .retain(|selector| selector.slot != 0);
    }
}

fn is_toast(name: Option<&NbtValue>, data_version: i32) -> bool {
    let Some(name) = name else {
        return false;
    };
    let mut plain = String::new();
    let decoded = if data_version < 4325 {
        let NbtValue::String(json) = name else {
            return false;
        };
        serde_json::from_str(json).is_ok_and(|value| append_json_text(&value, &mut plain))
    } else {
        append_nbt_text(name, &mut plain)
    };
    decoded && strip_formatting(&plain) == "Toast"
}

fn append_json_text(value: &Value, plain: &mut String) -> bool {
    match value {
        Value::String(text) => plain.push_str(text),
        Value::Array(list) => return list.iter().all(|part| append_json_text(part, plain)),
        Value::Object(component) => {
            let Some(text) = component.get("text").and_then(Value::as_str) else {
                return false;
            };
            plain.push_str(text);
            return component
                .get("extra")
                .is_none_or(|extra| append_json_text(extra, plain));
        }
        _ => return false,
    }
    true
}

fn append_nbt_text(value: &NbtValue, plain: &mut String) -> bool {
    match value {
        NbtValue::String(text) => plain.push_str(text),
        NbtValue::List(list) => return list.values.iter().all(|part| append_nbt_text(part, plain)),
        NbtValue::Compound(component) => {
            let Some(NbtValue::String(text)) = component.get("text") else {
                return false;
            };
            plain.push_str(text);
            return component
                .get("extra")
                .is_none_or(|extra| append_nbt_text(extra, plain));
        }
        _ => return false,
    }
    true
}

fn strip_formatting(name: &str) -> String {
    let mut plain = String::with_capacity(name.len());
    let mut chars = name.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '§'
            && chars
                .next_if(|code| {
                    matches!(
                        code.to_ascii_lowercase(),
                        '0'..='9' | 'a'..='f' | 'k'..='o' | 'r'
                    )
                })
                .is_some()
        {
            continue;
        }
        plain.push(ch);
    }
    plain
}
