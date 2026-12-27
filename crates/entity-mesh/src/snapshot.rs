use crate::Transform;
use crate::block_entity::BlockDetailOwners;
use crate::diagnostics::{
    EntityMeshDiagnostic, INVALID_DISPLAY, MISSING_ITEM, MISSING_MODEL, MISSING_SPECIAL,
    MISSING_TEXT, MISSING_TEXTURE, UNKNOWN_ENTITY,
};
use crate::error::EntityMeshError;
use crate::mesh::{
    EntityKindCounts, EntityMesh, EntityMeshLimits, EntityMeshStatistics, PageBuilder,
};
use crate::parts::{PartsInput, build_parts};
use crate::special::SpecialEntityRegistry;
use crate::texture::TextureSources;
use blockscope_entity::{EntityState, ModelFamily, ResolvedModel, VariantModel};
use blockscope_item::ItemSnapshot;
use blockscope_material::{EntitySnapshot, MaterialSnapshot};
use blockscope_scene::{Bounds, Scene};
use blockscope_text::TextSnapshot;

pub struct EntityMeshInputs<'a> {
    pub materials: Option<&'a MaterialSnapshot>,
    pub entities: &'a EntitySnapshot,
    pub items: Option<&'a ItemSnapshot>,
    pub text: Option<&'a TextSnapshot>,
    pub specials: &'a SpecialEntityRegistry,
    pub limits: EntityMeshLimits,
}

pub fn build_entity_mesh(
    scene: &Scene,
    inputs: &EntityMeshInputs<'_>,
) -> Result<EntityMesh, EntityMeshError> {
    let sign_owners = crate::sign::sign_owners(scene, inputs.limits.max_entities)?;
    build_entity_mesh_for_content(
        scene,
        inputs,
        crate::EntityContentOptions::default(),
        &sign_owners,
        inputs.text,
    )
}

pub(crate) fn build_entity_mesh_for_content(
    scene: &Scene,
    inputs: &EntityMeshInputs<'_>,
    content: crate::EntityContentOptions,
    sign_owners: &BlockDetailOwners,
    audit_text: Option<&TextSnapshot>,
) -> Result<EntityMesh, EntityMeshError> {
    let texture_sources = TextureSources::merge_snapshots(
        inputs.materials,
        inputs.entities,
        inputs.items,
        inputs.text,
    )?;
    let mut builder = PageBuilder::new(inputs.limits.clone());
    let mut statistics = EntityMeshStatistics::default();
    let mut diagnostics = Vec::new();
    let mut bounds = scene.bounds;
    let mut any_geometry = false;

    for region in &scene.regions {
        let data_version = if region.data_version != 0 {
            region.data_version
        } else {
            scene.metadata.minecraft_data_version
        };
        if !content.include_entities {
            continue;
        }
        for (entity_index, entity) in region.entities.iter().enumerate() {
            statistics.entities += 1;
            if statistics.entities as usize > inputs.limits.max_entities {
                return Err(EntityMeshError::limit(format!(
                    "entity mesh exceeds {} entities",
                    inputs.limits.max_entities
                )));
            }
            let resolved = inputs.entities.resolved(entity, data_version);
            if matches!(entity.data.get("Glowing"), Some(blockscope_nbt::NbtValue::Byte(value)) if *value != 0)
            {
                diagnostics.push(EntityMeshDiagnostic::new(
                    &region.name,
                    &entity.id,
                    Some(resolved.variant.id.clone()),
                    entity_index,
                    crate::block_entity::MISSING_CONTEXT,
                    "Glowing: the outline pass and viewer/team context are unavailable; retained surfaces are not an outline",
                ));
            }
            if let Some(reason) = resolved.profile_fallback {
                diagnostics.push(EntityMeshDiagnostic::new(
                    &region.name,
                    &entity.id,
                    Some(resolved.variant.id.clone()),
                    entity_index,
                    "ENTITY_MESH_UNAVAILABLE_PROFILE",
                    reason,
                ));
            }
            let Some(material) = inputs.entities.resolve(entity, data_version) else {
                statistics.missing_models += 1;
                diagnostics.push(EntityMeshDiagnostic::new(
                    &region.name,
                    &resolved.entity_type.id,
                    Some(resolved.variant.id.clone()),
                    entity_index,
                    MISSING_MODEL,
                    "entity material resolution returned no entry",
                ));
                continue;
            };
            if !resolved.known {
                statistics.unknown += 1;
                diagnostics.push(EntityMeshDiagnostic::new(
                    &region.name,
                    &resolved.entity_type.id,
                    Some(resolved.variant.id.clone()),
                    entity_index,
                    UNKNOWN_ENTITY,
                    "unknown entity uses the fallback family",
                ));
            }

            let world = [
                region.origin[0] as f64 + entity.local_pos[0],
                region.origin[1] as f64 + entity.local_pos[1],
                region.origin[2] as f64 + entity.local_pos[2],
            ];
            let origin = match builder.page_origin(world) {
                Ok(origin) => origin,
                Err(error) => {
                    diagnostics.push(EntityMeshDiagnostic::new(
                        &region.name,
                        &resolved.entity_type.id,
                        Some(resolved.variant.id.clone()),
                        entity_index,
                        crate::diagnostics::INVALID_TRANSFORM,
                        error.to_string(),
                    ));
                    continue;
                }
            };

            let mut quads = Vec::new();
            let mut projectile = None;
            match (&resolved.model, &resolved.variant.model) {
                (ResolvedModel::Parts { family }, VariantModel::Parts(parts)) => {
                    statistics.parts += 1;
                    statistics.by_kind.parts += 1;
                    let root = root_transform(
                        Some(family),
                        &resolved.pose,
                        world,
                        1.0 / 16.0,
                        shulker_orientation(&resolved.state),
                    );
                    let root = crate::projectile::root(&resolved, world).unwrap_or(root);
                    let equipped = crate::block::equipped_block(entity, data_version);
                    let mut pose = std::borrow::Cow::Borrowed(&resolved.pose);
                    if equipped
                        .as_ref()
                        .is_some_and(|block| block.hides_sulfur_inner(inputs.materials))
                    {
                        pose.to_mut().hidden_parts.insert("inner_cube".into());
                    }
                    let output = build_parts(&PartsInput {
                        entity,
                        state: &resolved.state,
                        family,
                        parts,
                        material: &material,
                        pose: &pose,
                        textures: &texture_sources.textures,
                        texture_offset: texture_sources.entity_offset,
                        root,
                    });
                    statistics.boxes += output.boxes;
                    statistics.missing_textures += output.missing_textures;
                    if output.missing_textures > 0 {
                        diagnostics.push(EntityMeshDiagnostic::new(
                            &region.name,
                            &resolved.entity_type.id,
                            Some(resolved.variant.id.clone()),
                            entity_index,
                            MISSING_TEXTURE,
                            format!(
                                "{} entity texture slots are missing",
                                output.missing_textures
                            ),
                        ));
                    }
                    quads = output.quads;
                    let mut attachments = crate::attachment::build_attachments(
                        entity,
                        &resolved.state,
                        parts,
                        &output.part_transforms,
                        inputs.materials,
                        inputs.items,
                        inputs.text,
                        root,
                        texture_sources.item_offset,
                        texture_sources.text_offset,
                        data_version,
                    );
                    if let Some(block) = equipped {
                        let issues = block.append(
                            inputs.materials,
                            root,
                            output.part_transforms.get("head").copied(),
                            &mut attachments,
                        );
                        if issues.offline_profile {
                            diagnostics.push(EntityMeshDiagnostic::new(
                                &region.name,
                                &resolved.entity_type.id,
                                Some(resolved.variant.id.clone()),
                                entity_index,
                                crate::block_entity::UNAVAILABLE_PROFILE,
                                "equipment.body.components.minecraft:profile: saved skin unavailable offline; using the bundled default",
                            ));
                        }
                        if issues.missing_atlas {
                            statistics.missing_textures += 1;
                            diagnostics.push(EntityMeshDiagnostic::new(
                                &region.name,
                                &resolved.entity_type.id,
                                Some(resolved.variant.id.clone()),
                                entity_index,
                                MISSING_TEXTURE,
                                "equipment.body: offline skull atlas unavailable; retained static geometry",
                            ));
                        }
                    }
                    statistics.attachments += attachments.attachments;
                    quads.extend(attachments.quads);
                    if attachments.missing_item
                        || attachments.missing_block
                        || attachments.missing_text
                        || attachments.invalid
                    {
                        diagnostics.push(EntityMeshDiagnostic::new(
                            &region.name,
                            &resolved.entity_type.id,
                            Some(resolved.variant.id.clone()),
                            entity_index,
                            crate::diagnostics::INVALID_ATTACHMENT,
                            "one or more entity attachments could not be resolved",
                        ));
                    }
                    if attachments.missing_special_handler {
                        statistics.missing_special_handlers += 1;
                        diagnostics.push(EntityMeshDiagnostic::new(
                            &region.name,
                            &resolved.entity_type.id,
                            Some(resolved.variant.id.clone()),
                            entity_index,
                            MISSING_SPECIAL,
                            "attached item special model has no registered handler",
                        ));
                    }
                }
                (ResolvedModel::Block, VariantModel::Block(block)) => {
                    statistics.by_kind.block += 1;
                    let root = root_transform(None, &resolved.pose, world, 1.0, None);
                    match crate::block::block_quads(block, entity, inputs.materials, root) {
                        Some((block_quads, known)) => {
                            if !known {
                                statistics.missing_models += 1;
                                diagnostics.push(EntityMeshDiagnostic::new(
                                    &region.name,
                                    &resolved.entity_type.id,
                                    Some(resolved.variant.id.clone()),
                                    entity_index,
                                    MISSING_MODEL,
                                    "block entity state was not preloaded in the material snapshot",
                                ));
                            }
                            quads = block_quads;
                        }
                        None => {
                            statistics.missing_models += 1;
                            diagnostics.push(EntityMeshDiagnostic::new(
                                &region.name,
                                &resolved.entity_type.id,
                                Some(resolved.variant.id.clone()),
                                entity_index,
                                MISSING_MODEL,
                                "block entity has no readable block state",
                            ));
                        }
                    }
                }
                (ResolvedModel::Item, VariantModel::Item(item)) => {
                    statistics.by_kind.item += 1;
                    let output = if entity.id.ends_with("item_frame") {
                        crate::item::item_frame_quads(
                            entity,
                            item,
                            inputs.items,
                            texture_sources.item_offset,
                            data_version,
                            world,
                        )
                    } else {
                        let root = root_transform(None, &resolved.pose, world, 1.0, None);
                        // Keep ground geometry in model coordinates until packing: projection
                        // needs the original offsets, while exports retain the saved pose.
                        let root = if let Some(rotation) =
                            crate::item::projectile_camera_rotation(&entity.id, &resolved.state)
                        {
                            projectile = Some((root, rotation));
                            Transform::IDENTITY
                        } else {
                            root
                        };
                        // The verified ItemEntityRenderers use getSpin (age / 20 + bob offset),
                        // independent of saved yaw. At the static zero phase only scale and
                        // world position remain for a verified cluster.
                        let static_drop_root =
                            Transform::scale([f64::from(resolved.pose.scale); 3])
                                .then(Transform::translation(world));
                        crate::item::item_entity_quads_with_static_drop_root(
                            item,
                            entity,
                            inputs.items,
                            texture_sources.item_offset,
                            data_version,
                            root,
                            static_drop_root,
                        )
                    };
                    if output.missing_item {
                        statistics.missing_models += 1;
                        diagnostics.push(EntityMeshDiagnostic::new(
                            &region.name,
                            &resolved.entity_type.id,
                            Some(resolved.variant.id.clone()),
                            entity_index,
                            MISSING_ITEM,
                            "item entity stack is missing or invalid",
                        ));
                    }
                    if output.special {
                        statistics.special += 1;
                    }
                    if output.missing_special_handler {
                        statistics.missing_special_handlers += 1;
                        diagnostics.push(EntityMeshDiagnostic::new(
                            &region.name,
                            &resolved.entity_type.id,
                            Some(resolved.variant.id.clone()),
                            entity_index,
                            MISSING_SPECIAL,
                            "item special model has no registered handler",
                        ));
                    }
                    quads = output.quads;
                }
                (ResolvedModel::Painting, VariantModel::Painting(_)) => {
                    statistics.by_kind.painting += 1;
                    quads = crate::painting::painting_quads(
                        entity,
                        &material,
                        &texture_sources.textures,
                        texture_sources.entity_offset,
                        world,
                    );
                    if material.textures.iter().any(|texture| texture.missing) {
                        statistics.missing_textures += 1;
                        diagnostics.push(EntityMeshDiagnostic::new(
                            &region.name,
                            &resolved.entity_type.id,
                            Some(resolved.variant.id.clone()),
                            entity_index,
                            MISSING_TEXTURE,
                            "painting motive texture is missing",
                        ));
                    }
                }
                (ResolvedModel::Billboard, VariantModel::Billboard(billboard)) => {
                    statistics.by_kind.billboard += 1;
                    if matches!(
                        entity.id.as_str(),
                        "minecraft:arrow" | "minecraft:spectral_arrow"
                    ) && data_version < 4671
                    {
                        quads = crate::projectile::legacy_arrow(
                            &resolved,
                            &material,
                            texture_sources.entity_offset,
                            world,
                        );
                    } else {
                        let root = root_transform(None, &resolved.pose, world, 1.0, None);
                        quads.push(crate::billboard::billboard_quads(
                            billboard,
                            &resolved.state,
                            &material,
                            &texture_sources.textures,
                            texture_sources.entity_offset,
                            root,
                        ));
                        if material.textures.iter().any(|texture| texture.missing) {
                            statistics.missing_textures += 1;
                            diagnostics.push(EntityMeshDiagnostic::new(
                                &region.name,
                                &resolved.entity_type.id,
                                Some(resolved.variant.id.clone()),
                                entity_index,
                                MISSING_TEXTURE,
                                "billboard texture is missing",
                            ));
                        }
                    }
                }
                (ResolvedModel::Display, VariantModel::Display(display)) => {
                    statistics.by_kind.display += 1;
                    let output = crate::display::display_quads(
                        entity,
                        display,
                        inputs.materials,
                        inputs.items,
                        inputs.text,
                        texture_sources.item_offset,
                        texture_sources.text_offset,
                        data_version,
                        world,
                    );
                    if output.missing_item || output.missing_block {
                        statistics.missing_models += 1;
                        diagnostics.push(EntityMeshDiagnostic::new(
                            &region.name,
                            &resolved.entity_type.id,
                            Some(resolved.variant.id.clone()),
                            entity_index,
                            MISSING_ITEM,
                            "display content is missing or invalid",
                        ));
                    }
                    if output.missing_text {
                        statistics.missing_models += 1;
                        diagnostics.push(EntityMeshDiagnostic::new(
                            &region.name,
                            &resolved.entity_type.id,
                            Some(resolved.variant.id.clone()),
                            entity_index,
                            MISSING_TEXT,
                            "text display content is not available",
                        ));
                    }
                    if output.special {
                        statistics.special += 1;
                    }
                    if output.missing_special_handler {
                        statistics.missing_special_handlers += 1;
                        diagnostics.push(EntityMeshDiagnostic::new(
                            &region.name,
                            &resolved.entity_type.id,
                            Some(resolved.variant.id.clone()),
                            entity_index,
                            MISSING_SPECIAL,
                            "display item special model has no registered handler",
                        ));
                    }
                    if output.invalid_transform || output.invalid_billboard {
                        diagnostics.push(EntityMeshDiagnostic::new(
                            &region.name,
                            &resolved.entity_type.id,
                            Some(resolved.variant.id.clone()),
                            entity_index,
                            INVALID_DISPLAY,
                            "display transformation or billboard value is invalid",
                        ));
                    }
                    quads = output.quads;
                }
                (ResolvedModel::Special, VariantModel::Special(special)) => {
                    statistics.by_kind.special += 1;
                    statistics.special += 1;
                    let root = root_transform(None, &resolved.pose, world, 1.0 / 16.0, None);
                    let output = crate::special::build_special(
                        &crate::special::SpecialEntityContext {
                            entity,
                            resolved: &resolved,
                            material: &material,
                            data_version,
                            texture_offset: texture_sources.entity_offset,
                        },
                        inputs.specials,
                        &special.handler,
                        root,
                    );
                    quads = output.quads;
                    if output.missing_handler {
                        statistics.missing_special_handlers += 1;
                        diagnostics.push(EntityMeshDiagnostic::new(
                            &region.name,
                            &resolved.entity_type.id,
                            Some(resolved.variant.id.clone()),
                            entity_index,
                            MISSING_SPECIAL,
                            format!("special handler '{}' is not registered", special.handler),
                        ));
                    }
                }
                (_, model) => {
                    count_kind(&mut statistics.by_kind, model);
                    if matches!(model, VariantModel::Special(_)) {
                        statistics.special += 1;
                    }
                }
            }

            if quads.is_empty() {
                continue;
            }
            any_geometry = true;
            if let Some((fixed, rotation)) = projectile {
                let pivot = std::array::from_fn(|a| (world[a] - f64::from(origin[a])) as f32);
                let scale = Transform::scale([f64::from(resolved.pose.scale); 3]);
                let local = rotation.then(scale);
                let mut radius_squared = 0.0_f64;
                for mut quad in quads {
                    let offsets = quad.positions.map(|position| {
                        let offset = local.apply_vector(position);
                        radius_squared = radius_squared.max(offset.iter().map(|x| x * x).sum());
                        offset.map(|v| v as f32)
                    });
                    let model = blockscope_mesh::ModelBillboard {
                        pivot,
                        offsets,
                        normal: rotation.apply_vector(quad.normal).map(|v| v as f32),
                    };
                    quad.transform(fixed);
                    builder.push_with_model(origin, &quad, Some(model))?;
                }
                // Any vertex can sweep around the entity origin, including ground translations.
                let radius = radius_squared.sqrt();
                grow_bounds(
                    &mut bounds,
                    &[world.map(|x| x - radius), world.map(|x| x + radius)],
                );
            } else {
                for quad in &quads {
                    grow_bounds(&mut bounds, &quad.positions);
                    builder.push_entity(origin, quad)?;
                }
            }
            statistics.rendered += 1;
        }
    }

    for (region_index, region) in scene
        .regions
        .iter()
        .enumerate()
        .filter(|_| content.include_block_entity_details)
    {
        let version = crate::block_entity::version(scene, region);
        for (index, entity) in region.block_entities.iter().enumerate() {
            if let Some(materials) = inputs.materials
                && let Some(diagnostic) = crate::block_entity::missing_static_skull_diagnostic(
                    region, entity, index, version, materials,
                )
            {
                statistics.missing_textures += 1;
                diagnostics.push(diagnostic);
            }
            let Some(geometry) = crate::sign::sign_at(region, entity, version) else {
                continue;
            };
            let position = entity.world_pos(region.origin);
            let visible = sign_owners.owns(region_index, position);
            let world = position.map(|v| v as f64);
            if visible {
                for quad in geometry.model().quads {
                    grow_bounds(
                        &mut bounds,
                        &quad
                            .vertices
                            .map(|p| std::array::from_fn(|a| world[a] + f64::from(p[a]) / 16.0)),
                    );
                    any_geometry = true;
                }
            }
            if !crate::sign::has_text_tags(&entity.data) {
                continue;
            }
            let Some(text) = (if visible { inputs.text } else { audit_text }) else {
                diagnostics.push(EntityMeshDiagnostic::new(
                    &region.name,
                    &entity.id,
                    None,
                    index,
                    MISSING_TEXT,
                    "sign font snapshot unavailable",
                ));
                continue;
            };
            let output = crate::sign::sign_quads(
                geometry,
                &entity.data,
                text,
                visible.then_some(texture_sources.text_offset),
            );
            if output.missing_resources {
                diagnostics.push(EntityMeshDiagnostic::new(
                    &region.name,
                    &entity.id,
                    None,
                    index,
                    MISSING_TEXT,
                    "sign font or glyph resources are unavailable",
                ));
            }
            if !visible {
                continue;
            }
            let origin = builder.page_origin(world)?;
            for mut quad in output.quads {
                quad.transform(Transform::translation(world));
                grow_bounds(&mut bounds, &quad.positions);
                any_geometry = true;
                builder.push_entity(origin, &quad)?;
            }
        }
    }
    let pages = builder.finish();
    statistics.pages = pages.len() as u64;
    statistics.quads = pages.iter().map(|page| page.quads.len() as u64).sum();
    statistics.vertices = statistics.quads * 4;
    for page in &pages {
        for quad in &page.quads {
            match quad.layer {
                blockscope_mesh::RenderLayer::Opaque => statistics.opaque_quads += 1,
                blockscope_mesh::RenderLayer::Cutout => statistics.cutout_quads += 1,
                blockscope_mesh::RenderLayer::Translucent => statistics.translucent_quads += 1,
            }
            if quad.billboard != blockscope_mesh::BillboardMode::None {
                statistics.billboards += 1;
            }
        }
    }
    if !any_geometry {
        bounds = scene.bounds;
    }

    Ok(EntityMesh {
        pages,
        textures: texture_sources.textures,
        statistics,
        bounds,
        diagnostics,
    })
}

/// Vanilla rotates the shulker around the block-centered hinge `(0,0.5,0)`.
fn shulker_orientation(state: &EntityState) -> Option<Transform> {
    let EntityState::Shulker(shulker) = state else {
        return None;
    };
    let pivot = [0.0, 0.5, 0.0];
    Some(
        Transform::translation([-pivot[0], -pivot[1], -pivot[2]])
            .then(Transform::quaternion(shulker.orientation_quaternion()))
            .then(Transform::translation(pivot)),
    )
}

fn root_transform(
    family: Option<&ModelFamily>,
    pose: &blockscope_entity::ResolvedPose,
    world: [f64; 3],
    unit_scale: f64,
    orientation: Option<Transform>,
) -> Transform {
    let mut root = Transform::scale([unit_scale; 3]);
    if let Some(orientation) = orientation {
        root = root.then(orientation);
    }
    root = root.then(Transform::rotation_y(180.0 - f64::from(pose.yaw)));
    root = root.then(Transform::scale([
        f64::from(pose.scale),
        f64::from(pose.scale),
        f64::from(pose.scale),
    ]));
    if let Some(family) = family {
        root = root.then(Transform::translation(family.translation.map(f64::from)));
    }
    root.then(Transform::translation(world))
}

fn count_kind(counts: &mut EntityKindCounts, model: &VariantModel) {
    match model {
        VariantModel::Parts(_) => counts.parts += 1,
        VariantModel::Block(_) => counts.block += 1,
        VariantModel::Item(_) => counts.item += 1,
        VariantModel::Painting(_) => counts.painting += 1,
        VariantModel::Billboard(_) => counts.billboard += 1,
        VariantModel::Display(_) => counts.display += 1,
        VariantModel::Special(_) => counts.special += 1,
    }
}

fn grow_bounds(bounds: &mut Bounds, positions: &[[f64; 3]]) {
    for position in positions {
        for (axis, value) in position.iter().enumerate() {
            if !value.is_finite() {
                continue;
            }
            let min = value.floor();
            let max = value.ceil();
            if let Some(value) = finite_to_i64(min) {
                bounds.min[axis] = bounds.min[axis].min(value);
            }
            if let Some(value) = finite_to_i64(max) {
                bounds.max_exclusive[axis] = bounds.max_exclusive[axis].max(value);
            }
            if bounds.max_exclusive[axis] <= bounds.min[axis] {
                bounds.max_exclusive[axis] = bounds.min[axis].saturating_add(1);
            }
        }
    }
}

fn finite_to_i64(value: f64) -> Option<i64> {
    if value.is_finite() && value >= i64::MIN as f64 && value <= i64::MAX as f64 {
        Some(value as i64)
    } else {
        None
    }
}
