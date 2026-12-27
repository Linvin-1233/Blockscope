use crate::block::parse_block_state_string;
use blockscope_entity::{Attachment, AttachmentKind, EntityState, PartsVariant};
use blockscope_material::{MaterialKind, MaterialSnapshot};
use blockscope_nbt::NbtValue;
use blockscope_scene::{BlockStateKey, Entity};
use std::collections::BTreeMap;

const OPTIONAL_DISPLAY_STATE: i32 = 4325; // 1.21.5

pub(crate) struct MinecartDisplay {
    saved: Option<BlockStateKey>,
    fallback: Option<BlockStateKey>,
    offset: i32,
}

impl MinecartDisplay {
    pub(crate) fn block_states(self) -> impl Iterator<Item = BlockStateKey> {
        self.saved
            .into_iter()
            .chain(self.fallback)
            .filter(|state| !state.is_air())
    }

    pub(super) fn select(
        mut self,
        materials: Option<&MaterialSnapshot>,
    ) -> Option<(BlockStateKey, i32)> {
        if self
            .saved
            .as_ref()
            .and_then(|state| materials?.info_for(state))
            .is_some_and(|info| info.kind == MaterialKind::Unknown)
        {
            self.saved = None;
        }
        let offset = self.offset;
        self.block_states().next().map(|state| (state, offset))
    }
}

pub(crate) fn minecart_display(
    parts: &PartsVariant,
    attachment: &Attachment,
    entity: &Entity,
    state: &EntityState,
    data_version: i32,
) -> Option<MinecartDisplay> {
    if parts.family != "minecart"
        || attachment.kind != AttachmentKind::Block
        || attachment.fixed_state.is_some()
    {
        return None;
    }
    let offset = attachment.display_offset.as_ref()?;
    let legacy = data_version < OPTIONAL_DISPLAY_STATE;
    let legacy_custom = legacy
        && numeric_int(entity.data.get("CustomDisplayTile")).is_some_and(|flag| flag as i8 != 0);
    let reads_saved = !legacy || legacy_custom;
    let saved = reads_saved
        .then(|| saved_state(attachment.source.get(&entity.data)))
        .flatten();
    // Legacy NbtUtils decodes a missing or unknown state as air; the flag
    // still overrides the subclass's block. The modern codec has no override
    // when decoding fails and reads the offset independently.
    let fallback = if legacy_custom || saved.as_ref().is_some_and(BlockStateKey::is_air) {
        None
    } else {
        attachment
            .default_state
            .as_deref()
            .and_then(parse_block_state_string)
            .map(|mut block| {
                state.apply_block_state(&mut block);
                block
            })
    };
    let offset = if reads_saved {
        numeric_int(offset.source.get(&entity.data)).unwrap_or(if legacy {
            0
        } else {
            offset.default
        })
    } else {
        offset.default
    };
    Some(MinecartDisplay {
        saved,
        fallback,
        offset,
    })
}

fn saved_state(value: Option<&NbtValue>) -> Option<BlockStateKey> {
    let Some(NbtValue::Compound(compound)) = value else {
        return None;
    };
    let Some(NbtValue::String(name)) = compound.get("Name") else {
        return None;
    };
    let (namespace, path) = name.split_once(':').unwrap_or(("minecraft", name));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    if path.is_empty()
        || !namespace.bytes().all(resource_character)
        || !path
            .bytes()
            .all(|byte| resource_character(byte) || byte == b'/')
    {
        return None;
    }

    let mut properties = BTreeMap::new();
    if let Some(NbtValue::Compound(values)) = compound.get("Properties") {
        for (key, value) in &values.entries {
            if let NbtValue::String(value) = value {
                properties.insert(key.clone(), value.clone());
            }
        }
    }
    Some(BlockStateKey::new(
        format!("{namespace}:{path}"),
        properties,
    ))
}

fn resource_character(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
}

fn numeric_int(value: Option<&NbtValue>) -> Option<i32> {
    match value? {
        NbtValue::Byte(value) => Some(i32::from(*value)),
        NbtValue::Short(value) => Some(i32::from(*value)),
        NbtValue::Int(value) => Some(*value),
        NbtValue::Long(value) => Some(*value as i32),
        NbtValue::Float(value) => Some(value.floor() as i32),
        NbtValue::Double(value) => Some(value.floor() as i32),
        _ => None,
    }
}
