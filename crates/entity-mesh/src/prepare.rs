use crate::snapshot::build_entity_mesh_for_content;
use crate::{
    EntityContentOptions, EntityMesh, EntityMeshError, EntityMeshInputs, EntityMeshLimits,
    EntityMeshStatistics, ScenePreparationOptions, SceneRenderReport, SpecialEntityRegistry,
    append_block_entity_details, collect_block_entity_item_stacks, collect_block_states,
    collect_item_stacks, has_block_entity_details, has_sign_text, prepare_sign_fonts,
};
use blockscope_entity::EntityCatalog;
use blockscope_item::ItemRenderer;
use blockscope_material::{
    AssetSource, EntityMaterialSet, MaterialSet, MaterialSnapshot, TextureSet,
};
use blockscope_mesh::{
    BlockCatalog, Mesh, MeshBuildOptions, MeshLimits, PageProgress, ResolvedBlock,
    build_mesh_parallel_with_options_and_progress,
};
use blockscope_scene::{BlockStateKey, Bounds, Scene};
use blockscope_text::TextRenderer;
use std::collections::BTreeSet;
use std::fmt;

#[derive(Debug)]
pub struct ScenePreparationError {
    pub code: &'static str,
    pub message: String,
}

impl fmt::Display for ScenePreparationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for ScenePreparationError {}
impl From<EntityMeshError> for ScenePreparationError {
    fn from(error: EntityMeshError) -> Self {
        Self {
            code: error.code.as_str(),
            message: error.message,
        }
    }
}
impl From<blockscope_material::MaterialError> for ScenePreparationError {
    fn from(error: blockscope_material::MaterialError) -> Self {
        Self {
            code: error.code.as_str(),
            message: error.message,
        }
    }
}
impl From<blockscope_mesh::MeshError> for ScenePreparationError {
    fn from(error: blockscope_mesh::MeshError) -> Self {
        Self {
            code: error.code.as_str(),
            message: error.message,
        }
    }
}

pub struct PreparedEntityMesh {
    pub mesh: EntityMesh,
    pub suppressed_blocks: BTreeSet<[i64; 3]>,
    pub resources: crate::SceneResourceReport,
}

pub struct PreparedSceneMesh {
    pub mesh: Mesh,
    pub snapshot: Option<MaterialSnapshot>,
    pub textures: TextureSet,
    pub render_bounds: Bounds,
    pub report: SceneRenderReport,
}

pub fn has_supplemental_geometry(scene: &Scene, content: EntityContentOptions) -> bool {
    (content.include_entities && scene.regions.iter().any(|r| !r.entities.is_empty()))
        || (content.include_block_entity_details
            && (has_sign_text(scene) || has_block_entity_details(scene)))
}

fn static_model_overhang(state: &BlockStateKey) -> Option<[[f64; 3]; 2]> {
    let model = blockscope_mesh::SignGeometry::from_state(state)
        .map(|sign| sign.model())
        .or_else(|| blockscope_mesh::block_entity_geometry(state).map(|geometry| geometry.model))?;
    let mut bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for vertex in model.quads.iter().flat_map(|quad| quad.vertices) {
        for axis in 0..3 {
            let value = f64::from(vertex[axis]) / 16.0;
            bounds[0][axis] = bounds[0][axis].min(value);
            bounds[1][axis] = bounds[1][axis].max(value);
        }
    }
    (0..3)
        .any(|axis| bounds[0][axis] < 0.0 || bounds[1][axis] > 1.0)
        .then_some(bounds)
}

/// Static renderer layers may extend outside a cell even when no NBT record exists.
pub fn requires_prepared_bounds(scene: &Scene) -> bool {
    scene
        .regions
        .iter()
        .flat_map(|region| &region.palette)
        .any(|state| static_model_overhang(state).is_some())
}

/// Bounds for static typed layers on ray/streaming paths which have no complete block mesh.
/// Only palettes containing overhangs require an index scan; no per-voxel objects are stored.
pub fn static_block_render_bounds(scene: &Scene) -> Result<Bounds, ScenePreparationError> {
    let mut bounds = scene.bounds;
    for (region_index, region) in scene.regions.iter().enumerate() {
        let models: std::collections::BTreeMap<_, _> = region
            .palette
            .iter()
            .enumerate()
            .filter_map(|(id, state)| {
                static_model_overhang(state).map(|bounds| (id as u32, bounds))
            })
            .collect();
        if models.is_empty() {
            continue;
        }
        let width = u64::from(region.size[0]);
        let depth = u64::from(region.size[2]);
        for (index, id) in region.states.iter().enumerate() {
            let Some(local_bounds) = models.get(&id) else {
                continue;
            };
            let index = index as u64;
            let position = [
                region.origin[0] + (index % width) as i64,
                region.origin[1] + (index / width / depth) as i64,
                region.origin[2] + (index / width % depth) as i64,
            ];
            // Later regions own overlap cells even when their saved state is air.
            if scene.regions[region_index + 1..].iter().any(|later| {
                (0..3).all(|axis| {
                    position[axis] >= later.origin[axis]
                        && position[axis] < later.origin[axis] + i64::from(later.size[axis])
                })
            }) {
                continue;
            }
            for axis in 0..3 {
                let low = position[axis]
                    .checked_add(local_bounds[0][axis].floor() as i64)
                    .ok_or_else(|| {
                        EntityMeshError::coordinate("static model minimum bound overflows i64")
                    })?;
                let high = position[axis]
                    .checked_add(local_bounds[1][axis].ceil() as i64)
                    .ok_or_else(|| {
                        EntityMeshError::coordinate("static model maximum bound overflows i64")
                    })?;
                bounds.min[axis] = bounds.min[axis].min(low);
                bounds.max_exclusive[axis] = bounds.max_exclusive[axis].max(high);
            }
        }
    }
    Ok(bounds)
}

fn check_textures(bytes: u64, maximum: u64) -> Result<(), ScenePreparationError> {
    if bytes > maximum {
        return Err(ScenePreparationError {
            code: "ASSET_LIMIT",
            message: format!("prepared textures require {bytes} bytes, limit is {maximum}"),
        });
    }
    Ok(())
}

fn text_entity_ids(catalog: &EntityCatalog) -> BTreeSet<&str> {
    use blockscope_entity::{AttachmentKind, DisplayKind, VariantModel};
    catalog
        .entity_types()
        .filter(|entity_type| {
            entity_type
                .variants
                .iter()
                .any(|variant| match &variant.model {
                    VariantModel::Display(display) => display.display_kind == DisplayKind::Text,
                    VariantModel::Parts(parts) => parts
                        .attachments
                        .iter()
                        .any(|attachment| attachment.kind == AttachmentKind::Text),
                    _ => false,
                })
        })
        .map(|entity_type| entity_type.id.as_str())
        .collect()
}

fn prepare_entity_fonts(
    scene: &Scene,
    catalog: &EntityCatalog,
    ids: &BTreeSet<&str>,
    renderer: &mut TextRenderer,
) {
    use blockscope_entity::{AttachmentKind, DisplayKind, VariantModel};
    let mut fonts = BTreeSet::new();
    for region in &scene.regions {
        let version = if region.data_version == 0 {
            scene.metadata.minecraft_data_version
        } else {
            region.data_version
        };
        for entity in &region.entities {
            if !ids.contains(entity.id.as_str()) {
                continue;
            }
            let resolved = catalog.resolve(entity, version);
            match &resolved.variant.model {
                VariantModel::Display(display) if display.display_kind == DisplayKind::Text => {
                    if let Some(value) = display.source.get(&entity.data) {
                        crate::sign::collect_component_fonts(
                            &blockscope_text::TextComponent::from_nbt(value),
                            &mut fonts,
                        );
                    }
                }
                VariantModel::Parts(parts) => {
                    for attachment in &parts.attachments {
                        if attachment.kind == AttachmentKind::Text
                            && attachment
                                .when
                                .as_ref()
                                .is_none_or(|when| when.evaluate(entity))
                            && let Some(value) = attachment.source.get(&entity.data)
                        {
                            crate::sign::collect_component_fonts(
                                &blockscope_text::TextComponent::from_nbt(value),
                                &mut fonts,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }
    for font in fonts {
        let _ = renderer.load_font(&font);
    }
}

fn needs_text(
    scene: &Scene,
    catalog: &EntityCatalog,
    ids: &BTreeSet<&str>,
    content: EntityContentOptions,
) -> bool {
    use blockscope_entity::{AttachmentKind, DisplayKind, VariantModel};
    use blockscope_nbt::NbtValue;
    if content.include_block_entity_details && has_sign_text(scene) {
        return true;
    }
    scene.regions.iter().any(|region| {
        let version = if region.data_version == 0 { scene.metadata.minecraft_data_version } else { region.data_version };
        (content.include_entities && region.entities.iter().any(|entity| {
            if !ids.contains(entity.id.as_str()) { return false; }
            let resolved = catalog.resolve(entity, version);
            match &resolved.variant.model {
                VariantModel::Display(display) => display.display_kind == DisplayKind::Text,
                VariantModel::Parts(parts) => parts.attachments.iter().any(|attachment| {
                    attachment.kind == AttachmentKind::Text
                        && attachment.source.get(&entity.data).is_some()
                        && attachment.when.as_ref().is_none_or(|when| when.evaluate(entity))
                }),
                _ => false,
            }
        })) || (content.include_block_entity_details && region.block_entities.iter().any(|block| {
            ["SpawnData", "spawn_data"].iter().any(|key| {
                let Some(NbtValue::Compound(spawn)) = block.data.get(key) else { return false };
                let Some(NbtValue::Compound(entity)) = spawn.get("entity") else { return false };
                matches!(entity.get("id"), Some(NbtValue::String(id)) if matches!(id.as_str(), "minecraft:text_display" | "text_display"))
            })
        }))
    })
}

fn internal(error: impl fmt::Display) -> ScenePreparationError {
    ScenePreparationError {
        code: "ENTITY_MESH_INTERNAL",
        message: error.to_string(),
    }
}

/// Prepare resources once and build supplemental layers without owning or copying Scene.
pub fn prepare_entity_mesh(
    scene: &Scene,
    materials: Option<&MaterialSet>,
    snapshot: Option<&MaterialSnapshot>,
    limits: &EntityMeshLimits,
    content: EntityContentOptions,
    max_texture_bytes: u64,
) -> Result<PreparedEntityMesh, ScenePreparationError> {
    let fallback_snapshot = if snapshot.is_none() && content.include_entities {
        let catalog = EntityCatalog::builtin().map_err(internal)?;
        let states = collect_block_states(scene, catalog);
        if states.is_empty() {
            None
        } else {
            Some(MaterialSnapshot::color_only(states)?)
        }
    } else {
        None
    };
    let snapshot = snapshot.or(fallback_snapshot.as_ref());
    let empty_source = AssetSource::new();
    let source = materials.map(MaterialSet::source).unwrap_or(&empty_source);
    let budget = source.texture_budget_scope(max_texture_bytes);
    if budget.is_outermost() {
        budget.reserve_existing(snapshot.map_or(0, |snapshot| snapshot.textures().bytes()))?;
    }
    let result = prepare_entity_mesh_from_source(
        scene,
        source,
        snapshot,
        limits,
        content,
        max_texture_bytes,
    );
    budget.check()?;
    result
}

fn prepare_entity_mesh_from_source(
    scene: &Scene,
    source: &AssetSource,
    snapshot: Option<&MaterialSnapshot>,
    limits: &EntityMeshLimits,
    content: EntityContentOptions,
    max_texture_bytes: u64,
) -> Result<PreparedEntityMesh, ScenePreparationError> {
    let base_bytes = snapshot.map_or(0, |snapshot| snapshot.textures().bytes());
    check_textures(base_bytes, max_texture_bytes)?;
    if !has_supplemental_geometry(scene, content) {
        return Ok(PreparedEntityMesh {
            mesh: EntityMesh {
                pages: Vec::new(),
                textures: snapshot
                    .map(|snapshot| snapshot.textures().clone())
                    .unwrap_or_default(),
                statistics: EntityMeshStatistics::default(),
                bounds: scene.bounds,
                diagnostics: Vec::new(),
            },
            suppressed_blocks: BTreeSet::new(),
            resources: crate::SceneResourceReport {
                materials: snapshot
                    .map(|snapshot| snapshot.diagnostics().clone())
                    .unwrap_or_default(),
                missing_texture_paths: snapshot
                    .map(|snapshot| snapshot.textures().missing_paths().to_vec())
                    .unwrap_or_default(),
                ..Default::default()
            },
        });
    }
    if content.include_entities {
        let count = scene
            .regions
            .iter()
            .try_fold(0usize, |n, r| n.checked_add(r.entities.len()));
        if count.is_none_or(|count| count > limits.max_entities) {
            return Err(
                EntityMeshError::limit("entity preparation exceeds entity count limit").into(),
            );
        }
    }
    let catalog = EntityCatalog::builtin().map_err(internal)?;
    let entity_materials = EntityMaterialSet::open_with_catalog(source.fork()?, catalog);
    let entities = if content.include_entities {
        entity_materials.snapshot(scene)
    } else {
        entity_materials.snapshot_prepared()
    };
    source.check_texture_budget()?;
    let entity_bytes = entities.textures().bytes();
    check_textures(base_bytes.saturating_add(entity_bytes), max_texture_bytes)?;
    let mut item_renderer = ItemRenderer::open(source.fork()?).map_err(internal)?;
    let mut stacks = if content.include_entities {
        collect_item_stacks(scene, catalog)
    } else {
        Vec::new()
    };
    if content.include_block_entity_details {
        stacks.extend(collect_block_entity_item_stacks(scene));
    }
    for (stack, version) in &stacks {
        item_renderer.prepare(stack, *version);
        source.check_texture_budget()?;
        check_textures(
            base_bytes
                .saturating_add(entity_bytes)
                .saturating_add(item_renderer.textures().bytes()),
            max_texture_bytes,
        )?;
    }
    let items = item_renderer.snapshot();
    let text_ids = if content.include_entities {
        text_entity_ids(catalog)
    } else {
        BTreeSet::new()
    };
    let text = if needs_text(scene, catalog, &text_ids, content) {
        TextRenderer::open(source.fork()?).ok().map(|mut renderer| {
            if content.include_entities {
                prepare_entity_fonts(scene, catalog, &text_ids, &mut renderer);
            }
            if content.include_block_entity_details {
                prepare_sign_fonts(scene, &mut renderer);
            }
            renderer.snapshot()
        })
    } else {
        None
    };
    source.check_texture_budget()?;
    check_textures(
        base_bytes
            .saturating_add(entity_bytes)
            .saturating_add(items.textures().bytes())
            .saturating_add(text.as_ref().map_or(0, |text| text.textures().bytes())),
        max_texture_bytes,
    )?;
    drop(stacks);
    let specials = SpecialEntityRegistry::default();
    let mut mesh = build_entity_mesh_for_content(
        scene,
        &EntityMeshInputs {
            materials: snapshot,
            entities: &entities,
            items: Some(&items),
            text: text.as_ref(),
            specials: &specials,
            limits: limits.clone(),
        },
        content,
    )?;
    let suppressed_blocks = if content.include_block_entity_details {
        append_block_entity_details(scene, source, &items, text.as_ref(), &mut mesh, limits)?
    } else {
        BTreeSet::new()
    };
    check_textures(mesh.textures.bytes(), max_texture_bytes)?;
    let resources = crate::SceneResourceReport {
        materials: snapshot
            .map(|snapshot| snapshot.diagnostics().clone())
            .unwrap_or_default(),
        entities: entities.diagnostics().clone(),
        items: items.diagnostics().clone(),
        text: text
            .as_ref()
            .map(|text| text.diagnostics().clone())
            .unwrap_or_default(),
        missing_texture_paths: mesh.textures.missing_paths().to_vec(),
    };
    Ok(PreparedEntityMesh {
        mesh,
        suppressed_blocks,
        resources,
    })
}

struct OwnedCatalog<'a, C: ?Sized> {
    catalog: &'a C,
    suppressed: &'a BTreeSet<[i64; 3]>,
}
impl<C: BlockCatalog + ?Sized> BlockCatalog for OwnedCatalog<'_, C> {
    fn resolve(&self, state: &BlockStateKey) -> ResolvedBlock {
        self.catalog.resolve(state)
    }
    fn has_model_suppression(&self) -> bool {
        !self.suppressed.is_empty()
    }
    fn suppress_model_at(&self, position: [i64; 3]) -> bool {
        self.suppressed.contains(&position)
    }
}

fn build_blocks<C: BlockCatalog + Sync + ?Sized>(
    scene: &Scene,
    catalog: &C,
    suppressed: &BTreeSet<[i64; 3]>,
    limits: &MeshLimits,
    threads: u32,
    options: MeshBuildOptions,
    progress: Option<PageProgress<'_>>,
) -> Result<(Mesh, Bounds), ScenePreparationError> {
    let overhang = scene
        .regions
        .iter()
        .flat_map(|region| &region.palette)
        .any(|state| {
            catalog.resolve(state).model.quads.iter().any(|quad| {
                quad.vertices
                    .iter()
                    .flatten()
                    .any(|value| !(0.0..=16.0).contains(value))
            })
        });
    let mesh = build_mesh_parallel_with_options_and_progress(
        scene,
        &OwnedCatalog {
            catalog,
            suppressed,
        },
        limits,
        threads,
        options,
        progress,
    )?;
    let mut bounds = scene.bounds;
    if overhang {
        for page in &mesh.pages {
            for quad in &page.quads {
                for vertex in page.quad_positions(quad) {
                    for (axis, coordinate) in vertex.into_iter().enumerate() {
                        let value = f64::from(page.origin[axis]) + f64::from(coordinate);
                        bounds.min[axis] = bounds.min[axis].min(value.floor() as i64);
                        bounds.max_exclusive[axis] =
                            bounds.max_exclusive[axis].max(value.ceil() as i64);
                    }
                }
            }
        }
    }
    Ok((mesh, bounds))
}

/// Common CLI/service/Worker preparation. Extra layers own their replaced cells exactly once.
pub fn prepare_scene_mesh(
    scene: &Scene,
    materials: Option<&MaterialSet>,
    limits: &MeshLimits,
    options: ScenePreparationOptions,
    progress: Option<PageProgress<'_>>,
) -> Result<PreparedSceneMesh, ScenePreparationError> {
    let empty_source = AssetSource::new();
    let source = materials.map(MaterialSet::source).unwrap_or(&empty_source);
    let budget = source.texture_budget_scope(options.max_texture_bytes);
    if budget.is_outermost() {
        budget.reserve_existing(materials.map_or(0, |materials| materials.textures().bytes()))?;
    }
    let result = (|| {
        let catalog = EntityCatalog::builtin().map_err(internal)?;
        let palette = scene
            .regions
            .iter()
            .flat_map(|region| region.palette.iter().cloned());
        let entity_states = if options.content.include_entities {
            collect_block_states(scene, catalog)
        } else {
            Vec::new()
        };
        let states = palette.chain(entity_states);
        let snapshot = match materials {
            Some(materials) => materials.snapshot(states),
            None => MaterialSnapshot::color_only(states)?,
        };
        source.check_texture_budget()?;
        let entity_limits = EntityMeshLimits {
            max_entities: EntityMeshLimits::default().max_entities,
            max_quads: limits.max_quads,
            max_vertices: limits.max_vertices,
            max_pages: limits.max_pages,
        };
        let PreparedEntityMesh {
            mut mesh,
            suppressed_blocks,
            resources,
        } = prepare_entity_mesh(
            scene,
            materials,
            Some(&snapshot),
            &entity_limits,
            options.content,
            options.max_texture_bytes,
        )?;
        let quads = usize::try_from(mesh.statistics.quads).map_err(internal)?;
        let vertices = usize::try_from(mesh.statistics.vertices).map_err(internal)?;
        let remaining = MeshLimits {
            max_quads: limits
                .max_quads
                .checked_sub(quads)
                .ok_or_else(|| EntityMeshError::limit("combined quad budget exceeded"))?,
            max_vertices: limits
                .max_vertices
                .checked_sub(vertices)
                .ok_or_else(|| EntityMeshError::limit("combined vertex budget exceeded"))?,
            max_pages: limits
                .max_pages
                .checked_sub(mesh.pages.len())
                .ok_or_else(|| EntityMeshError::limit("combined page budget exceeded"))?,
        };
        let (mut blocks, block_bounds) = build_blocks(
            scene,
            &snapshot,
            &suppressed_blocks,
            &remaining,
            options.threads,
            options.mesh,
            progress,
        )?;
        let render_bounds = Bounds {
            min: std::array::from_fn(|axis| mesh.bounds.min[axis].min(block_bounds.min[axis])),
            max_exclusive: std::array::from_fn(|axis| {
                mesh.bounds.max_exclusive[axis].max(block_bounds.max_exclusive[axis])
            }),
        };
        let report = SceneRenderReport {
            schema_version: 1,
            content: options.content,
            render_bounds: render_bounds.into(),
            entities: mesh.statistics.clone(),
            diagnostics: std::mem::take(&mut mesh.diagnostics),
            resources,
        };
        mesh.append_to(&mut blocks);
        Ok(PreparedSceneMesh {
            mesh: blocks,
            snapshot: materials.is_some().then_some(snapshot),
            textures: mesh.textures,
            render_bounds,
            report,
        })
    })();
    budget.check()?;
    result
}
