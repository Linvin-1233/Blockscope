use super::*;

pub(super) fn validate_pose(
    pose: &PoseRules,
    part_names: &[&str],
    entity_type: &EntityType,
    variant: &EntityVariant,
) -> Result<(), EntityCatalogError> {
    let contains = |name: &str| part_names.contains(&name);
    for part in &pose.hidden_parts {
        if !contains(part) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' hidden part '{}' does not exist",
                    entity_type.id, variant.id, part
                ),
            ));
        }
    }
    if let Some(head) = &pose.head_part
        && !contains(head)
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidPose,
            format!(
                "entity '{}' variant '{}' head part '{}' does not exist",
                entity_type.id, variant.id, head
            ),
        ));
    }
    for (part, rotation) in &pose.fixed_rotations {
        if !contains(part) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' fixed pose part '{}' does not exist",
                    entity_type.id, variant.id, part
                ),
            ));
        }
        if !rotation.iter().all(|value| value.is_finite()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' fixed pose part '{}' has a non-finite rotation",
                    entity_type.id, variant.id, part
                ),
            ));
        }
    }
    for binding in &pose.part_bindings {
        if !contains(&binding.part) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' pose part '{}' does not exist",
                    entity_type.id, variant.id, binding.part
                ),
            ));
        }
        if !binding.default.iter().all(|value| value.is_finite()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' pose part '{}' has a non-finite default",
                    entity_type.id, variant.id, binding.part
                ),
            ));
        }
    }
    for binding in &pose.visibility_bindings {
        if !contains(&binding.part) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' visibility part '{}' does not exist",
                    entity_type.id, variant.id, binding.part
                ),
            ));
        }
    }
    for binding in &pose.scale_bindings {
        if !binding.scale.is_finite() || binding.scale <= 0.0 {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' has an invalid scale binding",
                    entity_type.id, variant.id
                ),
            ));
        }
    }
    validate_numeric_scales(pose)?;
    Ok(())
}

pub(super) fn validate_composed_scale(
    pose: &PoseRules,
    base_scale: f32,
) -> Result<(), EntityCatalogError> {
    let mut range = [base_scale; 2];
    let conditional_ranges = pose
        .scale_bindings
        .iter()
        .map(|binding| [binding.scale.min(1.0), binding.scale.max(1.0)]);
    let numeric_ranges = pose.numeric_scale_bindings.iter().map(|binding| {
        let endpoints = binding
            .clamp
            .map(|value| value as f32 * binding.multiplier + binding.addend);
        [
            endpoints[0].min(endpoints[1]),
            endpoints[0].max(endpoints[1]),
        ]
    });
    // Include skipped conditional bindings, and check every intermediate f32 product.
    for factors in conditional_ranges.chain(numeric_ranges) {
        range = [range[0] * factors[0], range[1] * factors[1]];
        if range
            .iter()
            .any(|scale| !scale.is_finite() || *scale <= 0.0)
        {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                "composed scale must remain finite and positive for every binding",
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_numeric_scales(pose: &PoseRules) -> Result<(), EntityCatalogError> {
    for binding in &pose.numeric_scale_bindings {
        let valid = binding.clamp[0] <= binding.clamp[1]
            && binding.multiplier.is_finite()
            && binding.addend.is_finite()
            && binding.clamp.iter().all(|value| {
                let scale = *value as f32 * binding.multiplier + binding.addend;
                scale.is_finite() && scale > 0.0
            });
        if !valid {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                "numeric scale binding requires an ordered clamp and finite positive endpoint scales",
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_attachment(
    attachment: &Attachment,
    part_names: &[&str],
    entity_type: &EntityType,
    variant: &EntityVariant,
) -> Result<(), EntityCatalogError> {
    if let Some(part) = &attachment.part
        && !part_names.contains(&part.as_str())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidAttachment,
            format!(
                "entity '{}' variant '{}' attachment part '{}' does not exist",
                entity_type.id, variant.id, part
            ),
        ));
    }
    if !attachment.transform.is_finite() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidAttachment,
            format!(
                "entity '{}' variant '{}' has an invalid attachment transform",
                entity_type.id, variant.id
            ),
        ));
    }
    if let Some(predicate) = &attachment.when {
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
    let block_only = attachment.default_state.is_some() || attachment.display_offset.is_some();
    if block_only && attachment.kind != crate::attachment::AttachmentKind::Block {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidAttachment,
            format!(
                "entity '{}' variant '{}' uses block fields on a non-block attachment",
                entity_type.id, variant.id
            ),
        ));
    }
    if attachment
        .default_state
        .as_ref()
        .is_some_and(|state| state.trim().is_empty())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidAttachment,
            format!(
                "entity '{}' variant '{}' has an empty default block state",
                entity_type.id, variant.id
            ),
        ));
    }
    Ok(())
}

pub(super) fn family_has_geometry(family: &ModelFamily) -> bool {
    fn part_has_boxes(part: &ModelPart) -> bool {
        !part.boxes.is_empty() || part.children.iter().any(part_has_boxes)
    }
    family.parts.iter().any(part_has_boxes)
}

pub(super) fn validate_part_textures(
    part: &ModelPart,
    texture_count: usize,
    entity_type: &EntityType,
    variant: &EntityVariant,
) -> Result<(), EntityCatalogError> {
    for model_box in &part.boxes {
        if model_box.texture >= texture_count {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidTextureIndex,
                format!(
                    "entity '{}' variant '{}' box texture {} exceeds {} textures",
                    entity_type.id, variant.id, model_box.texture, texture_count
                ),
            ));
        }
    }
    for child in &part.children {
        validate_part_textures(child, texture_count, entity_type, variant)?;
    }
    Ok(())
}

pub(super) fn validate_family(family: &ModelFamily) -> Result<(), EntityCatalogError> {
    if family.id.is_empty() || family.source_version.is_empty() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            "model family id and source version must not be empty",
        ));
    }
    if family.texture_size.contains(&0)
        || family.texture_sizes.values().any(|size| size.contains(&0))
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!("model family '{}' has a zero texture size", family.id),
        ));
    }
    if !family.translation.iter().all(|value| value.is_finite()) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!("model family '{}' has a non-finite translation", family.id),
        ));
    }
    if family.parts.is_empty() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!("model family '{}' has no parts", family.id),
        ));
    }

    let mut names = BTreeSet::new();
    for part in &family.parts {
        validate_part(part, &mut names, family)?;
    }
    if let Some(head) = &family.pose.head_part
        && !names.contains(head.as_str())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidPose,
            format!(
                "model family '{}' head part '{}' does not exist",
                family.id, head
            ),
        ));
    }
    for part in &family.pose.hidden_parts {
        if !names.contains(part.as_str()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "model family '{}' hidden part '{}' does not exist",
                    family.id, part
                ),
            ));
        }
    }
    for binding in &family.pose.part_bindings {
        if !names.contains(binding.part.as_str()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "model family '{}' pose part '{}' does not exist",
                    family.id, binding.part
                ),
            ));
        }
        if !binding.default.iter().all(|value| value.is_finite()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "model family '{}' pose part '{}' has a non-finite default",
                    family.id, binding.part
                ),
            ));
        }
    }
    for binding in &family.pose.visibility_bindings {
        if !names.contains(binding.part.as_str()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "model family '{}' visibility part '{}' does not exist",
                    family.id, binding.part
                ),
            ));
        }
    }
    for binding in &family.pose.scale_bindings {
        if !binding.scale.is_finite() || binding.scale <= 0.0 {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!("model family '{}' has an invalid scale binding", family.id),
            ));
        }
    }
    validate_numeric_scales(&family.pose)?;
    Ok(())
}

pub(super) fn validate_part(
    part: &ModelPart,
    names: &mut BTreeSet<String>,
    family: &ModelFamily,
) -> Result<(), EntityCatalogError> {
    if part.name.is_empty() || !names.insert(part.name.clone()) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "model family '{}' has a duplicate or empty part name",
                family.id
            ),
        ));
    }
    if !part.pivot.iter().all(|value| value.is_finite())
        || !part.rotation.iter().all(|value| value.is_finite())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "model family '{}' part '{}' has non-finite values",
                family.id, part.name
            ),
        ));
    }
    if part
        .scale
        .iter()
        .any(|value| !value.is_finite() || *value == 0.0)
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "model family '{}' part '{}' has invalid scale",
                family.id, part.name
            ),
        ));
    }
    if let Some(predicate) = &part.visible_when {
        validate_predicate(predicate).map_err(|message| {
            EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPredicate,
                format!(
                    "model family '{}' part '{}': {message}",
                    family.id, part.name
                ),
            )
        })?;
    }
    for model_box in &part.boxes {
        validate_box(model_box, family, &part.name)?;
    }
    for child in &part.children {
        validate_part(child, names, family)?;
    }
    Ok(())
}

pub(super) fn validate_box(
    model_box: &ModelBox,
    family: &ModelFamily,
    part_name: &str,
) -> Result<(), EntityCatalogError> {
    if !model_box.from.iter().all(|value| value.is_finite())
        || !model_box.to.iter().all(|value| value.is_finite())
        || !model_box.uv.iter().all(|value| value.is_finite())
        || !model_box
            .uv_scale
            .iter()
            .all(|value| value.is_finite() && *value > 0.0)
        || !model_box.inflate.is_finite()
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "model family '{}' part '{}' has an invalid box",
                family.id, part_name
            ),
        ));
    }
    for axis in 0..3 {
        if model_box.from[axis] > model_box.to[axis] {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "model family '{}' part '{}' has from > to on axis {axis}",
                    family.id, part_name
                ),
            ));
        }
    }
    if let Some(predicate) = &model_box.visible_when {
        validate_predicate(predicate).map_err(|message| {
            EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPredicate,
                format!(
                    "model family '{}' part '{}': {message}",
                    family.id, part_name
                ),
            )
        })?;
    }
    Ok(())
}

pub(super) fn validate_predicate(predicate: &Predicate) -> Result<(), String> {
    predicate.validate()
}

pub(super) trait FiniteTransform {
    fn is_finite(&self) -> bool;
}

impl FiniteTransform for crate::attachment::TransformSpec {
    fn is_finite(&self) -> bool {
        self.translation.iter().all(|value| value.is_finite())
            && self.rotation.iter().all(|value| value.is_finite())
            && self.scale.iter().all(|value| value.is_finite())
    }
}
