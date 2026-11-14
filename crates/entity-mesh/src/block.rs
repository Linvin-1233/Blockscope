use crate::Transform;
use crate::quad::EntityQuad;
use blockscope_entity::BlockVariant;
use blockscope_material::MaterialSnapshot;
use blockscope_mesh::{BlockCatalog, NO_TEXTURE};
use blockscope_nbt::NbtValue;
use blockscope_scene::{BlockStateKey, Entity};
use std::collections::BTreeMap;

/// Parse a block state from a `BlockState` string or a `Name`/`Properties`
/// compound.
pub fn block_state_from_nbt(value: &NbtValue) -> Option<BlockStateKey> {
    match value {
        NbtValue::String(value) => parse_block_state_string(value),
        NbtValue::Compound(compound) => {
            let name = compound
                .get("Name")
                .or_else(|| compound.get("name"))
                .and_then(string_value)?;
            let mut properties = BTreeMap::new();
            if let Some(values) = compound
                .get("Properties")
                .or_else(|| compound.get("properties"))
                .and_then(|value| match value {
                    NbtValue::Compound(values) => Some(values),
                    _ => None,
                })
            {
                for (key, value) in &values.entries {
                    properties.insert(key.clone(), scalar_string(value));
                }
            }
            Some(BlockStateKey::new(normalize_name(name), properties))
        }
        _ => None,
    }
}

pub fn parse_block_state_string(value: &str) -> Option<BlockStateKey> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let (name, properties) = match value.split_once('[') {
        Some((name, rest)) => {
            let rest = rest.strip_suffix(']').unwrap_or(rest);
            let mut properties = BTreeMap::new();
            for entry in rest.split(',').filter(|entry| !entry.is_empty()) {
                let (key, value) = entry.split_once('=')?;
                properties.insert(key.trim().to_string(), value.trim().to_string());
            }
            (name, properties)
        }
        None => (value, BTreeMap::new()),
    };
    Some(BlockStateKey::new(normalize_name(name), properties))
}

pub fn block_quads(
    variant: &BlockVariant,
    entity: &Entity,
    materials: Option<&MaterialSnapshot>,
    root: Transform,
) -> Option<(Vec<EntityQuad>, bool)> {
    let value = variant.state.get(&entity.data)?;
    let state = block_state_from_nbt(value)?;
    Some(quads_for_state(&state, materials, root, true))
}

/// Build block geometry. `falling_block` centers the model; block displays
/// apply their own transformation elsewhere.
pub fn quads_for_state(
    state: &BlockStateKey,
    materials: Option<&MaterialSnapshot>,
    root: Transform,
    center: bool,
) -> (Vec<EntityQuad>, bool) {
    let Some(materials) = materials else {
        return (Vec::new(), false);
    };
    let block = materials.resolve(state);
    let known = materials.contains(state);
    let mut quads = Vec::with_capacity(block.model.quads.len());
    let transform = if center {
        Transform::translation([-0.5, 0.0, -0.5]).then(root)
    } else {
        root
    };
    for model_quad in &block.model.quads {
        let mut quad = EntityQuad::from_model_quad(
            model_quad,
            1.0 / 16.0,
            model_quad.layer.unwrap_or(block.layer),
        );
        if quad.texture == NO_TEXTURE {
            quad.color = block.color.to_array();
        }
        quad.layer = model_quad.layer.unwrap_or(block.layer);
        quad.transform(transform);
        quads.push(quad);
    }
    (quads, known)
}

pub fn collect_block_states(
    scene: &blockscope_scene::Scene,
    catalog: &blockscope_entity::EntityCatalog,
) -> Vec<BlockStateKey> {
    let mut states = BTreeMap::new();
    for region in &scene.regions {
        let data_version = if region.data_version != 0 {
            region.data_version
        } else {
            scene.metadata.minecraft_data_version
        };
        for entity in &region.entities {
            let resolved = catalog.resolve(entity, data_version);
            let path = match &resolved.variant.model {
                blockscope_entity::VariantModel::Block(block) => Some(&block.state),
                blockscope_entity::VariantModel::Display(display)
                    if display.display_kind == blockscope_entity::DisplayKind::Block =>
                {
                    Some(&display.source)
                }
                _ => None,
            };
            let Some(path) = path else {
                continue;
            };
            let Some(value) = path.get(&entity.data) else {
                continue;
            };
            if let Some(state) = block_state_from_nbt(value) {
                states.insert(state.canonical(), state);
            }
        }
    }
    states.into_values().collect()
}

fn string_value(value: &NbtValue) -> Option<&str> {
    match value {
        NbtValue::String(value) => Some(value),
        _ => None,
    }
}

fn scalar_string(value: &NbtValue) -> String {
    match value {
        NbtValue::String(value) => value.clone(),
        NbtValue::Byte(value) => value.to_string(),
        NbtValue::Short(value) => value.to_string(),
        NbtValue::Int(value) => value.to_string(),
        NbtValue::Long(value) => value.to_string(),
        _ => String::new(),
    }
}

fn normalize_name(name: &str) -> String {
    if name.contains(':') {
        name.to_string()
    } else {
        format!("minecraft:{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::{block_state_from_nbt, parse_block_state_string};
    use blockscope_nbt::{NbtCompound, NbtValue};

    #[test]
    fn parses_block_state_strings() {
        let state = parse_block_state_string("minecraft:oak_log[axis=y]").unwrap();
        assert_eq!(state.name, "minecraft:oak_log");
        assert_eq!(state.properties.get("axis").unwrap(), "y");
        let state = parse_block_state_string("sand").unwrap();
        assert_eq!(state.name, "minecraft:sand");
    }

    #[test]
    fn parses_name_and_properties_compounds() {
        let mut properties = NbtCompound::default();
        properties.insert("honey_level".to_string(), NbtValue::String("5".to_string()));
        let mut compound = NbtCompound::default();
        compound.insert(
            "Name".to_string(),
            NbtValue::String("minecraft:beehive".to_string()),
        );
        compound.insert("Properties".to_string(), NbtValue::Compound(properties));
        let state = block_state_from_nbt(&NbtValue::Compound(compound)).unwrap();
        assert_eq!(state.name, "minecraft:beehive");
        assert_eq!(state.properties.get("honey_level").unwrap(), "5");
    }
}
