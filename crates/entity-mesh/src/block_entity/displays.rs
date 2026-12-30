use super::*;
use crate::attachment::block_attachment_states;
use blockscope_entity::{ResolvedModel, VariantModel};
use blockscope_material::{
    EntityMaterialSet, MaterialSet, MaterialSnapshot, ResolvedEntityMaterial,
};
use blockscope_scene::Entity;
use std::sync::Arc;

pub(super) struct DisplaySnapshot {
    catalog: &'static blockscope_entity::EntityCatalog,
    displays: BTreeMap<(usize, usize), PreparedDisplay>,
    textures: TextureSet,
    blocks: MaterialSnapshot,
}

struct PreparedDisplay {
    entity: Entity,
    material: Arc<ResolvedEntityMaterial>,
}

fn visible_spawn_data_key(state: &BlockStateKey) -> Option<&'static str> {
    match name(state) {
        "spawner" => Some("SpawnData"),
        // TrialSpawnerState.hasSpinningMob only enables these two states.
        // The vanilla default for an omitted property is inactive.
        "trial_spawner"
            if matches!(
                state
                    .properties
                    .get("trial_spawner_state")
                    .map(String::as_str),
                Some("waiting_for_players" | "active")
            ) =>
        {
            Some("spawn_data")
        }
        _ => None,
    }
}
fn saved_entity<'a>(state: &BlockStateKey, data: &'a NbtCompound) -> Option<&'a NbtCompound> {
    let spawn_data = compound(data.get(visible_spawn_data_key(state)?))?;
    compound(spawn_data.get("entity"))
}
fn validate_tree(data: &NbtCompound, limits: &EntityMeshLimits) -> Result<(), EntityMeshError> {
    validate_nbt(data)?;
    let mut pending = vec![(data, 0usize)];
    let mut records = 0usize;
    while let Some((data, depth)) = pending.pop() {
        records += 1;
        if depth >= 16 || records > limits.max_entities {
            return Err(EntityMeshError::limit(
                "block display entity nesting exceeds its budget",
            ));
        }
        if let Some(NbtValue::List(passengers)) = data.get("Passengers") {
            if passengers.values.len() > limits.max_entities.saturating_sub(records) {
                return Err(EntityMeshError::limit(
                    "block display passenger count exceeds its budget",
                ));
            }
            for passenger in &passengers.values {
                if let Some(data) = compound(Some(passenger)) {
                    pending.push((data, depth + 1));
                }
            }
        }
    }
    Ok(())
}
fn saved_id(data: &NbtCompound) -> Option<&str> {
    let id = string(data.get("id"))?;
    if id.is_empty() || id.contains("..") || id.contains('/') || id.contains('\\') {
        return None;
    }
    Some(id)
}
fn decode(data: &NbtCompound) -> Option<Entity> {
    let id = saved_id(data)?;
    let mut rotation = [0.0; 2];
    if let Some(NbtValue::List(values)) = data.get("Rotation") {
        for (out, value) in rotation.iter_mut().zip(&values.values) {
            let number = match value {
                NbtValue::Float(v) => Some(*v),
                NbtValue::Double(v) => Some(*v as f32),
                _ => integer(Some(value)).map(|v| v as f32),
            };
            if let Some(number) = number.filter(|n| n.is_finite()) {
                *out = number;
            }
        }
    }
    Some(Entity {
        id: if id.contains(':') {
            id.to_owned()
        } else {
            format!("minecraft:{id}")
        },
        local_pos: [0.0; 3],
        rotation,
        motion: None,
        data: data.clone(),
    })
}
pub(super) fn collect_items(
    state: &BlockStateKey,
    data: &NbtCompound,
    version: i32,
) -> Vec<(ItemStack, i32)> {
    let Some(data) = saved_entity(state, data) else {
        return Vec::new();
    };
    if validate_tree(data, &EntityMeshLimits::default()).is_err() {
        return Vec::new();
    }
    let Some(entity) = decode(data) else {
        return Vec::new();
    };
    let Ok(catalog) = blockscope_entity::EntityCatalog::builtin() else {
        return Vec::new();
    };
    let resolved = catalog.resolve(&entity, version);
    let stacks = match &resolved.variant.model {
        VariantModel::Parts(parts) => parts
            .attachments
            .iter()
            .filter(|a| a.kind == blockscope_entity::AttachmentKind::Item)
            .filter(|a| a.when.as_ref().is_none_or(|p| p.evaluate(&entity)))
            .filter_map(|a| a.source.get(&entity.data))
            .filter_map(|v| super::items::nonempty(v, version))
            .collect(),
        VariantModel::Item(item) => {
            let stack = if entity.id == "minecraft:item" {
                item.stack
                    .get(&entity.data)
                    .and_then(|v| crate::item::dropped_item_stack(v, version))
            } else {
                crate::item::projectile_stack(item, &entity, version)
            };
            stack.into_iter().collect()
        }
        VariantModel::Display(display)
            if display.display_kind == blockscope_entity::DisplayKind::Item =>
        {
            display
                .source
                .get(&entity.data)
                .and_then(|v| super::items::nonempty(v, version))
                .into_iter()
                .collect()
        }
        _ => Vec::new(),
    };
    stacks.into_iter().map(|stack| (stack, version)).collect()
}
pub(super) fn collect_texts(
    state: &BlockStateKey,
    data: &NbtCompound,
    version: i32,
) -> Vec<blockscope_text::TextComponent> {
    use blockscope_text::TextComponent;

    let Some(data) = saved_entity(state, data) else {
        return Vec::new();
    };
    let Some(id) = string(data.get("id")) else {
        return Vec::new();
    };
    let Ok(catalog) = blockscope_entity::EntityCatalog::builtin() else {
        return Vec::new();
    };
    let ids = crate::prepare::builtin_text_entity_ids(catalog);
    let is_text_candidate = if id.contains(':') {
        ids.contains(id)
    } else {
        ids.contains(format!("minecraft:{id}").as_str())
    };
    if !is_text_candidate {
        return Vec::new();
    }
    if validate_tree(data, &EntityMeshLimits::default()).is_err() {
        return Vec::new();
    }
    let Some(entity) = decode(data) else {
        return Vec::new();
    };
    let resolved = catalog.resolve(&entity, version);
    match &resolved.variant.model {
        VariantModel::Display(display)
            if display.display_kind == blockscope_entity::DisplayKind::Text =>
        {
            vec![
                display
                    .source
                    .get(&entity.data)
                    .map(TextComponent::from_nbt)
                    .unwrap_or_else(|| TextComponent::literal("")),
            ]
        }
        VariantModel::Parts(parts) => parts
            .attachments
            .iter()
            .filter(|a| a.kind == blockscope_entity::AttachmentKind::Text)
            .filter(|a| a.when.as_ref().is_none_or(|p| p.evaluate(&entity)))
            .filter_map(|a| a.source.get(&entity.data))
            .map(TextComponent::from_nbt)
            .collect(),
        _ => Vec::new(),
    }
}
/// Decode each saved entity once for preparation and replay. The snapshot keeps
/// one owned entity with its materials; the geometry is generated on demand.
pub(super) fn prepare(
    scene: &Scene,
    source: &AssetSource,
    limits: &EntityMeshLimits,
) -> Result<Option<DisplaySnapshot>, EntityMeshError> {
    let mut records = Vec::new();
    for (r_index, r) in scene.regions.iter().enumerate() {
        let v = version(scene, r);
        for (index, b) in r.block_entities.iter().enumerate() {
            let Ok(Some(state)) = dispatch_state(r, b, v) else {
                continue;
            };
            let Some(saved) = saved_entity(state, &b.data) else {
                continue;
            };
            validate_tree(saved, limits)?;
            if records.len() >= limits.max_entities {
                return Err(EntityMeshError::limit(
                    "internal block display record budget exceeded",
                ));
            }
            if saved_id(saved).is_some() {
                records.push(((r_index, index), saved));
            }
        }
    }
    if records.is_empty() {
        return Ok(None);
    }
    let entities =
        EntityMaterialSet::open(source.fork().map_err(|e| {
            EntityMeshError::new(crate::EntityMeshErrorCode::Internal, e.to_string())
        })?)
        .map_err(|e| EntityMeshError::new(crate::EntityMeshErrorCode::Internal, e.to_string()))?;
    let catalog = blockscope_entity::EntityCatalog::builtin()
        .map_err(|e| EntityMeshError::new(crate::EntityMeshErrorCode::Internal, e.to_string()))?;
    let mut states = Vec::new();
    let mut displays = BTreeMap::new();
    for (key @ (r_index, _), saved) in records {
        let entity = decode(saved).expect("validated display id");
        let v = version(scene, &scene.regions[r_index]);
        let material = entities.resolve(&entity, v);
        let resolved = catalog.resolve(&entity, v);
        match &resolved.variant.model {
            VariantModel::Parts(parts) => states.extend(
                parts
                    .attachments
                    .iter()
                    .filter(|a| a.kind == blockscope_entity::AttachmentKind::Block)
                    .filter(|a| a.when.as_ref().is_none_or(|p| p.evaluate(&entity)))
                    .flat_map(|a| block_attachment_states(parts, a, &entity, &resolved.state, v)),
            ),
            VariantModel::Block(block) => {
                states.extend(crate::block::block_variant_state(block, &entity))
            }
            VariantModel::Display(display)
                if display.display_kind == blockscope_entity::DisplayKind::Block =>
            {
                states.extend(
                    display
                        .source
                        .get(&entity.data)
                        .and_then(crate::block_state_from_nbt),
                )
            }
            _ => (),
        }
        displays.insert(key, PreparedDisplay { entity, material });
    }
    let blocks =
        MaterialSet::open(source.fork().map_err(|e| {
            EntityMeshError::new(crate::EntityMeshErrorCode::Internal, e.to_string())
        })?)
        .map_err(|e| EntityMeshError::new(crate::EntityMeshErrorCode::Internal, e.to_string()))?
        .snapshot(states);
    Ok(Some(DisplaySnapshot {
        catalog,
        displays,
        textures: entities.textures().clone(),
        blocks,
    }))
}
#[allow(clippy::too_many_arguments)]
pub(super) fn append<E: From<EntityMeshError>>(
    output: &mut DetailOutput,
    textures: &mut TextureSet,
    snapshot: Option<&DisplaySnapshot>,
    key: (usize, usize),
    items: &ItemSnapshot,
    text: Option<&TextSnapshot>,
    state: &BlockStateKey,
    data: &NbtCompound,
    version: i32,
    emit_display: impl FnMut(&TextureSet, EntityQuad, FaceMode) -> Result<(), E>,
) -> Result<(), E> {
    let Some(saved) = saved_entity(state, data) else {
        if visible_spawn_data_key(state).is_some() {
            output.diagnostic(
                MISSING_CONTEXT,
                "spawn_data.entity: no saved selected display entity; no random candidate is invented",
            );
        }
        return Ok(());
    };
    let prepared = snapshot.and_then(|snapshot| {
        snapshot
            .displays
            .get(&key)
            .map(|display| (snapshot, display))
    });
    let Some((snapshot, PreparedDisplay { entity, material })) = prepared else {
        let (code, message) = if snapshot.is_none() || saved_id(saved).is_none() {
            (
                INVALID_STATE,
                "spawn_data.entity.id: missing or invalid entity identifier",
            )
        } else {
            (
                crate::MISSING_MODEL,
                "spawn_data.entity: entity material snapshot unavailable",
            )
        };
        output.diagnostic(code, message);
        return Ok(());
    };
    let resolved = snapshot.catalog.resolve(entity, version);
    if !resolved.known {
        output.diagnostic(
            crate::MISSING_MODEL,
            "spawn_data.entity: saved display entity type is not in the model catalog",
        );
        return Ok(());
    }
    let (ResolvedModel::Parts { family }, VariantModel::Parts(parts)) =
        (&resolved.model, &resolved.variant.model)
    else {
        return super::display_kinds::append(
            output,
            textures,
            entity,
            &resolved,
            material,
            &snapshot.textures,
            &snapshot.blocks,
            items,
            text,
            version,
            emit_display,
        );
    };
    // Vanilla renderer spin is transient. Freeze the declared phase at zero,
    // then use the actual saved variant's dimensions, parts, poses and textures.
    let local = Transform::scale([1.0 / 16.0; 3])
        .then(Transform::rotation_y(180.0 - f64::from(resolved.pose.yaw)))
        .then(Transform::scale([f64::from(resolved.pose.scale); 3]))
        .then(Transform::translation(family.translation.map(f64::from)));
    let root = crate::projectile::root(&resolved, [0.0; 3])
        .unwrap_or(local)
        .then(super::display_kinds::embedding(&resolved));
    let built = crate::build_parts(&crate::PartsInput {
        entity,
        state: &resolved.state,
        family,
        parts,
        material,
        pose: &resolved.pose,
        textures: &snapshot.textures,
        texture_offset: 0,
        root,
    });
    if built.missing_textures > 0 {
        output.missing_texture("spawn_data.entity");
    }
    let mut remap = BTreeMap::new();
    for mut q in built.quads {
        q.texture = copy_texture(textures, &snapshot.textures, q.texture, &mut remap)?;
        output.quads.push(q);
    }
    if !parts.attachments.is_empty() {
        let item_offset = u16::try_from(snapshot.blocks.textures().len())
            .map_err(|_| EntityMeshError::limit("display attachment material texture limit"))?;
        let text_offset = item_offset
            .checked_add(
                u16::try_from(items.textures().len())
                    .map_err(|_| EntityMeshError::limit("display attachment item texture limit"))?,
            )
            .ok_or_else(|| EntityMeshError::limit("display attachment texture offset overflow"))?;
        let attachments = crate::build_attachments(
            entity,
            &resolved.state,
            parts,
            &built.part_transforms,
            Some(&snapshot.blocks),
            Some(items),
            text,
            root,
            item_offset,
            text_offset,
            version,
        );
        let mut block_remap = BTreeMap::new();
        let mut item_remap = BTreeMap::new();
        let mut text_remap = BTreeMap::new();
        for mut q in attachments.quads {
            if q.texture != NO_TEXTURE {
                q.texture = if q.texture < item_offset {
                    copy_texture(
                        textures,
                        snapshot.blocks.textures(),
                        q.texture,
                        &mut block_remap,
                    )?
                } else if q.texture < text_offset {
                    copy_texture(
                        textures,
                        items.textures(),
                        q.texture - item_offset,
                        &mut item_remap,
                    )?
                } else if let Some(text) = text {
                    copy_texture(
                        textures,
                        text.textures(),
                        q.texture - text_offset,
                        &mut text_remap,
                    )?
                } else {
                    return Err(
                        EntityMeshError::limit("invalid display attachment text texture").into(),
                    );
                };
            }
            output.quads.push(q);
        }
        if attachments.missing_item {
            output.diagnostic(
                MISSING_ITEM,
                "spawn_data.entity.attachments: visible item model unavailable",
            );
        }
        if attachments.missing_block {
            output.diagnostic(
                crate::MISSING_MODEL,
                "spawn_data.entity.attachments: block model unavailable",
            );
        }
        if attachments.missing_text {
            output.diagnostic(
                crate::MISSING_TEXT,
                "spawn_data.entity.attachments: font snapshot unavailable",
            );
        }
        if attachments.missing_special_handler {
            output.diagnostic(
                MISSING_SPECIAL,
                "spawn_data.entity.attachments: item special handler unavailable",
            );
        }
        if attachments.invalid {
            output.diagnostic(
                INVALID_STATE,
                "spawn_data.entity.attachments: invalid attachment transform",
            );
        }
    }
    // SpawnerRenderer submits only the root state through EntityRenderDispatcher;
    // that dispatcher does not iterate passengers. Their NBT remains bounded above,
    // but no invisible child bodies or fabricated mounting transforms are emitted.
    Ok(())
}
