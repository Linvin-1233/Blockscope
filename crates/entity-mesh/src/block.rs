use crate::Transform;
use crate::quad::EntityQuad;
use blockscope_entity::{Attachment, BlockVariant, EntityState};
use blockscope_material::MaterialSnapshot;
use blockscope_mesh::{BlockCatalog, NO_TEXTURE};
use blockscope_nbt::NbtValue;
use blockscope_scene::{BlockStateKey, Entity};
use std::collections::BTreeMap;

mod equipment_block;
#[cfg(feature = "fixture-audit")]
pub use equipment_block::audit_block_equipment_reads;
pub(crate) use equipment_block::equipped_block;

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
    let state = block_variant_state(variant, entity)?;
    Some(quads_for_state(&state, materials, root, true))
}

pub(crate) fn block_variant_state(
    variant: &BlockVariant,
    entity: &Entity,
) -> Option<BlockStateKey> {
    match variant.state.get(&entity.data) {
        Some(value) => block_state_from_nbt(value),
        None => variant
            .default_state
            .as_deref()
            .and_then(parse_block_state_string),
    }
}

pub(crate) fn attachment_state(
    attachment: &Attachment,
    entity: &Entity,
    entity_state: &EntityState,
) -> Option<BlockStateKey> {
    // A numeric flag such as snow-golem `Pumpkin` is not a block state; use the
    // attachment's default state while the predicate decides visibility.
    let mut state = if let Some(state) = &attachment.fixed_state {
        parse_block_state_string(state)
    } else {
        match attachment.source.get(&entity.data) {
            Some(value @ (NbtValue::String(_) | NbtValue::Compound(_))) => {
                block_state_from_nbt(value)
            }
            _ => attachment
                .default_state
                .as_deref()
                .and_then(parse_block_state_string),
        }
    }?;
    entity_state.apply_block_state(&mut state);
    Some(state)
}

/// Build block geometry. `falling_block` centers the model; block displays
/// apply their own transformation elsewhere.
pub fn quads_for_state(
    state: &BlockStateKey,
    materials: Option<&MaterialSnapshot>,
    root: Transform,
    center: bool,
) -> (Vec<EntityQuad>, bool) {
    let mut quads = Vec::new();
    let known = visit_state_quads(state, materials, root, center, |quad| {
        quads.push(quad);
        Ok::<_, std::convert::Infallible>(())
    })
    .unwrap_or_else(|never| match never {});
    (quads, known)
}

pub(crate) fn visit_state_quads<E>(
    state: &BlockStateKey,
    materials: Option<&MaterialSnapshot>,
    root: Transform,
    center: bool,
    mut emit: impl FnMut(EntityQuad) -> Result<(), E>,
) -> Result<bool, E> {
    let Some(materials) = materials else {
        return Ok(false);
    };
    let block = materials.resolve(state);
    let known = materials.contains(state);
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
        emit(quad)?;
    }
    Ok(known)
}

pub fn collect_block_states(
    scene: &blockscope_scene::Scene,
    catalog: &blockscope_entity::EntityCatalog,
) -> Vec<BlockStateKey> {
    states_from_last(crate::prepare::entities::all(scene).rev(), catalog)
}

pub(crate) fn states_from_last<'a>(
    entities: impl Iterator<Item = (&'a Entity, i32)>,
    catalog: &blockscope_entity::EntityCatalog,
) -> Vec<BlockStateKey> {
    let mut states = BTreeMap::new();
    let mut pending = Vec::new();
    for (entity, data_version) in entities {
        let resolved = catalog.resolve(entity, data_version);
        match &resolved.variant.model {
            blockscope_entity::VariantModel::Block(block) => {
                if let Some(state) = block_variant_state(block, entity) {
                    pending.push(state);
                }
            }
            blockscope_entity::VariantModel::Display(display)
                if display.display_kind == blockscope_entity::DisplayKind::Block =>
            {
                if let Some(state) = display
                    .source
                    .get(&entity.data)
                    .and_then(block_state_from_nbt)
                {
                    pending.push(state);
                }
            }
            blockscope_entity::VariantModel::Parts(parts) => {
                if let Some(equipment) = equipped_block(entity, data_version) {
                    let state = equipment.state();
                    pending.push(state.clone());
                }
                for attachment in &parts.attachments {
                    if attachment.kind != blockscope_entity::AttachmentKind::Block {
                        continue;
                    }
                    pending.extend(crate::attachment::block_attachment_states(
                        parts,
                        attachment,
                        entity,
                        &resolved.state,
                        data_version,
                    ));
                }
            }
            _ => {}
        }
        // Unescaped property delimiters can alias distinct states. Last write
        // wins both across entities and within one entity's attachments.
        for state in pending.drain(..).rev() {
            states.entry(state.canonical()).or_insert(state);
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
    use super::{
        block_quads, block_state_from_nbt, block_variant_state, collect_block_states,
        parse_block_state_string,
    };
    use blockscope_entity::{BlockVariant, EntityCatalog, NbtPath, TransformSpec};
    use blockscope_nbt::{NbtCompound, NbtValue};
    use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
    use serde_json::json;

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

    #[test]
    fn saved_block_state_takes_precedence_over_the_default() {
        let variant = BlockVariant {
            state: NbtPath::parse("block_state").unwrap(),
            transform: TransformSpec::default(),
            default_state: Some("minecraft:tnt".to_string()),
        };
        let empty = Entity {
            id: "minecraft:tnt".to_string(),
            local_pos: [0.0; 3],
            rotation: [0.0, 0.0],
            motion: None,
            data: NbtCompound::default(),
        };
        assert_eq!(
            block_variant_state(&variant, &empty),
            Some(parse_block_state_string("minecraft:tnt").unwrap())
        );
        assert!(block_quads(&variant, &empty, None, crate::Transform::IDENTITY).is_some());

        let mut data = NbtCompound::default();
        data.insert(
            "block_state".to_string(),
            NbtValue::String("minecraft:chest[facing=south]".to_string()),
        );
        let saved = Entity { data, ..empty };
        assert_eq!(
            block_variant_state(&variant, &saved),
            Some(parse_block_state_string("minecraft:chest[facing=south]").unwrap())
        );
    }

    #[test]
    fn collects_default_payload_and_tnt_states() {
        let versions = json!({
            "schemaVersion": 1,
            "versions": [{ "label": "1.20", "dataVersion": 3700 }]
        })
        .to_string();
        let models = json!({
            "schemaVersion": 1,
            "families": [{
                "id": "frame",
                "textureSize": [16, 16],
                "sourceVersion": "26.2",
                "reviewed": false,
                "parts": [{ "name": "root", "pivot": [0, 0, 0] }]
            }]
        })
        .to_string();
        let entities = json!({
            "schemaVersion": 1,
            "entities": [
                {
                    "id": "minecraft:chest_minecart",
                    "versions": { "min": 0, "max": null },
                    "category": "misc",
                    "dimensions": { "width": 0.98, "height": 0.7 },
                    "defaultVariant": "default",
                    "variants": [{
                        "id": "default",
                        "model": { "kind": "parts", "family": "frame", "textures": ["entity/test"],
                            "attachments": [{
                                "kind": "block",
                                "source": "DisplayState",
                                "defaultState": "minecraft:chest[facing=north]",
                                "centered": false
                            }] },
                        "reviewed": false,
                        "sourceVersion": "26.2"
                    }]
                },
                {
                    "id": "minecraft:tnt",
                    "versions": { "min": 0, "max": null },
                    "category": "misc",
                    "dimensions": { "width": 0.98, "height": 0.98 },
                    "defaultVariant": "default",
                    "variants": [{
                        "id": "default",
                        "model": { "kind": "block", "state": "block_state", "defaultState": "minecraft:tnt" },
                        "reviewed": false,
                        "sourceVersion": "26.2"
                    }]
                }
            ]
        })
        .to_string();
        let catalog = EntityCatalog::from_json(&versions, &[&entities], &[&models]).unwrap();
        let region = Region {
            name: "main".to_string(),
            origin: [0, 0, 0],
            size: [1, 1, 1],
            data_version: 3700,
            palette: vec![BlockStateKey::simple("minecraft:air")],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            block_entities: Vec::new(),
            entities: vec![
                Entity {
                    id: "minecraft:chest_minecart".to_string(),
                    local_pos: [8.0, 0.0, 8.0],
                    rotation: [0.0, 0.0],
                    motion: None,
                    data: NbtCompound::default(),
                },
                Entity {
                    id: "minecraft:tnt".to_string(),
                    local_pos: [4.0, 0.0, 4.0],
                    rotation: [0.0, 0.0],
                    motion: None,
                    data: NbtCompound::default(),
                },
            ],
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        };
        let scene = Scene::new(
            SceneMetadata {
                litematic_version: 7,
                minecraft_data_version: 3700,
                ..Default::default()
            },
            vec![region],
            Vec::new(),
        )
        .unwrap();

        let states = collect_block_states(&scene, &catalog);
        assert_eq!(
            states,
            vec![
                parse_block_state_string("minecraft:chest[facing=north]").unwrap(),
                parse_block_state_string("minecraft:tnt").unwrap(),
            ]
        );
    }
}
