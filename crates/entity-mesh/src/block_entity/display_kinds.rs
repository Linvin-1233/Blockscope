use super::*;
use blockscope_entity::{DisplayKind, ResolvedEntity, ResolvedModel, VariantModel};
use blockscope_material::{MaterialSnapshot, ResolvedEntityMaterial};
use blockscope_scene::Entity;

pub(super) fn embedding(resolved: &ResolvedEntity) -> Transform {
    let size = f64::from(resolved.dimensions.width.max(resolved.dimensions.height)).max(1.0);
    Transform::scale([0.53125 / size; 3])
        .then(Transform::rotation_x(-30.0))
        .then(Transform::translation([0.5, 0.2, 0.5]))
}
fn empty_stack(value: Option<&NbtValue>) -> bool {
    let Some(value) = value else {
        return true;
    };
    let Some(data) = compound(Some(value)) else {
        return false;
    };
    data.is_empty()
        || matches!(string(data.get("id")), Some("air" | "minecraft:air"))
        || integer(data.get("count").or_else(|| data.get("Count"))).is_some_and(|count| count <= 0)
}
fn root(resolved: &ResolvedEntity, units: f64) -> Transform {
    Transform::scale([units; 3])
        .then(Transform::rotation_y(180.0 - f64::from(resolved.pose.yaw)))
        .then(Transform::scale([f64::from(resolved.pose.scale); 3]))
}
#[allow(clippy::too_many_arguments)]
pub(super) fn append<E: From<EntityMeshError>>(
    output: &mut DetailOutput,
    target: &mut TextureSet,
    entity: &Entity,
    resolved: &ResolvedEntity,
    material: &ResolvedEntityMaterial,
    entity_textures: &TextureSet,
    blocks: &MaterialSnapshot,
    items: &ItemSnapshot,
    text: Option<&TextSnapshot>,
    version: i32,
    mut emit_text: impl FnMut(&TextureSet, EntityQuad) -> Result<(), E>,
) -> Result<(), E> {
    // Each ordinary renderer starts at its own local origin and uses its own
    // immutable texture table. The spawner transform wraps that entire result.
    let placement = embedding(resolved);
    let mut remap = BTreeMap::new();
    let mut place = |target: &mut TextureSet, source: &TextureSet, mut quad: EntityQuad| {
        quad.texture = copy_texture(target, source, quad.texture, &mut remap)?;
        quad.transform(placement);
        Ok::<_, EntityMeshError>(quad)
    };
    let (quads, source) = match (&resolved.model, &resolved.variant.model) {
        (ResolvedModel::Block, VariantModel::Block(block)) => {
            match crate::block_quads(block, entity, Some(blocks), root(resolved, 1.0)) {
                Some((quads, known)) => {
                    if !known {
                        output.diagnostic(
                            crate::MISSING_MODEL,
                            "spawn_data.entity.BlockState: block model unavailable",
                        );
                    }
                    (quads, blocks.textures())
                }
                None => {
                    output.diagnostic(
                        INVALID_STATE,
                        "spawn_data.entity.BlockState: invalid saved block state",
                    );
                    return Ok(());
                }
            }
        }
        (ResolvedModel::Item, VariantModel::Item(variant)) => {
            let empty = empty_stack(variant.stack.get(&entity.data));
            if entity.id == "minecraft:item" && empty {
                return Ok(());
            }
            let item = if entity.id.ends_with("item_frame") {
                crate::item_frame_quads(entity, variant, Some(items), 0, version, [0.0; 3])
            } else {
                crate::item_entity_quads(
                    variant,
                    entity,
                    Some(items),
                    0,
                    version,
                    root(resolved, 1.0),
                )
            };
            if item.missing_item && !(entity.id.ends_with("item_frame") && empty) {
                output.diagnostic(
                    MISSING_ITEM,
                    "spawn_data.entity.Item: visible item stack/model unavailable",
                );
            }
            if item.missing_special_handler {
                output.diagnostic(
                    MISSING_SPECIAL,
                    "spawn_data.entity.Item: special item geometry unavailable",
                );
            }
            (item.quads, items.textures())
        }
        (ResolvedModel::Painting, VariantModel::Painting(_)) => (
            crate::painting_quads(entity, material, entity_textures, 0, [0.0; 3]),
            entity_textures,
        ),
        (ResolvedModel::Billboard, VariantModel::Billboard(variant)) => {
            let quads = if matches!(
                entity.id.as_str(),
                "minecraft:arrow" | "minecraft:spectral_arrow"
            ) && version < 4671
            {
                crate::projectile::legacy_arrow(resolved, material, 0, [0.0; 3])
            } else {
                vec![crate::billboard_quads(
                    variant,
                    &resolved.state,
                    material,
                    entity_textures,
                    0,
                    root(resolved, 1.0),
                )]
            };
            (quads, entity_textures)
        }
        (ResolvedModel::Display, VariantModel::Display(variant)) => {
            if variant.display_kind == DisplayKind::Item
                && empty_stack(variant.source.get(&entity.data))
            {
                return Ok(());
            }
            let display = if let (DisplayKind::Text, Some(fonts)) = (variant.display_kind, text) {
                // Text can span many batches within a single saved preview.
                crate::display::try_display_quads(
                    entity,
                    variant,
                    Some(blocks),
                    Some(items),
                    text,
                    0,
                    0,
                    version,
                    [0.0; 3],
                    None,
                    |quad| {
                        let quad = place(target, fonts.textures(), quad)?;
                        emit_text(target, quad)
                    },
                )?
            } else {
                crate::display_quads(
                    entity,
                    variant,
                    Some(blocks),
                    Some(items),
                    text,
                    0,
                    0,
                    version,
                    [0.0; 3],
                )
            };
            if display.missing_item {
                output.diagnostic(
                    MISSING_ITEM,
                    "spawn_data.entity.item: item display model unavailable",
                );
            }
            if display.missing_block {
                output.diagnostic(
                    crate::MISSING_MODEL,
                    "spawn_data.entity.block_state: block display model unavailable",
                );
            }
            if display.missing_text {
                output.diagnostic(
                    crate::MISSING_TEXT,
                    "spawn_data.entity.text: font snapshot unavailable",
                );
            }
            if display.missing_special_handler {
                output.diagnostic(
                    MISSING_SPECIAL,
                    "spawn_data.entity.item: special display item geometry unavailable",
                );
            }
            if display.invalid_transform || display.invalid_billboard {
                output.diagnostic(
                    INVALID_STATE,
                    "spawn_data.entity.transformation: invalid display transform/billboard",
                );
            }
            let source = match variant.display_kind {
                DisplayKind::Block => blocks.textures(),
                DisplayKind::Item => items.textures(),
                DisplayKind::Text => match text {
                    Some(text) => text.textures(),
                    None => return Ok(()),
                },
            };
            (display.quads, source)
        }
        (ResolvedModel::Special, VariantModel::Special(variant)) => {
            let special = crate::build_special(
                &crate::SpecialEntityContext {
                    entity,
                    resolved,
                    material,
                    data_version: version,
                    texture_offset: 0,
                },
                &crate::SpecialEntityRegistry::default(),
                &variant.handler,
                root(resolved, 1.0 / 16.0),
            );
            if special.missing_handler {
                // The shared renderer's diagnostic box is not actual saved display geometry.
                output.diagnostic(
                    MISSING_SPECIAL,
                    "spawn_data.entity: special entity handler unavailable",
                );
                return Ok(());
            }
            (special.quads, entity_textures)
        }
        _ => {
            output.diagnostic(
                INVALID_STATE,
                "spawn_data.entity: catalog model kind and renderer variant disagree",
            );
            return Ok(());
        }
    };
    if material.textures.iter().any(|entry| entry.missing) {
        output.missing_texture("spawn_data.entity");
    }
    for quad in quads {
        output.quads.push(place(target, source, quad)?);
    }
    Ok(())
}
