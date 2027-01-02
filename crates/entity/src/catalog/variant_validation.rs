use super::*;

pub(super) fn validate_entity_type(
    entity_type: &EntityType,
    families: &BTreeMap<String, families::Family>,
) -> Result<(), EntityCatalogError> {
    if entity_type.id.is_empty() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            "entity id must not be empty",
        ));
    }
    if entity_type.versions.min > entity_type.versions.max.unwrap_or(i32::MAX) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidVersionRange,
            format!("entity '{}' has an inverted version range", entity_type.id),
        ));
    }
    if !entity_type.dimensions.width.is_finite()
        || !entity_type.dimensions.height.is_finite()
        || entity_type.dimensions.width < 0.0
        || entity_type.dimensions.height < 0.0
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!("entity '{}' has invalid dimensions", entity_type.id),
        ));
    }
    if entity_type.variants.is_empty() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!("entity '{}' has no variants", entity_type.id),
        ));
    }

    let mut variant_ids = BTreeSet::new();
    let mut default_seen = false;
    for variant in &entity_type.variants {
        if !variant_ids.insert(variant.id.as_str()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::DuplicateVariant,
                format!(
                    "entity '{}' has duplicate variant '{}'",
                    entity_type.id, variant.id
                ),
            ));
        }
        if variant.id == entity_type.default_variant {
            if variant.when.is_some() {
                return Err(EntityCatalogError::new(
                    EntityCatalogErrorCode::UnknownDefaultVariant,
                    format!(
                        "entity '{}' default variant '{}' must not have a predicate",
                        entity_type.id, variant.id
                    ),
                ));
            }
            default_seen = true;
        }
        if variant.source_version.is_empty() {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "entity '{}' variant '{}' has no source version",
                    entity_type.id, variant.id
                ),
            ));
        }
        if let Some(predicate) = &variant.when {
            validate_predicate(predicate).map_err(|message| {
                EntityCatalogError::new(
                    EntityCatalogErrorCode::InvalidPredicate,
                    format!(
                        "entity '{}' variant '{}': {message}",
                        entity_type.id, variant.id
                    ),
                )
            })?;
        }
        validate_variant(entity_type, variant, families)?;
    }

    if !default_seen {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::UnknownDefaultVariant,
            format!(
                "entity '{}' default variant '{}' does not exist",
                entity_type.id, entity_type.default_variant
            ),
        ));
    }

    let default_index = entity_type
        .variants
        .iter()
        .position(|variant| variant.id == entity_type.default_variant)
        .expect("default_seen guarantees a default variant");
    if default_index + 1 != entity_type.variants.len() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' default variant '{}' must be the last variant",
                entity_type.id, entity_type.default_variant
            ),
        ));
    }
    if entity_type
        .variants
        .iter()
        .any(|variant| variant.id != entity_type.default_variant && variant.when.is_none())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' has a non-default variant without a predicate",
                entity_type.id
            ),
        ));
    }

    Ok(())
}

pub(super) fn validate_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    families: &BTreeMap<String, families::Family>,
) -> Result<(), EntityCatalogError> {
    match &variant.model {
        VariantModel::Parts(parts) => validate_parts_variant(entity_type, variant, parts, families),
        VariantModel::Block(block) => validate_block_variant(entity_type, variant, block),
        VariantModel::Item(item) => validate_item_variant(entity_type, variant, item),
        VariantModel::Painting(painting) => {
            validate_painting_variant(entity_type, variant, painting)
        }
        VariantModel::Billboard(billboard) => {
            validate_billboard_variant(entity_type, variant, billboard)
        }
        VariantModel::Display(display) => validate_display_variant(entity_type, variant, display),
        VariantModel::Special(special) => validate_special_variant(entity_type, variant, special),
    }
}

pub(super) fn validate_parts_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    parts: &PartsVariant,
    families: &BTreeMap<String, families::Family>,
) -> Result<(), EntityCatalogError> {
    let family = families
        .get(&parts.family)
        .map(|f| f.model())
        .ok_or_else(|| {
            EntityCatalogError::new(
                EntityCatalogErrorCode::UnknownModelFamily,
                format!(
                    "entity '{}' variant '{}' references unknown family '{}'",
                    entity_type.id, variant.id, parts.family
                ),
            )
        })?;

    if parts.textures.iter().any(String::is_empty) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an empty texture path",
                entity_type.id, variant.id
            ),
        ));
    }
    // Geometry-free families (markers and other invisible entities) have no
    // texture slots. A textured family must still declare its textures.
    if parts.textures.is_empty() && family_has_geometry(family) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' needs at least one texture",
                entity_type.id, variant.id
            ),
        ));
    }
    if parts.texture_tints.len() > parts.textures.len() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has more texture tints than textures",
                entity_type.id, variant.id
            ),
        ));
    }
    validate_texture_selectors(parts, entity_type, variant)?;
    for overlay in &parts.texture_overlays {
        if overlay.texture >= parts.textures.len() {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidTextureIndex,
                format!(
                    "entity '{}' variant '{}' overlay texture {} exceeds {} textures",
                    entity_type.id,
                    variant.id,
                    overlay.texture,
                    parts.textures.len()
                ),
            ));
        }
    }
    if let Some(tint) = &parts.tint {
        validate_tint(tint, entity_type, variant)?;
    }
    for tint in parts.texture_tints.iter().flatten() {
        validate_tint(tint, entity_type, variant)?;
    }
    if !parts.scale.is_finite() || parts.scale <= 0.0 {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has invalid scale",
                entity_type.id, variant.id
            ),
        ));
    }

    let part_names = family.all_part_names();
    if let Some(pose) = &parts.pose {
        validate_pose(pose, &part_names, entity_type, variant)?;
    }
    validate_composed_scale(parts.pose.as_ref().unwrap_or(&family.pose), parts.scale)?;
    for attachment in &parts.attachments {
        validate_attachment(attachment, &part_names, entity_type, variant)?;
    }
    for part in &family.parts {
        validate_part_textures(part, parts.textures.len(), entity_type, variant)?;
    }

    Ok(())
}

pub(super) fn validate_texture_selectors(
    parts: &PartsVariant,
    entity_type: &EntityType,
    variant: &EntityVariant,
) -> Result<(), EntityCatalogError> {
    let mut slots = BTreeSet::new();
    for selector in &parts.texture_selectors {
        if selector.slot >= parts.textures.len() {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidTextureIndex,
                format!(
                    "entity '{}' variant '{}' selector slot {} exceeds {} textures",
                    entity_type.id,
                    variant.id,
                    selector.slot,
                    parts.textures.len()
                ),
            ));
        }
        if !slots.insert(selector.slot) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "entity '{}' variant '{}' has duplicate selector for texture slot {}",
                    entity_type.id, variant.id, selector.slot
                ),
            ));
        }
        if selector.shift >= 64 || selector.mask == Some(0) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "entity '{}' variant '{}' selector for slot {} has an invalid mask or shift",
                    entity_type.id, variant.id, selector.slot
                ),
            ));
        }
        if selector.cases.is_empty() && selector.default.is_none() {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "entity '{}' variant '{}' selector for slot {} has no cases or default",
                    entity_type.id, variant.id, selector.slot
                ),
            ));
        }
        for (key, path) in &selector.cases {
            if key.is_empty() || path.is_empty() {
                return Err(EntityCatalogError::new(
                    EntityCatalogErrorCode::InvalidModel,
                    format!(
                        "entity '{}' variant '{}' selector for slot {} has an empty case",
                        entity_type.id, variant.id, selector.slot
                    ),
                ));
            }
        }
        if selector.default.as_ref().is_some_and(String::is_empty) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "entity '{}' variant '{}' selector for slot {} has an empty default",
                    entity_type.id, variant.id, selector.slot
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_tint(
    tint: &Tint,
    entity_type: &EntityType,
    variant: &EntityVariant,
) -> Result<(), EntityCatalogError> {
    if matches!(tint, Tint::PackedDye { shift, .. } if *shift >= 64) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an invalid packed dye shift",
                entity_type.id, variant.id
            ),
        ));
    }
    if let Tint::Fixed { color } = tint
        && Rgba::from_hex(color).is_err()
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an invalid fixed tint '{}'",
                entity_type.id, variant.id, color
            ),
        ));
    }
    Ok(())
}

pub(super) fn validate_block_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    block: &BlockVariant,
) -> Result<(), EntityCatalogError> {
    if !block.transform.is_finite() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an invalid block transform",
                entity_type.id, variant.id
            ),
        ));
    }
    if block
        .default_state
        .as_ref()
        .is_some_and(|state| state.trim().is_empty())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an empty default block state",
                entity_type.id, variant.id
            ),
        ));
    }
    Ok(())
}

pub(super) fn validate_item_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    item: &ItemVariant,
) -> Result<(), EntityCatalogError> {
    if !item.transform.is_finite() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an invalid item transform",
                entity_type.id, variant.id
            ),
        ));
    }
    Ok(())
}

pub(super) fn validate_painting_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    painting: &PaintingVariant,
) -> Result<(), EntityCatalogError> {
    if painting.motives.is_empty() || !painting.motives.contains_key(&painting.default_motive) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has no valid default painting motive",
                entity_type.id, variant.id
            ),
        ));
    }
    for (motive, size) in &painting.motives {
        if size.texture.is_empty() || size.width == 0 || size.height == 0 {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "entity '{}' variant '{}' motive '{}' is invalid",
                    entity_type.id, variant.id, motive
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_billboard_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    billboard: &BillboardVariant,
) -> Result<(), EntityCatalogError> {
    if billboard.texture.is_empty()
        || !billboard.size[0].is_finite()
        || !billboard.size[1].is_finite()
        || billboard.size[0] <= 0.0
        || billboard.size[1] <= 0.0
        || !billboard.offset.iter().all(|value| value.is_finite())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an invalid billboard",
                entity_type.id, variant.id
            ),
        ));
    }
    if let Some(tint) = &billboard.tint {
        validate_tint(tint, entity_type, variant)?;
    }
    Ok(())
}

pub(super) fn validate_display_variant(
    _entity_type: &EntityType,
    _variant: &EntityVariant,
    _display: &DisplayVariant,
) -> Result<(), EntityCatalogError> {
    Ok(())
}

pub(super) fn validate_special_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    special: &SpecialVariant,
) -> Result<(), EntityCatalogError> {
    if special.handler.is_empty() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an empty special handler",
                entity_type.id, variant.id
            ),
        ));
    }
    Ok(())
}
