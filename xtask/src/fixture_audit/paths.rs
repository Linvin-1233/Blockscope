use blockscope_entity_mesh::{EntityMeshDiagnostic, MISSING_ITEM, MISSING_SPECIAL, MISSING_TEXT};
use blockscope_nbt::{NbtCompound, NbtValue};
use std::collections::BTreeSet;

const PISTON_PROPERTIES: &str = "blockState.Properties";
const OTHER: &str = "<other>";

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
        _ => OTHER,
    }
}

fn child_path(parent: &str, key: &str) -> String {
    if parent.is_empty() {
        key.to_owned()
    } else {
        format!("{parent}.{key}")
    }
}

fn public_child(parent: &str, key: &str) -> String {
    let key = if parent == PISTON_PROPERTIES {
        match key {
            "facing" | "type" | "short" | "extended" => key,
            _ => OTHER,
        }
    } else {
        public_key(key)
    };
    child_path(parent, key)
}

pub(super) fn disclosed_reads(reads: &BTreeSet<String>) -> BTreeSet<String> {
    reads
        .iter()
        .map(|path| public_path(path).unwrap_or_else(|| OTHER.into()))
        .collect()
}

pub(super) fn locations(
    diagnostic: &EntityMeshDiagnostic,
    id: &str,
    local_pos: [u32; 3],
    data: &NbtCompound,
    reads: &BTreeSet<String>,
) -> BTreeSet<String> {
    if diagnostic.code == MISSING_TEXT && matches!(id, "minecraft:sign" | "minecraft:hanging_sign")
    {
        return sign_locations(&diagnostic.message, local_pos, data);
    }
    let Some((prefix, _)) = diagnostic
        .message
        .strip_prefix("block [")
        .and_then(|s| s.split_once("]: "))
        .and_then(|(_, detail)| detail.split_once(": "))
    else {
        return BTreeSet::new();
    };
    let path = match prefix {
        "gateway beam" if id == "minecraft:end_gateway" => Some("Age".into()),
        "portal surface" => Some("state".into()),
        _ if matches!(diagnostic.code, MISSING_ITEM | MISSING_SPECIAL)
            && let Some(slot) = prefix
                .strip_prefix("visible slot ")
                .and_then(|s| s.parse().ok()) =>
        {
            visible_item(id, data, slot, reads)
        }
        _ => return public_path(prefix).into_iter().collect(),
    };
    path.and_then(|path| public_path(&path))
        .into_iter()
        .collect()
}

// The renderer reports a logical slot after duplicate resolution. The NBT
// location is the last list element assigned to that slot, defaulting to 0.
fn visible_item(
    id: &str,
    data: &NbtCompound,
    slot: i64,
    reads: &BTreeSet<String>,
) -> Option<String> {
    let path = match id {
        "minecraft:vault" => "shared_data.display_item.id".to_owned(),
        "minecraft:brushable_block" => "item.id".to_owned(),
        "minecraft:campfire" | "minecraft:shelf" => {
            let NbtValue::List(list) = data.get("Items")? else {
                return None;
            };
            let index = list.values.iter().rposition(|v| {
                matches!(v, NbtValue::Compound(item)
                    if item.get("Slot").and_then(super::integer_value).unwrap_or(0) == slot)
            })?;
            format!("Items[{index}].id")
        }
        _ => return None,
    };
    reads.contains(&path).then_some(path)
}

fn sign_locations(message: &str, local_pos: [u32; 3], data: &NbtCompound) -> BTreeSet<String> {
    if message == "sign font snapshot unavailable" {
        // The entire text pass was skipped; report its saved inputs.
        return sign_lines(data);
    }
    let prefix = format!("block {local_pos:?}: sign font unavailable at ");
    let Some(fields) = message.strip_prefix(&prefix) else {
        // A sign-wide glyph/resource diagnostic does not identify a line.
        return BTreeSet::new();
    };
    // Only disclose fixed paths for selected input slots on this sign.
    // The message identifies the affected slots, but contributes no output text.
    let fields: BTreeSet<_> = fields.split(", ").collect();
    sign_lines(data)
        .into_iter()
        .filter(|path| fields.contains(path.as_str()))
        .collect()
}

fn sign_lines(data: &NbtCompound) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    let text_input = |value: &NbtValue| match value {
        NbtValue::String(text) => !text.is_empty(),
        NbtValue::Compound(_) => true,
        _ => false,
    };
    for side in ["front_text", "back_text"] {
        if let Some(NbtValue::Compound(fields)) = data.get(side) {
            if let Some(NbtValue::List(messages)) = fields.get("messages") {
                for (i, message) in messages.values.iter().take(4).enumerate() {
                    if text_input(message) {
                        paths.insert(format!("{side}.messages[{i}]"));
                    }
                }
            }
        } else if side == "front_text" {
            for line in ["Text1", "Text2", "Text3", "Text4"] {
                if data.get(line).is_some_and(text_input) {
                    paths.insert(line.into());
                }
            }
        }
    }
    paths
}

// The piston trace appends exactly one literal property key, including any
// separators in its name. All other trace paths use fixed keys and indices.
pub(super) fn public_path(path: &str) -> Option<String> {
    if let Some(key) = path
        .strip_prefix(PISTON_PROPERTIES)
        .and_then(|suffix| suffix.strip_prefix('.'))
    {
        return Some(public_child(PISTON_PROPERTIES, key));
    }
    if matches!(path, "dataVersion" | "state" | "state.facing") {
        return Some(path.into());
    }
    for part in path.split('.') {
        let key = if let Some((key, index)) = part.split_once('[') {
            index.strip_suffix(']')?.parse::<usize>().ok()?;
            key
        } else {
            part
        };
        if public_key(key) == OTHER {
            return None;
        }
    }
    Some(path.into())
}

pub(super) fn unchecked(data: &NbtCompound, consumed: &BTreeSet<String>) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    for (key, value) in &data.entries {
        // The saved id and local position are structural Scene fields.
        if matches!(key.as_str(), "id" | "x" | "y" | "z") {
            continue;
        }
        visit_key(value, "", key, consumed, &mut paths);
    }
    paths
}

fn visit_key(
    value: &NbtValue,
    parent: &str,
    key: &str,
    consumed: &BTreeSet<String>,
    paths: &mut BTreeSet<String>,
) {
    if parent == PISTON_PROPERTIES {
        // Only direct string properties enter the trace. A malformed subtree
        // cannot share a read with a different key containing '.' or brackets.
        if !matches!(value, NbtValue::String(_)) || !consumed.contains(&child_path(parent, key)) {
            paths.insert(public_child(parent, key));
        }
    } else if public_key(key) == OTHER {
        // Keep unknown subtrees opaque; their keys are not decoder paths.
        paths.insert(public_child(parent, key));
    } else {
        visit(value, child_path(parent, key), consumed, paths);
    }
}

fn visit(
    value: &NbtValue,
    path: String,
    consumed: &BTreeSet<String>,
    paths: &mut BTreeSet<String>,
) {
    if matches!(path.as_str(), "Book" | "profile" | "SkullOwner") {
        paths.insert(path);
        return;
    }
    match value {
        NbtValue::Compound(data) if !data.is_empty() => {
            for (key, child) in &data.entries {
                visit_key(child, &path, key, consumed, paths);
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
