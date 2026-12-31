use crate::diagnostics::{
    EntityMeshDiagnostic, INVALID_DISPLAY, MISSING_ITEM, MISSING_MODEL, MISSING_SPECIAL,
    MISSING_TEXT, MISSING_TEXTURE, UNKNOWN_ENTITY,
};
use crate::error::EntityMeshError;
use crate::mesh::{
    EntityKindCounts, EntityMesh, EntityMeshLimits, EntityMeshStatistics, FaceMode, PageBuilder,
    page_origin,
};
use crate::parts::{PartsInput, build_parts};
use crate::sign::SignAudit;
use crate::special::SpecialEntityRegistry;
use crate::texture::{TextureOffsets, TextureSources};
use crate::{EntityQuad, Transform};
use blockscope_entity::{EntityState, ModelFamily, ResolvedModel, VariantModel};
use blockscope_item::ItemSnapshot;
use blockscope_material::{EntitySnapshot, MaterialSnapshot, TextureSet};
use blockscope_mesh::BillboardMode;
use blockscope_scene::{Bounds, Scene};
use blockscope_text::TextSnapshot;
mod templates;
pub(crate) use templates::{Template, Templates};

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
    let signs = SignAudit {
        owners: crate::sign::sign_owners(scene, inputs.limits.max_entities)?,
        text: None,
    };
    build_entity_mesh_for_content(
        scene,
        inputs,
        crate::EntityContentOptions::default(),
        &signs,
    )
}

pub(crate) fn build_entity_mesh_for_content(
    scene: &Scene,
    inputs: &EntityMeshInputs<'_>,
    content: crate::EntityContentOptions,
    signs: &SignAudit,
) -> Result<EntityMesh, EntityMeshError> {
    let texture_sources = TextureSources::merge_snapshots(
        inputs.materials,
        inputs.entities,
        inputs.items,
        inputs.text,
    )?;
    let mut builder = PageBuilder::new(inputs.limits.clone());
    let mut summary = visit_records::<true, _>(
        scene,
        inputs,
        &texture_sources.textures,
        texture_sources.offsets(),
        signs,
        &Templates::default(),
        records(scene, content),
        |_, origin, quad, mode| builder.push_face(origin, quad, mode),
    )?;
    let pages = builder.finish();
    summary.statistics.pages = pages.len() as u64;
    Ok(EntityMesh {
        pages,
        textures: texture_sources.textures,
        statistics: summary.statistics,
        bounds: summary.bounds,
        diagnostics: summary.diagnostics,
    })
}

pub(crate) struct Summary {
    pub statistics: EntityMeshStatistics,
    pub bounds: Bounds,
    pub diagnostics: Vec<EntityMeshDiagnostic>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Record {
    Entity(usize, usize),
    Block(usize, usize),
}

pub(crate) fn records(
    scene: &Scene,
    content: crate::EntityContentOptions,
) -> impl Iterator<Item = Record> + '_ {
    let regions = scene.regions.iter().enumerate();
    let entities = regions
        .clone()
        .filter(move |_| content.include_entities)
        .flat_map(move |(r, _)| (0..scene.entity_count(r)).map(move |i| Record::Entity(r, i)));
    let blocks = regions
        .filter(move |_| content.include_block_entity_details)
        .flat_map(|(r, region)| (0..region.block_entities.len()).map(move |i| Record::Block(r, i)));
    entities.chain(blocks)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn visit_records<const REPORT: bool, E: From<EntityMeshError>>(
    scene: &Scene,
    inputs: &EntityMeshInputs<'_>,
    textures: &TextureSet,
    offsets: TextureOffsets,
    signs: &SignAudit,
    templates: &Templates,
    records: impl IntoIterator<Item = Record>,
    mut emit: impl FnMut(Record, [i32; 3], &EntityQuad, FaceMode) -> Result<(), E>,
) -> Result<Summary, E> {
    let mut statistics = EntityMeshStatistics::default();
    let mut diagnostics = Vec::new();
    let mut bounds = scene.bounds;
    for record in records {
        let mut submit = |origin,
                          (quad, mode): (&EntityQuad, FaceMode),
                          statistics: &mut EntityMeshStatistics,
                          bounds: &mut Bounds| {
            if REPORT {
                grow_bounds(bounds, &quad.positions);
            }
            emit(record, origin, quad, mode)?;
            statistics.add_quad(quad.layer);
            statistics.billboards += u64::from(quad.billboard != BillboardMode::None);
            Ok::<_, E>(())
        };
        if let Record::Entity(r, entity_index) = record {
            let region = &scene.regions[r];
            let instance = scene
                .entity_instances
                .get(r)
                .and_then(|list| list.get(entity_index));
            let id = instance.map_or(entity_index, |i| i.template() as usize);
            let entity = &region.entities[id];
            let pos = instance.map_or(entity.local_pos, |i| i.position);
            let world = std::array::from_fn(|a| region.origin[a] as f64 + pos[a]);
            let data_version = crate::block_entity::version(scene, region);
            statistics.entities += 1;
            if statistics.entities as usize > inputs.limits.max_entities {
                return Err(EntityMeshError::limit(format!(
                    "entity mesh exceeds {} entities",
                    inputs.limits.max_entities
                ))
                .into());
            }
            let scale = instance.and_then(|i| i.scale());
            if let Some(template) = templates.get(r, id)
                && (scale.is_none() || scale == template.scale)
                && let Ok(origin) = page_origin(world)
            {
                let place = |quad: &EntityQuad| emit(record, origin, quad, template.mode);
                template.place::<REPORT, E>(world, &mut bounds, &mut statistics, place)?;
                continue;
            }
            let resolved = inputs.entities.resolved(entity, data_version);
            if REPORT
                && matches!(entity.data.get("Glowing"), Some(blockscope_nbt::NbtValue::Byte(value)) if *value != 0)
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
            if REPORT && let Some(reason) = resolved.profile_fallback {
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
            if REPORT && !resolved.known {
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

            let origin = match page_origin(world) {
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
                        textures,
                        texture_offset: offsets.entity,
                        root,
                    });
                    statistics.boxes += output.boxes;
                    statistics.missing_textures += output.missing_textures;
                    if REPORT && output.missing_textures > 0 {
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
                        offsets.item,
                        offsets.text,
                        data_version,
                    );
                    if let Some(block) = equipped {
                        let issues = block.append(
                            inputs.materials,
                            root,
                            output.part_transforms.get("head").copied(),
                            &mut attachments,
                        );
                        if REPORT && issues.offline_profile {
                            diagnostics.push(EntityMeshDiagnostic::new(
                                &region.name,
                                &resolved.entity_type.id,
                                Some(resolved.variant.id.clone()),
                                entity_index,
                                crate::block_entity::UNAVAILABLE_PROFILE,
                                "equipment.body.components.minecraft:profile: saved skin unavailable offline; using the bundled default",
                            ));
                        }
                        if REPORT && issues.missing_atlas {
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
                    if REPORT
                        && (attachments.missing_item
                            || attachments.missing_block
                            || attachments.missing_text
                            || attachments.invalid)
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
                    if REPORT && attachments.missing_special_handler {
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
                            if REPORT && !known {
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
                            offsets.item,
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
                            offsets.item,
                            data_version,
                            root,
                            static_drop_root,
                        )
                    };
                    if REPORT && output.missing_item {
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
                    if REPORT && output.missing_special_handler {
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
                        textures,
                        offsets.entity,
                        world,
                    );
                    if REPORT && material.textures.iter().any(|texture| texture.missing) {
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
                            offsets.entity,
                            world,
                        );
                    } else {
                        let root = root_transform(None, &resolved.pose, world, 1.0, None);
                        quads.push(crate::billboard::billboard_quads(
                            billboard,
                            &resolved.state,
                            &material,
                            textures,
                            offsets.entity,
                            root,
                        ));
                        if REPORT && material.textures.iter().any(|texture| texture.missing) {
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
                    let before = statistics.quads;
                    let output = crate::display::try_display_quads(
                        entity,
                        display,
                        inputs.materials,
                        inputs.items,
                        inputs.text,
                        offsets.item,
                        offsets.text,
                        data_version,
                        world,
                        scale,
                        |quad, scale| {
                            let face = (&quad, FaceMode::Display(scale));
                            submit(origin, face, &mut statistics, &mut bounds)
                        },
                    )?;
                    if REPORT && (output.missing_item || output.missing_block) {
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
                    if REPORT && output.missing_text {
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
                    if REPORT && output.missing_special_handler {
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
                    if REPORT && (output.invalid_transform || output.invalid_billboard) {
                        diagnostics.push(EntityMeshDiagnostic::new(
                            &region.name,
                            &resolved.entity_type.id,
                            Some(resolved.variant.id.clone()),
                            entity_index,
                            INVALID_DISPLAY,
                            "display transformation or billboard value is invalid",
                        ));
                    }
                    statistics.rendered += u64::from(statistics.quads > before);
                    continue;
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
                            texture_offset: offsets.entity,
                        },
                        inputs.specials,
                        &special.handler,
                        root,
                    );
                    quads = output.quads;
                    if REPORT && output.missing_handler {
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
            if let Some((fixed, rotation)) = projectile {
                let pivot = std::array::from_fn(|a| (world[a] - f64::from(origin[a])) as f32);
                let scale = Transform::scale([f64::from(resolved.pose.scale); 3]);
                let local = rotation.then(scale);
                let mut radius_squared = 0.0_f64;
                for mut quad in quads {
                    let offsets = quad.positions.map(|position| {
                        let offset = local.apply_vector(position);
                        if REPORT {
                            radius_squared = radius_squared.max(offset.iter().map(|x| x * x).sum());
                        }
                        offset.map(|v| v as f32)
                    });
                    let model = blockscope_mesh::ModelBillboard {
                        pivot,
                        offsets,
                        normal: rotation.apply_vector(quad.normal).map(|v| v as f32),
                    };
                    quad.transform(fixed);
                    emit(record, origin, &quad, FaceMode::Model(model))?;
                    statistics.add_quad(quad.layer);
                    statistics.billboards += 1;
                }
                // Any vertex can sweep around the entity origin, including ground translations.
                if REPORT {
                    let radius = radius_squared.sqrt();
                    grow_bounds(
                        &mut bounds,
                        &[world.map(|x| x - radius), world.map(|x| x + radius)],
                    );
                }
            } else {
                for quad in &quads {
                    let face = (quad, FaceMode::Fixed);
                    submit(origin, face, &mut statistics, &mut bounds)?;
                }
            }
            statistics.rendered += 1;
        } else if let Record::Block(r, index) = record {
            let region = &scene.regions[r];
            let entity = &region.block_entities[index];
            let version = crate::block_entity::version(scene, region);
            if REPORT
                && let Some(materials) = inputs.materials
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
            let visible = signs.owners.owns(r, position);
            let world = position.map(|v| v as f64);
            if REPORT && visible {
                for quad in geometry.model().quads {
                    grow_bounds(
                        &mut bounds,
                        &quad
                            .vertices
                            .map(|p| std::array::from_fn(|a| world[a] + f64::from(p[a]) / 16.0)),
                    );
                }
            }
            if !crate::sign::has_text_tags(&entity.data) {
                continue;
            }
            let Some(text) = (if visible {
                inputs.text
            } else {
                signs.text.as_ref().or(inputs.text)
            }) else {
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
            let missing_resources = crate::sign::try_sign_quads(
                geometry,
                &entity.data,
                text,
                visible.then_some(offsets.text),
                |mut quad| {
                    quad.transform(Transform::translation(world));
                    let face = (&quad, FaceMode::Fixed);
                    submit(page_origin(world)?, face, &mut statistics, &mut bounds)
                },
            )?;
            if REPORT && missing_resources {
                diagnostics.push(EntityMeshDiagnostic::new(
                    &region.name,
                    &entity.id,
                    None,
                    index,
                    MISSING_TEXT,
                    "sign font or glyph resources are unavailable",
                ));
            }
        }
    }
    Ok(Summary {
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
