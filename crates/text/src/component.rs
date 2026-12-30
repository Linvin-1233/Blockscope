use crate::diagnostics::TextDiagnostics;
use crate::style::{TextStyle, parse_color};
use blockscope_mesh::Rgba;
use blockscope_nbt::NbtValue;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum TextContent {
    Literal(String),
    Translate {
        key: String,
        fallback: Option<String>,
        with: Vec<TextComponent>,
    },
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextComponent {
    pub content: TextContent,
    pub style: TextStyle,
    pub extra: Vec<TextComponent>,
}

impl TextComponent {
    pub fn literal(text: impl Into<String>) -> Self {
        Self {
            content: TextContent::Literal(text.into()),
            style: TextStyle::default(),
            extra: Vec::new(),
        }
    }

    pub fn from_json(raw: &str) -> Self {
        match serde_json::from_str::<Value>(raw) {
            Ok(value) => Self::from_value(&value, &TextStyle::default()),
            Err(_) => Self::literal(raw),
        }
    }

    pub fn from_value(value: &Value, parent: &TextStyle) -> Self {
        match value {
            Value::String(text) => Self {
                content: TextContent::Literal(text.clone()),
                style: parent.clone(),
                extra: Vec::new(),
            },
            Value::Array(items) => {
                let extra = items
                    .iter()
                    .map(|item| Self::from_value(item, parent))
                    .collect();
                Self {
                    content: TextContent::Literal(String::new()),
                    style: parent.clone(),
                    extra,
                }
            }
            Value::Object(object) => Self::from_object(object, parent),
            other => Self {
                content: TextContent::Literal(other.to_string()),
                style: parent.clone(),
                extra: Vec::new(),
            },
        }
    }

    pub fn from_nbt(value: &NbtValue) -> Self {
        Self::from_nbt_with_style(value, &TextStyle::default())
    }

    pub fn from_nbt_with_style(value: &NbtValue, parent: &TextStyle) -> Self {
        match value {
            NbtValue::String(text) => match serde_json::from_str::<Value>(text) {
                Ok(value) => Self::from_value(&value, parent),
                Err(_) => Self {
                    style: parent.clone(),
                    ..Self::literal(text)
                },
            },
            NbtValue::Compound(compound) => {
                let value = nbt_compound_to_json(compound);
                Self::from_value(&value, parent)
            }
            _ => Self::literal(String::new()),
        }
    }

    fn from_object(object: &serde_json::Map<String, Value>, parent: &TextStyle) -> Self {
        let mut style = parent.clone();

        if let Some(color) = object.get("color").and_then(Value::as_str)
            && let Some(color) = parse_color(color)
        {
            style.color = color;
        }
        if let Some(font) = object.get("font").and_then(Value::as_str) {
            style.font = normalize_font(font);
        }
        if let Some(value) = object.get("bold").and_then(Value::as_bool) {
            style.bold = value;
        }
        if let Some(value) = object.get("italic").and_then(Value::as_bool) {
            style.italic = value;
        }
        if let Some(value) = object.get("underlined").and_then(Value::as_bool) {
            style.underlined = value;
        }
        if let Some(value) = object.get("strikethrough").and_then(Value::as_bool) {
            style.strikethrough = value;
        }
        if let Some(value) = object.get("obfuscated").and_then(Value::as_bool) {
            style.obfuscated = value;
        }

        let content = if let Some(text) = object.get("text") {
            TextContent::Literal(match text {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
        } else if let Some(key) = object.get("translate").and_then(Value::as_str) {
            let fallback = object
                .get("fallback")
                .and_then(Value::as_str)
                .map(str::to_string);
            let with = object
                .get("with")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| Self::from_value(item, &style))
                        .collect()
                })
                .unwrap_or_default();
            TextContent::Translate {
                key: key.to_string(),
                fallback,
                with,
            }
        } else if let Some(key) = ["score", "selector", "keybind", "nbt"]
            .iter()
            .find(|key| object.contains_key(**key))
        {
            TextContent::Unsupported((*key).to_string())
        } else {
            TextContent::Literal(String::new())
        };

        let extra = object
            .get("extra")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|item| Self::from_value(item, &style))
                    .collect()
            })
            .unwrap_or_default();

        Self {
            content,
            style,
            extra,
        }
    }
}

pub(crate) struct StyledRun {
    pub text: String,
    pub style: TextStyle,
}

pub(crate) fn flatten(
    component: &TextComponent,
    runs: &mut Vec<StyledRun>,
    diagnostics: &mut TextDiagnostics,
) {
    match &component.content {
        TextContent::Literal(text) => push_legacy(text, &component.style, runs),
        TextContent::Translate {
            key,
            fallback,
            with,
        } => {
            let pattern = fallback.as_deref().unwrap_or(key);
            let args = with.iter().map(plain_text).collect::<Vec<_>>();
            let text = substitute(pattern, &args);
            push_legacy(&text, &component.style, runs);
        }
        TextContent::Unsupported(_) => diagnostics.unsupported_components += 1,
    }

    for child in &component.extra {
        flatten(child, runs, diagnostics);
    }
}

fn plain_text(component: &TextComponent) -> String {
    let mut runs = Vec::new();
    let mut diagnostics = TextDiagnostics::default();
    flatten(component, &mut runs, &mut diagnostics);
    runs.into_iter().map(|run| run.text).collect()
}

fn substitute(pattern: &str, args: &[String]) -> String {
    if args.is_empty() {
        return pattern.to_string();
    }
    let mut text = pattern.to_string();
    for (index, arg) in args.iter().enumerate() {
        text = text.replace(&format!("%{}$s", index + 1), arg);
    }
    let mut next = 0;
    while let Some(position) = text.find("%s") {
        let Some(arg) = args.get(next) else {
            break;
        };
        text.replace_range(position..position + 2, arg);
        next += 1;
    }
    text
}

fn push_legacy(text: &str, base: &TextStyle, runs: &mut Vec<StyledRun>) {
    let mut current = base.clone();
    let mut buffer = String::new();
    let mut chars = text.chars().peekable();

    while let Some(character) = chars.next() {
        if character != '§' {
            buffer.push(character);
            continue;
        }

        let Some(code) = chars.next() else {
            buffer.push('§');
            break;
        };

        let next_style = apply_legacy_code(code, &mut chars, &current, base);
        if next_style != current {
            if !buffer.is_empty() {
                runs.push(StyledRun {
                    text: std::mem::take(&mut buffer),
                    style: current.clone(),
                });
            }
            current = next_style;
        }
    }

    if !buffer.is_empty() {
        runs.push(StyledRun {
            text: buffer,
            style: current,
        });
    }
}

fn apply_legacy_code(
    code: char,
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    current: &TextStyle,
    base: &TextStyle,
) -> TextStyle {
    let mut style = current.clone();
    match code.to_ascii_lowercase() {
        '0'..='9' | 'a'..='f' => {
            let color =
                crate::style::LEGACY_COLORS[(code.to_digit(16).unwrap_or(0) as usize).min(15)].1;
            style.color = color;
        }
        'l' => style.bold = true,
        'o' => style.italic = true,
        'n' => style.underlined = true,
        'm' => style.strikethrough = true,
        'k' => style.obfuscated = true,
        'r' => {
            style = TextStyle::default();
            style.font = base.font.clone();
        }
        'x' => {
            let mut hex = String::new();
            for _ in 0..6 {
                if chars.next() != Some('§') {
                    break;
                }
                let Some(value) = chars.next() else {
                    break;
                };
                hex.push(value);
            }
            if hex.len() == 6
                && let Ok(color) = Rgba::from_hex(&hex)
            {
                style.color = color;
            }
        }
        _ => {}
    }
    style
}

fn nbt_compound_to_json(compound: &blockscope_nbt::NbtCompound) -> Value {
    let mut object = serde_json::Map::new();
    for (key, value) in &compound.entries {
        if let Some(value) = nbt_to_json(value) {
            object.insert(key.clone(), value);
        }
    }
    Value::Object(object)
}

fn nbt_to_json(value: &NbtValue) -> Option<Value> {
    match value {
        NbtValue::Byte(value) => Some(Value::from(i64::from(*value))),
        NbtValue::Short(value) => Some(Value::from(i64::from(*value))),
        NbtValue::Int(value) => Some(Value::from(i64::from(*value))),
        NbtValue::Long(value) => Some(Value::from(*value)),
        NbtValue::Float(value) => Some(Value::from(f64::from(*value))),
        NbtValue::Double(value) => Some(Value::from(*value)),
        NbtValue::ByteArray(values) => Some(Value::Array(
            values
                .iter()
                .map(|value| Value::from(i64::from(*value)))
                .collect(),
        )),
        NbtValue::String(value) => Some(Value::String(value.clone())),
        NbtValue::List(list) => Some(Value::Array(
            list.values.iter().filter_map(nbt_to_json).collect(),
        )),
        NbtValue::Compound(compound) => Some(nbt_compound_to_json(compound)),
        NbtValue::IntArray(values) => Some(Value::Array(
            values
                .iter()
                .map(|value| Value::from(i64::from(*value)))
                .collect(),
        )),
        NbtValue::LongArray(values) => Some(Value::Array(
            values.iter().map(|value| Value::from(*value)).collect(),
        )),
        NbtValue::RepeatedLongArray(values, repeats) => Some(Value::Array(
            (0..*repeats)
                .flat_map(|_| values.iter().copied().map(Value::from))
                .collect(),
        )),
    }
}

fn normalize_font(font: &str) -> String {
    if font.contains(':') {
        font.to_string()
    } else {
        format!("minecraft:{font}")
    }
}
