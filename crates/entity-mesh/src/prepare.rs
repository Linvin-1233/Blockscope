use crate::block_entity::{
    append_block_entity_details_with_materials, collect_block_entity_text_components,
};
use crate::sign::{
    collect_component_fonts, missing_sign_font_diagnostics, sign_fonts, sign_owners,
};
use crate::snapshot::build_entity_mesh_for_content;
use crate::{
    EntityContentOptions, EntityMesh, EntityMeshError, EntityMeshInputs, EntityMeshLimits,
    EntityMeshStatistics, ScenePreparationOptions, SceneRenderReport, SpecialEntityRegistry,
    collect_block_entity_item_stacks, collect_block_states, collect_item_stacks,
    has_block_entity_details, has_sign_text,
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
use std::sync::OnceLock;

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
    let mut bounds = scene.bounds;
    for (region_index, region) in scene.regions.iter().enumerate() {
        let models: std::collections::BTreeMap<_, _> = region
            .used_palette()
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
    let sign_owners = if content.include_block_entity_details {
        sign_owners(scene, limits.max_entities)?
    } else {
        Default::default()
    };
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
    let text = if sign_text || !fonts.is_empty() {
        TextRenderer::open(source.fork()?).ok().map(|mut renderer| {
            for font in &fonts {
                let _ = renderer.load_font(font);
            }
            let (visible, mut hidden) = if sign_text {
                sign_fonts(scene, &sign_owners)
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
            let audit = (!hidden.is_empty()).then(|| {
                for font in hidden {
                    let _ = renderer.load_font(&font);
                }
                renderer.snapshot()
            });
            (text, audit)
        })
    } else {
        None
    };
    let visible_text = text.as_ref().map(|(visible, _)| visible);
    let audit_text = text
        .as_ref()
        .map(|(visible, audit)| audit.as_ref().unwrap_or(visible));
    source.check_texture_budget()?;
    check_textures(
        base_bytes
            .saturating_add(entity_bytes)
            .saturating_add(items.textures().bytes())
            .saturating_add(audit_text.map_or(0, |text| text.textures().bytes())),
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
            text: visible_text,
            specials: &specials,
            limits: limits.clone(),
        },
        content,
        &sign_owners,
        audit_text,
    )?;
    let suppressed_blocks = if content.include_block_entity_details {
        append_block_entity_details_with_materials(
            scene,
            source,
            snapshot,
            &items,
            visible_text,
            &mut mesh,
            limits,
        )?
    } else {
        BTreeSet::new()
    };
    if sign_text && let Some(text) = audit_text {
        mesh.diagnostics
            .extend(missing_sign_font_diagnostics(scene, text));
    }
    check_textures(mesh.textures.bytes(), max_texture_bytes)?;
    let mut missing_texture_paths = mesh.textures.missing_paths().to_vec();
    if let Some((_, Some(audit))) = &text {
        let mut seen: BTreeSet<_> = mesh.textures.missing_paths().iter().collect();
        missing_texture_paths.extend(
            audit
                .textures()
                .missing_paths()
                .iter()
                .filter(|path| seen.insert(path))
                .cloned(),
        );
    }
    let resources = crate::SceneResourceReport {
        materials: snapshot
            .map(|snapshot| snapshot.diagnostics().clone())
            .unwrap_or_default(),
        entities: entities.diagnostics().clone(),
        items: items.diagnostics().clone(),
        text: audit_text
            .map(|text| text.diagnostics().clone())
            .unwrap_or_default(),
        missing_texture_paths,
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
        let entity_states = if options.content.include_entities {
            collect_block_states(scene, catalog)
        } else {
            Vec::new()
        };
        let snapshot = match materials {
            Some(materials) if options.mesh.structured => {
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
            None if options.mesh.structured => {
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
