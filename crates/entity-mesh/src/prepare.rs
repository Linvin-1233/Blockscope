use crate::block_entity::{
    append_block_entity_details_with_materials, collect_block_entity_text_components,
};
use crate::sign::{
    SignAudit, collect_component_fonts, missing_sign_font_diagnostics, sign_fonts, sign_owners,
};
use crate::snapshot::build_entity_mesh_for_content;
use crate::{
    EntityContentOptions, EntityMesh, EntityMeshError, EntityMeshInputs, EntityMeshLimits,
    EntityMeshStatistics, ScenePreparationOptions, SceneRenderReport, SpecialEntityRegistry,
    collect_block_entity_item_stacks, has_block_entity_details, has_sign_text,
};
use blockscope_entity::EntityCatalog;
use blockscope_item::{ItemRenderer, ItemSnapshot};
use blockscope_material::{
    AssetSource, EntityMaterialSet, EntitySnapshot, MaterialSet, MaterialSnapshot, TextureSet,
};
use blockscope_mesh::{
    BlockCatalog, Mesh, MeshBuildOptions, MeshLimits, PageProgress, ResolvedBlock,
    build_mesh_parallel_with_options_and_progress,
};
use blockscope_scene::{BlockStateKey, Bounds, Scene};
use blockscope_text::{TextRenderer, TextSnapshot};
use std::collections::BTreeSet;
use std::fmt;
use std::sync::OnceLock;

pub(crate) mod entities;
mod stream;
pub use stream::{PreparedSceneStream, prepare_scene_stream, prepare_scene_stream_with_phases};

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
        .flat_map(|region| region.used_palette())
        .any(|(_, state)| static_model_overhang(state).is_some())
}

/// Bounds for static typed layers on ray/streaming paths which have no complete block mesh.
/// Only palettes containing overhangs require an index scan; no per-voxel objects are stored.
pub fn static_block_render_bounds(scene: &Scene) -> Result<Bounds, ScenePreparationError> {
    static_block_framing(scene).map(|(bounds, _)| bounds)
}

/// Also report whether the original bounding sphere encloses every model.
/// Extending the whole box for a sign near the middle of a wall would
/// otherwise move the rotation center even when it fits at every angle.
pub fn static_block_framing(scene: &Scene) -> Result<(Bounds, bool), ScenePreparationError> {
    let mut bounds = scene.bounds;
    let half = bounds.size().map(|n| n as f64 * 0.5);
    let radius2 = half.iter().map(|x| x * x).sum::<f64>();
    let mut fits_sphere = true;
    for (region_index, region) in scene.regions.iter().enumerate() {
        let models: Vec<_> = region
            .used_palette()
            .filter_map(|(id, state)| static_model_overhang(state).map(|bounds| (id, bounds)))
            .collect();
        if models.is_empty() {
            continue;
        }
        let mut lookup = vec![None; region.palette.len()];
        for (id, model) in &models {
            lookup[*id] = Some(model);
        }
        let width = u64::from(region.size[0]);
        let depth = u64::from(region.size[2]);
        for (index, id) in region.states.iter().enumerate() {
            let Some(local_bounds) = lookup[id as usize] else {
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
            let mut distance2 = 0.;
            for axis in 0..3 {
                let offset = position[axis].abs_diff(scene.bounds.min[axis]) as f64 - half[axis];
                let extent = (offset + local_bounds[0][axis])
                    .abs()
                    .max((offset + local_bounds[1][axis]).abs());
                distance2 += extent * extent;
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
            fits_sphere &= distance2 <= radius2;
        }
    }
    Ok((bounds, fits_sphere))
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

pub(crate) fn builtin_text_entity_ids(
    catalog: &'static EntityCatalog,
) -> &'static BTreeSet<&'static str> {
    use blockscope_entity::{AttachmentKind, DisplayKind, VariantModel};
    static IDS: OnceLock<BTreeSet<&'static str>> = OnceLock::new();
    IDS.get_or_init(|| {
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
    })
}

fn collect_entity_fonts(scene: &Scene, catalog: &'static EntityCatalog) -> BTreeSet<String> {
    use blockscope_entity::{AttachmentKind, DisplayKind, VariantModel};
    let ids = builtin_text_entity_ids(catalog);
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
                    // An empty text display still lays out the vanilla empty component.
                    fonts.insert(blockscope_text::DEFAULT_FONT.to_owned());
                    if let Some(value) = display.source.get(&entity.data) {
                        collect_component_fonts(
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
                            collect_component_fonts(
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
    fonts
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
        let states = prepared_block_states(scene, catalog);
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
    let result = (|| {
        let (resources, signs) = prepare_resources(
            scene,
            source,
            snapshot,
            limits,
            ScenePreparationOptions {
                content,
                max_texture_bytes,
                threads: 1,
                ..Default::default()
            },
            None,
        )?;
        let (mut mesh, suppressed_blocks) = if let Some(resources) = &resources {
            let inputs = resources.inputs(snapshot, limits);
            let mut mesh = build_entity_mesh_for_content(scene, &inputs, content, &signs)?;
            let suppressed = if content.include_block_entity_details {
                append_block_entity_details_with_materials(
                    scene,
                    source,
                    snapshot,
                    &resources.items,
                    resources.text.as_ref(),
                    &mut mesh,
                    limits,
                )?
            } else {
                BTreeSet::new()
            };
            (mesh, suppressed)
        } else {
            (
                EntityMesh {
                    pages: Vec::new(),
                    textures: snapshot.map(|s| s.textures().clone()).unwrap_or_default(),
                    statistics: EntityMeshStatistics::default(),
                    bounds: scene.bounds,
                    diagnostics: Vec::new(),
                },
                BTreeSet::new(),
            )
        };
        let resources = finish_resources(
            scene,
            snapshot,
            resources.as_ref(),
            &signs,
            &mut mesh.textures,
            &mut mesh.diagnostics,
            max_texture_bytes,
        )?;
        Ok(PreparedEntityMesh {
            mesh,
            suppressed_blocks,
            resources,
        })
    })();
    budget.check()?;
    result
}

struct Resources {
    entities: EntitySnapshot,
    items: ItemSnapshot,
    text: Option<TextSnapshot>,
    audit_fonts: bool,
    specials: SpecialEntityRegistry,
}

impl Resources {
    fn inputs<'a>(
        &'a self,
        materials: Option<&'a MaterialSnapshot>,
        limits: &EntityMeshLimits,
    ) -> EntityMeshInputs<'a> {
        EntityMeshInputs {
            materials,
            entities: &self.entities,
            items: Some(&self.items),
            text: self.text.as_ref(),
            specials: &self.specials,
            limits: limits.clone(),
        }
    }
}

fn prepare_resources(
    scene: &Scene,
    source: &AssetSource,
    snapshot: Option<&MaterialSnapshot>,
    limits: &EntityMeshLimits,
    options: ScenePreparationOptions,
    resolutions: Option<&mut entities::Resolutions>,
) -> Result<(Option<Resources>, SignAudit<'static>), ScenePreparationError> {
    let ScenePreparationOptions {
        content,
        max_texture_bytes,
        threads,
        ..
    } = options;
    let base_bytes = snapshot.map_or(0, |snapshot| snapshot.textures().bytes());
    check_textures(base_bytes, max_texture_bytes)?;
    if !has_supplemental_geometry(scene, content) {
        return Ok((None, SignAudit::default()));
    }
    if content.include_entities {
        let count = scene
            .regions
            .iter()
            .enumerate()
            .try_fold(0usize, |n, (r, _)| n.checked_add(scene.entity_count(r)));
        if count.is_none_or(|count| count > limits.max_entities) {
            return Err(
                EntityMeshError::limit("entity preparation exceeds entity count limit").into(),
            );
        }
    }
    let sign_owners = if content.include_block_entity_details {
        sign_owners(scene, limits.max_entities)?
    } else {
        Default::default()
    };
    let catalog = EntityCatalog::builtin().map_err(internal)?;
    let entity_materials = EntityMaterialSet::open_with_catalog(source.fork()?, catalog);
    let mut stacks = if content.include_entities {
        let resolutions = resolutions.map(|index| {
            *index = entities::Resolutions::new(scene);
            index
        });
        let records =
            entities::indexed(entities::all(scene), resolutions).inspect(|&(entity, version)| {
                entity_materials.resolve(entity, version);
            });
        crate::item::stacks_for(records, catalog)
    } else {
        Vec::new()
    };
    source.check_texture_budget()?;
    let entities = entity_materials.snapshot_prepared();
    let entity_bytes = entities.textures().bytes();
    check_textures(base_bytes.saturating_add(entity_bytes), max_texture_bytes)?;
    let mut item_renderer = ItemRenderer::open(source.fork()?).map_err(internal)?;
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
    let mut fonts = if content.include_entities {
        collect_entity_fonts(scene, catalog)
    } else {
        BTreeSet::new()
    };
    let sign_text = content.include_block_entity_details && has_sign_text(scene);
    // The sign font pass also collects preview text when signs are present.
    if content.include_block_entity_details && !sign_text {
        for component in collect_block_entity_text_components(scene) {
            collect_component_fonts(&component, &mut fonts);
        }
    }
    let mut audit_text = None;
    let mut audit_fonts = false;
    let text = if sign_text || !fonts.is_empty() {
        TextRenderer::open(source.fork()?).ok().map(|mut renderer| {
            for font in &fonts {
                let _ = renderer.load_font(font);
            }
            let (visible, mut hidden) = if sign_text {
                sign_fonts(scene, &sign_owners, threads)
            } else {
                Default::default()
            };
            for font in &visible {
                let _ = renderer.load_font(font);
            }
            let text = renderer.snapshot();
            hidden.retain(|font| !visible.contains(font) && !fonts.contains(font));
            // Keep reading overwritten records' fonts for audit. Their resources
            // and diagnostics must not end up in the visible text snapshot.
            audit_text = (!hidden.is_empty()).then(|| {
                for font in &hidden {
                    let _ = renderer.load_font(font);
                }
                renderer.snapshot()
            });
            // Only a missing lookup can require the per-record field paths.
            let all = audit_text.as_ref().unwrap_or(&text);
            audit_fonts = sign_text
                && visible
                    .iter()
                    .chain(&hidden)
                    .chain(&fonts)
                    .any(|id| !all.contains_font(id));
            text
        })
    } else {
        None
    };
    source.check_texture_budget()?;
    check_textures(
        base_bytes
            .saturating_add(entity_bytes)
            .saturating_add(items.textures().bytes())
            .saturating_add(
                audit_text
                    .as_ref()
                    .or(text.as_ref())
                    .map_or(0, |text| text.textures().bytes()),
            ),
        max_texture_bytes,
    )?;
    let signs = SignAudit {
        owners: sign_owners,
        text: audit_text,
        keep_side: None,
    };
    Ok((
        Some(Resources {
            entities,
            items,
            text,
            audit_fonts,
            specials: SpecialEntityRegistry::default(),
        }),
        signs,
    ))
}

fn finish_resources(
    scene: &Scene,
    snapshot: Option<&MaterialSnapshot>,
    resources: Option<&Resources>,
    signs: &SignAudit,
    textures: &mut TextureSet,
    diagnostics: &mut Vec<crate::EntityMeshDiagnostic>,
    max_texture_bytes: u64,
) -> Result<crate::SceneResourceReport, ScenePreparationError> {
    textures.limit_bytes(max_texture_bytes)?;
    let mut report = crate::SceneResourceReport {
        materials: snapshot
            .map(|s| s.diagnostics().clone())
            .unwrap_or_default(),
        missing_texture_paths: textures.missing_paths().to_vec(),
        ..Default::default()
    };
    if let Some(resources) = resources {
        report.entities = resources.entities.diagnostics().clone();
        report.items = resources.items.diagnostics().clone();
        if let Some(text) = signs.text.as_ref().or(resources.text.as_ref()) {
            report.text = text.diagnostics().clone();
            if resources.audit_fonts {
                diagnostics.extend(missing_sign_font_diagnostics(scene, text));
            }
        }
        if let Some(audit) = &signs.text {
            let mut seen: BTreeSet<_> = textures.missing_paths().iter().collect();
            report.missing_texture_paths.extend(
                audit
                    .textures()
                    .missing_paths()
                    .iter()
                    .filter(|path| seen.insert(path))
                    .cloned(),
            );
        }
    }
    Ok(report)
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
    fn suppressed_positions(&self) -> Option<&BTreeSet<[i64; 3]>> {
        Some(self.suppressed)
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
        .flat_map(|region| region.used_palette())
        .any(|(_, state)| {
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

fn prepared_block_states(scene: &Scene, catalog: &EntityCatalog) -> Vec<BlockStateKey> {
    // Keep the last occurrence before deduplicating, unlike first-hit item and material caches.
    crate::block::states_from_last(entities::distinct(entities::all(scene).rev()), catalog)
}

fn with_snapshot<T>(
    scene: &Scene,
    materials: Option<&MaterialSet>,
    structured: bool,
    max_texture_bytes: u64,
    include_entities: bool,
    prepare: impl FnOnce(MaterialSnapshot, &AssetSource) -> Result<T, ScenePreparationError>,
) -> Result<T, ScenePreparationError> {
    let empty_source = AssetSource::new();
    let source = materials.map(MaterialSet::source).unwrap_or(&empty_source);
    let budget = source.texture_budget_scope(max_texture_bytes);
    if budget.is_outermost() {
        budget.reserve_existing(materials.map_or(0, |materials| materials.textures().bytes()))?;
    }
    let result = (|| {
        let catalog = EntityCatalog::builtin().map_err(internal)?;
        let entity_states = if include_entities {
            prepared_block_states(scene, catalog)
        } else {
            Vec::new()
        };
        let snapshot = match materials {
            Some(materials) if structured => {
                // Structured meshes expose all original palette models. Retain
                // the existing exception for unused projected portal assets.
                let palette = scene.regions.iter().flat_map(|region| &region.palette);
                let states = palette.filter(|state| {
                    blockscope_mesh::EndPortalSurface::from_state(state).is_none()
                        || scene.statistics.blocks.contains_key(*state)
                });
                materials.snapshot(states.cloned().chain(entity_states))
            }
            Some(materials) => materials.snapshot_for_scene(scene, entity_states),
            None if structured => {
                let palette = scene.regions.iter().flat_map(|region| &region.palette);
                MaterialSnapshot::color_only(palette.cloned().chain(entity_states))?
            }
            None => {
                let palette = scene
                    .regions
                    .iter()
                    .flat_map(|region| region.used_palette().map(|(_, state)| state));
                MaterialSnapshot::color_only(palette.cloned().chain(entity_states))?
            }
        };
        source.check_texture_budget()?;
        prepare(snapshot, source)
    })();
    budget.check()?;
    result
}

fn block_limits(
    limits: &MeshLimits,
    statistics: &EntityMeshStatistics,
) -> Result<MeshLimits, ScenePreparationError> {
    let quads = usize::try_from(statistics.quads).map_err(internal)?;
    let vertices = usize::try_from(statistics.vertices).map_err(internal)?;
    let pages = usize::try_from(statistics.pages).map_err(internal)?;
    Ok(MeshLimits {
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
            .checked_sub(pages)
            .ok_or_else(|| EntityMeshError::limit("combined page budget exceeded"))?,
    })
}

fn combined_bounds(blocks: Bounds, extra: Bounds) -> Bounds {
    Bounds {
        min: std::array::from_fn(|axis| extra.min[axis].min(blocks.min[axis])),
        max_exclusive: std::array::from_fn(|axis| {
            extra.max_exclusive[axis].max(blocks.max_exclusive[axis])
        }),
    }
}

/// Common CLI/service/Worker preparation. Extra layers own their replaced cells exactly once.
pub fn prepare_scene_mesh(
    scene: &Scene,
    materials: Option<&MaterialSet>,
    limits: &MeshLimits,
    options: ScenePreparationOptions,
    progress: Option<PageProgress<'_>>,
) -> Result<PreparedSceneMesh, ScenePreparationError> {
    let include_entities = options.content.include_entities;
    let limit = options.max_texture_bytes;
    with_snapshot(
        scene,
        materials,
        options.mesh.structured,
        limit,
        include_entities,
        |snapshot, _| {
            let PreparedEntityMesh {
                mut mesh,
                suppressed_blocks,
                resources,
            } = prepare_entity_mesh(
                scene,
                materials,
                Some(&snapshot),
                &EntityMeshLimits::from(limits),
                options.content,
                options.max_texture_bytes,
            )?;
            let remaining = block_limits(limits, &mesh.statistics)?;
            let (mut blocks, block_bounds) = build_blocks(
                scene,
                &snapshot,
                &suppressed_blocks,
                &remaining,
                options.threads,
                options.mesh,
                progress,
            )?;
            let render_bounds = combined_bounds(block_bounds, mesh.bounds);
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
        },
    )
}
