use blockscope_nbt::{NbtCompound, NbtValue};
use std::collections::BTreeSet;

// This vocabulary is for disclosure only. A path can leave the unchecked
// set only via an exact, indexed read from the mesh decoder.
fn public_key(name: &str) -> &str {
    match name {
        "id"
        | "x"
        | "y"
        | "z"
        | "Age"
        | "ExitPortal"
        | "ExactTeleport"
        | "Levels"
        | "front_text"
        | "back_text"
        | "messages"
        | "filtered_messages"
        | "has_glowing_text"
        | "color"
        | "text"
        | "extra"
        | "font"
        | "is_waxed"
        | "Text1"
        | "Text2"
        | "Text3"
        | "Text4"
        | "Color"
        | "GlowingText"
        | "Patterns"
        | "patterns"
        | "Pattern"
        | "pattern"
        | "sherds"
        | "profile"
        | "SkullOwner"
        | "texture"
        | "default_skin"
        | "name"
        | "Name"
        | "Id"
        | "properties"
        | "Properties"
        | "Book"
        | "Page"
        | "pages"
        | "Items"
        | "items"
        | "item"
        | "Slot"
        | "count"
        | "Count"
        | "components"
        | "tag"
        | "CustomName"
        | "hit_direction"
        | "align_items_to_bottom"
        | "SpawnData"
        | "spawn_data"
        | "entity"
        | "Rotation"
        | "Passengers"
        | "shared_data"
        | "display_item"
        | "server_data"
        | "blockState"
        | "extending"
        | "source"
        | "progress"
        | "facing"
        | "type"
        | "Open"
        | "Peek"
        | "LootTable"
        | "LootTableSeed"
        | "Lock"
        | "keepPacked" => name,
        _ => "<other>",
    }
}

// Detail diagnostics use `block [x, y, z]: field: explanation`. Retain only
// recognized path segments. A diagnostic is never evidence of consumption.
pub(super) fn diagnostic(message: &str) -> Option<&str> {
    let (_, detail) = message.strip_prefix("block [")?.split_once("]: ")?;
    let (path, _) = detail.split_once(": ")?;
    for part in path.split('.') {
        let key = if let Some((key, index)) = part.split_once('[') {
            index.strip_suffix(']')?.parse::<u16>().ok()?;
            key
        } else {
            part
        };
        if public_key(key) == "<other>" {
            return None;
        }
    }
    Some(path)
}

pub(super) fn unchecked(data: &NbtCompound, consumed: &BTreeSet<String>) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    for (key, value) in &data.entries {
        // The saved id and local position are structural Scene fields.
        if matches!(key.as_str(), "id" | "x" | "y" | "z") {
            continue;
        }
        visit(value, public_key(key).into(), consumed, &mut paths);
    }
    paths
}

fn visit(
    value: &NbtValue,
    path: String,
    consumed: &BTreeSet<String>,
    paths: &mut BTreeSet<String>,
) {
    // Opaque or private subtrees remain explicitly unchecked. Do not expose
    // arbitrary compound keys (which may themselves be personal data).
    if path.ends_with("<other>") || matches!(path.as_str(), "Book" | "profile" | "SkullOwner") {
        paths.insert(path);
        return;
    }
    match value {
        NbtValue::Compound(data) if !data.is_empty() => {
            for (key, child) in &data.entries {
                visit(
                    child,
                    format!("{path}.{}", public_key(key)),
                    consumed,
                    paths,
                );
            }
        }
        NbtValue::List(list) if !list.values.is_empty() => {
            for (index, child) in list.values.iter().enumerate() {
                visit(child, format!("{path}[{index}]"), consumed, paths);
            }
        }
        _ if !consumed.contains(&path) => {
            paths.insert(path);
        }
        _ => {}
    }
}
