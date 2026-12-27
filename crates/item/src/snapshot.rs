use crate::cluster::{LEGACY_CLUSTER_VERSION, StackClusterSnapshot, StackClusters};
use crate::context::ItemRenderContext;
use crate::definition::load_legacy_model_with_trims;
use crate::diagnostics::ItemDiagnostics;
use crate::error::ItemError;
use crate::model::{GeometryModel, ItemModel, LegacySelectModel};
use crate::modern::load_modern_definition_with_trims;
use crate::property::legacy_matches;
use crate::special::{SpecialItemHandlers, SpecialItemModel};
use crate::tint::legacy_tint;
use crate::transform::Transform;
use crate::trim_textures::TrimTextures;
use crate::{ItemMeshKind, ItemStack};
use blockscope_material::{AssetSource, GuiLight, TextureSet};
use blockscope_mesh::{FaceDirection, ModelQuad, NO_TEXTURE, RenderLayer, Rgba};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ItemModelKey {
    id: String,
    item_model: Option<String>,
    data_version: i32,
    components: String,
}

impl ItemModelKey {
    fn new(stack: &ItemStack, data_version: i32) -> Self {
        Self {
            id: stack.id.clone(),
            item_model: stack.item_model().map(str::to_string),
            data_version,
            components: format!("{:?}", stack.components),
        }
    }
}

pub struct ItemRenderer {
    source: AssetSource,
    models: HashMap<ItemModelKey, Arc<PreparedItemModel>>,
    clusters: StackClusters,
    textures: RefCell<TextureSet>,
    trims: TrimTextures,
    diagnostics: ItemDiagnostics,
    handlers: SpecialItemHandlers,
}

struct PreparedItemModel {
    model: ItemModel,
    // Indexed by the child path from the root into the prepared tree. Special
    // geometry no longer contains the descriptor naming its baked base.
    special_layouts: HashMap<Vec<usize>, bool>,
}

impl ItemRenderer {
    pub fn open(source: AssetSource) -> Result<Self, ItemError> {
        let textures = RefCell::new(TextureSet::for_source(&source));
        Ok(Self {
            source,
            models: HashMap::new(),
            clusters: StackClusters::default(),
            textures,
            trims: TrimTextures::default(),
            diagnostics: ItemDiagnostics::default(),
            handlers: SpecialItemHandlers::default(),
        })
    }

    pub fn register_special_handler(&mut self, kind: impl Into<String>) {
        self.handlers.register(kind);
    }

    pub fn set_special_handlers(&mut self, handlers: SpecialItemHandlers) {
        self.handlers = handlers;
    }

    pub fn prepare(&mut self, stack: &ItemStack, data_version: i32) {
        self.clusters.prepare(&self.source, stack, data_version);
        let key = ItemModelKey::new(stack, data_version);
        if self.models.contains_key(&key) {
            return;
        }

        let mut model = if stack.id == "minecraft:air" {
            self.diagnostics.empty_models += 1;
            ItemModel::Empty
        } else if data_version >= 4189 {
            let definition = stack.item_model().unwrap_or(&stack.id);
            let namespace = definition
                .split_once(':')
                .map(|(namespace, _)| namespace)
                .unwrap_or("minecraft");
            if namespace != "minecraft" {
                self.diagnostics.unsupported_namespaces += 1;
                ItemModel::Missing
            } else {
                let mut textures = self.textures.borrow_mut();
                load_modern_definition_with_trims(
                    &self.source,
                    &stack.id,
                    stack,
                    definition,
                    &mut textures,
                    &mut self.diagnostics,
                    &mut self.trims,
                )
                .unwrap_or(ItemModel::Missing)
            }
        } else {
            let path = format!(
                "item/{}",
                stack.id.strip_prefix("minecraft:").unwrap_or(&stack.id)
            );
            let mut textures = self.textures.borrow_mut();
            let loaded = load_legacy_model_with_trims(
                &self.source,
                &stack.id,
                &path,
                &mut textures,
                &mut |index| legacy_tint(stack, index),
                &mut self.diagnostics,
                &mut self.trims,
            );
            loaded.unwrap_or(ItemModel::Missing)
        };
        let special_layouts = crate::special_geometry::prepare(
            &mut model,
            stack,
            data_version,
            &self.source,
            &mut self.textures.borrow_mut(),
            &mut self.diagnostics,
            &mut self.handlers,
        );
        self.diagnostics.items_loaded += 1;
        if matches!(model, ItemModel::Missing) {
            self.diagnostics.unknown_items += 1;
        }
        if self.source.check_texture_budget().is_ok() {
            self.models.insert(
                key,
                Arc::new(PreparedItemModel {
                    model,
                    special_layouts,
                }),
            );
        }
    }

    pub fn snapshot(&self) -> ItemSnapshot {
        ItemSnapshot {
            models: self.models.clone(),
            clusters: self.clusters.snapshot(),
            textures: self.textures.borrow().clone(),
            diagnostics: self.diagnostics(),
            handlers: self.handlers.clone(),
        }
    }

    pub fn textures(&self) -> std::cell::Ref<'_, TextureSet> {
        self.textures.borrow()
    }

    pub fn diagnostics(&self) -> ItemDiagnostics {
        let mut diagnostics = self.diagnostics.clone();
        diagnostics.missing_textures = diagnostics
            .missing_textures
            .saturating_add(self.textures.borrow().missing());
        diagnostics
    }
}

pub struct ItemSnapshot {
    models: HashMap<ItemModelKey, Arc<PreparedItemModel>>,
    clusters: StackClusterSnapshot,
    textures: TextureSet,
    diagnostics: ItemDiagnostics,
    handlers: SpecialItemHandlers,
}

impl ItemSnapshot {
    pub fn stack_cluster_seed(&self, stack: &ItemStack, data_version: i32) -> Option<i32> {
        self.clusters.seed(stack, data_version)
    }

    /// Z spacing of a generated 1.20.1 ground model.
    pub fn legacy_flat_stack_step(
        &self,
        stack: &ItemStack,
        context: &ItemRenderContext,
    ) -> Option<f32> {
        self.baked_stack_step(stack, LEGACY_CLUSTER_VERSION, context)
            .flatten()
    }

    /// The baked-model renderers use `isGui3d` and the ground Z scale.
    /// The outer option is absent if the resolved model metadata is unavailable.
    pub fn baked_stack_step(
        &self,
        stack: &ItemStack,
        version: i32,
        context: &ItemRenderContext,
    ) -> Option<Option<f32>> {
        let model = self.models.get(&ItemModelKey::new(stack, version))?;
        let mut path = Vec::new();
        let first_layer = first_baked_layer(&model.model, stack, context, &mut path)??;
        let flat = match first_layer.kind {
            ItemMeshKind::Generated => true,
            ItemMeshKind::Cuboid => false,
            ItemMeshKind::Special => !model.special_layouts.get(&path)?,
            _ => return None,
        };
        Some(flat.then(|| 0.09375 * first_layer.display.ground.unwrap_or_default().scale[2]))
    }

    /// Ground Y scale of the first selected baked layer, before other model transforms.
    /// Returns `None` when that layer cannot be determined.
    pub fn baked_ground_scale_y(
        &self,
        stack: &ItemStack,
        version: i32,
        context: &ItemRenderContext,
    ) -> Option<f32> {
        let model = self.models.get(&ItemModelKey::new(stack, version))?;
        let first_layer = first_baked_layer(&model.model, stack, context, &mut Vec::new())??;
        Some(first_layer.display.ground.unwrap_or_default().scale[1])
    }

    pub fn resolve(
        &self,
        stack: &ItemStack,
        data_version: i32,
        context: &ItemRenderContext,
    ) -> ItemMesh {
        let key = ItemModelKey::new(stack, data_version);
        let Some(model) = self.models.get(&key) else {
            return self.missing_mesh(context);
        };

        let mut quads = Vec::new();
        let mut special = None;
        let mut kind = ItemMeshKind::Empty;
        let mut gui_light = GuiLight::Side;
        let mut diagnostics = self.diagnostics.clone();
        resolve_model(
            &model.model,
            stack,
            context,
            Transform::IDENTITY,
            &self.textures,
            &mut quads,
            &mut special,
            &mut kind,
            &mut gui_light,
            &mut diagnostics.special_model_issues,
        );

        if special.is_some() {
            diagnostics.missing_special_handlers += 1;
        }

        if quads.is_empty() && special.is_none() {
            return match &model.model {
                ItemModel::Missing => self.missing_mesh(context),
                _ => ItemMesh {
                    quads,
                    special,
                    gui_light,
                    kind: ItemMeshKind::Empty,
                    bounds: [0.0; 6],
                    diagnostics,
                },
            };
        }

        for quad in &mut quads {
            if quad.texture == NO_TEXTURE {
                quad.tint = Rgba::rgb(0x9E, 0x9E, 0x9E);
                quad.layer = Some(RenderLayer::Opaque);
            } else if quad.layer.is_none() {
                quad.layer = Some(if self.textures.has_transparency(quad.texture) {
                    RenderLayer::Cutout
                } else {
                    RenderLayer::Opaque
                });
            }
        }

        let bounds = bounds(&quads);
        ItemMesh {
            quads,
            special,
            gui_light,
            kind,
            bounds,
            diagnostics,
        }
    }

    pub fn textures(&self) -> &TextureSet {
        &self.textures
    }

    pub fn diagnostics(&self) -> &ItemDiagnostics {
        &self.diagnostics
    }

    pub fn has_special_handler(&self, kind: &str) -> bool {
        self.handlers.is_registered(kind)
    }

    fn missing_mesh(&self, context: &ItemRenderContext) -> ItemMesh {
        let transform = Transform::from_display(None, context.display_context);
        let mut quads = board_quads(Rgba::rgb(0xFF, 0x00, 0xFF));
        for quad in &mut quads {
            transform_quad(quad, transform);
        }
        ItemMesh {
            bounds: bounds(&quads),
            quads,
            special: None,
            gui_light: GuiLight::Side,
            kind: ItemMeshKind::Missing,
            diagnostics: self.diagnostics.clone(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_model(
    model: &ItemModel,
    stack: &ItemStack,
    context: &ItemRenderContext,
    parent: Transform,
    textures: &TextureSet,
    quads: &mut Vec<ModelQuad>,
    special: &mut Option<SpecialItemModel>,
    kind: &mut ItemMeshKind,
    gui_light: &mut GuiLight,
    special_model_issues: &mut Vec<String>,
) {
    match model {
        ItemModel::Geometry(geometry) => {
            resolve_geometry(geometry, context, parent, textures, quads, kind, gui_light)
        }
        ItemModel::Composite(composite) => {
            let parent = parent.then(composite.transformation);
            for child in &composite.children {
                resolve_model(
                    child,
                    stack,
                    context,
                    parent,
                    textures,
                    quads,
                    special,
                    kind,
                    gui_light,
                    special_model_issues,
                );
            }
        }
        ItemModel::LegacySelect(_)
        | ItemModel::Select(_)
        | ItemModel::Range(_)
        | ItemModel::Condition(_) => {
            if let Some((_, selected, transform)) = selected_branch(model, stack, context) {
                let parent = parent.then(transform);
                resolve_model(
                    selected,
                    stack,
                    context,
                    parent,
                    textures,
                    quads,
                    special,
                    kind,
                    gui_light,
                    special_model_issues,
                );
            } else if quads.is_empty() && special.is_none() {
                *kind = ItemMeshKind::Missing;
            }
        }
        ItemModel::Special(value) => {
            if value.kind == "bundle/selected_item" {
                if !context.bundle_selected {
                    return;
                }
                // The saved codec restores selectedItem=-1. A boolean cannot
                // identify the transient GUI selection among saved contents.
                special_model_issues.push(
                    "bundle/selected_item: selected item index is transient GUI state absent from saved components and ItemRenderContext".into(),
                );
            }
            if special.is_none() {
                let mut value = value.clone();
                value.transformation = value.transformation.then(parent);
                *gui_light = value.gui_light;
                *special = Some(value);
                if quads.is_empty() {
                    *kind = ItemMeshKind::Special;
                }
            }
        }
        ItemModel::Empty => {
            if quads.is_empty() && special.is_none() {
                *kind = ItemMeshKind::Empty;
            }
        }
        ItemModel::Missing => {
            if quads.is_empty() && special.is_none() {
                *kind = ItemMeshKind::Missing;
            }
        }
    }
}

// Vanilla's cluster renderer reads the first populated layer, even when later
// layers use different models. Unknown layers cannot be treated as empty.
fn first_baked_layer<'a>(
    model: &'a ItemModel,
    stack: &ItemStack,
    context: &ItemRenderContext,
    path: &mut Vec<usize>,
) -> Option<Option<&'a GeometryModel>> {
    match model {
        ItemModel::Geometry(geometry) => Some(Some(geometry)),
        ItemModel::Empty => Some(None),
        ItemModel::Composite(composite) => {
            for (index, child) in composite.children.iter().enumerate() {
                path.push(index);
                if let Some(layer) = first_baked_layer(child, stack, context, path)? {
                    return Some(Some(layer));
                }
                path.pop();
            }
            Some(None)
        }
        ItemModel::Special(_) | ItemModel::Missing => None,
        _ => {
            let (index, selected, _) = selected_branch(model, stack, context)?;
            path.push(index);
            let layer = first_baked_layer(selected, stack, context, path)?;
            if layer.is_none() {
                path.pop();
            }
            Some(layer)
        }
    }
}

fn selected_branch<'a>(
    model: &'a ItemModel,
    stack: &ItemStack,
    context: &ItemRenderContext,
) -> Option<(usize, &'a ItemModel, Transform)> {
    match model {
        ItemModel::LegacySelect(select) => {
            let (index, model) = select_legacy_model(select, stack, context);
            Some((index, model, Transform::IDENTITY))
        }
        ItemModel::Select(select) => {
            let value = select.property.select_value(stack, context);
            let (index, selected) = value
                .as_deref()
                .and_then(|value| {
                    select
                        .cases
                        .iter()
                        .enumerate()
                        .find(|(_, case)| case.when.iter().any(|candidate| candidate == value))
                        .map(|(index, case)| (index, case.model.as_ref()))
                })
                .or_else(|| {
                    select
                        .fallback
                        .as_deref()
                        .map(|model| (select.cases.len(), model))
                })?;
            Some((index, selected, select.transformation))
        }
        ItemModel::Range(range) => {
            let value = range
                .property
                .range_value(stack, context)
                .map(|value| value * range.scale);
            let (index, selected) = value
                .and_then(|value| {
                    range
                        .entries
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(_, entry)| entry.threshold <= value)
                        .map(|(index, entry)| (index, entry.model.as_ref()))
                })
                .or_else(|| {
                    range
                        .fallback
                        .as_deref()
                        .map(|model| (range.entries.len(), model))
                })?;
            Some((index, selected, range.transformation))
        }
        ItemModel::Condition(condition) => {
            let (index, selected) = if condition
                .property
                .condition_value(stack, context)
                .unwrap_or(false)
            {
                (0, condition.on_true.as_ref())
            } else {
                (1, condition.on_false.as_ref())
            };
            Some((index, selected, condition.transformation))
        }
        _ => None,
    }
}

fn select_legacy_model<'a>(
    select: &'a LegacySelectModel,
    stack: &ItemStack,
    context: &ItemRenderContext,
) -> (usize, &'a ItemModel) {
    select
        .overrides
        .iter()
        .enumerate()
        .rev()
        .find(|(_, entry)| legacy_matches(&entry.predicate, stack, context))
        .map(|(index, entry)| (index, entry.model.as_ref()))
        .unwrap_or((select.overrides.len(), select.base.as_ref()))
}

fn resolve_geometry(
    geometry: &GeometryModel,
    context: &ItemRenderContext,
    parent: Transform,
    textures: &TextureSet,
    quads: &mut Vec<ModelQuad>,
    kind: &mut ItemMeshKind,
    gui_light: &mut GuiLight,
) {
    if geometry.quads.is_empty() {
        return;
    }
    let display = Transform::from_display(
        geometry.display.get(context.display_context),
        context.display_context,
    );
    // Unlike cuboid JSON, special renderer vertices are native model pixels.
    // Vanilla applies the complete special node transform before ItemTransform's
    // centering/display matrix (ItemStackRenderState.LayerRenderState).
    let transform = if geometry.kind == ItemMeshKind::Special {
        Transform::scale([1.0 / 16.0; 3])
            .then(geometry.transformation)
            .then(parent)
            .then(Transform::scale([16.0; 3]))
            .then(display)
    } else {
        display.then(geometry.transformation).then(parent)
    };
    let had_quads = !quads.is_empty();
    for quad in &geometry.quads {
        let mut quad = quad.clone();
        if geometry.kind == ItemMeshKind::Special {
            crate::special_shapes::map_quad(&mut quad, transform);
        } else {
            transform_quad(&mut quad, transform);
        }
        if quad.texture == NO_TEXTURE {
            quad.tint = Rgba::rgb(0x9E, 0x9E, 0x9E);
            quad.layer = Some(RenderLayer::Opaque);
        } else if quad.layer.is_none() {
            quad.layer = Some(if textures.has_transparency(quad.texture) {
                RenderLayer::Cutout
            } else {
                RenderLayer::Opaque
            });
        }
        quads.push(quad);
    }
    *kind = if had_quads {
        ItemMeshKind::Composite
    } else {
        geometry.kind
    };
    *gui_light = geometry.gui_light;
}

fn transform_quad(quad: &mut ModelQuad, transform: Transform) {
    for vertex in &mut quad.vertices {
        *vertex = transform.apply_point(*vertex);
    }
    let normal = transform.apply_vector(quad.normal);
    let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    if length > f32::EPSILON {
        quad.normal = [normal[0] / length, normal[1] / length, normal[2] / length];
    }
}

fn board_quads(tint: Rgba) -> Vec<ModelQuad> {
    vec![
        ModelQuad {
            vertices: [
                [0.0, 0.0, 8.5],
                [16.0, 0.0, 8.5],
                [16.0, 16.0, 8.5],
                [0.0, 16.0, 8.5],
            ],
            normal: [0.0, 0.0, 1.0],
            face: FaceDirection::South,
            cullface: None,
            uv: [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            texture: NO_TEXTURE,
            tint,
            layer: Some(RenderLayer::Opaque),
            shade: false,
        },
        ModelQuad {
            vertices: [
                [0.0, 0.0, 7.5],
                [0.0, 16.0, 7.5],
                [16.0, 16.0, 7.5],
                [16.0, 0.0, 7.5],
            ],
            normal: [0.0, 0.0, -1.0],
            face: FaceDirection::North,
            cullface: None,
            uv: [[1.0, 1.0], [1.0, 0.0], [0.0, 0.0], [0.0, 1.0]],
            texture: NO_TEXTURE,
            tint,
            layer: Some(RenderLayer::Opaque),
            shade: false,
        },
    ]
}

fn bounds(quads: &[ModelQuad]) -> [f32; 6] {
    if quads.is_empty() {
        return [0.0; 6];
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for quad in quads {
        for vertex in quad.vertices {
            for index in 0..3 {
                min[index] = min[index].min(vertex[index]);
                max[index] = max[index].max(vertex[index]);
            }
        }
    }
    [min[0], min[1], min[2], max[0], max[1], max[2]]
}

#[derive(Debug, Clone)]
pub struct ItemMesh {
    pub quads: Vec<ModelQuad>,
    pub special: Option<SpecialItemModel>,
    pub gui_light: GuiLight,
    pub kind: ItemMeshKind,
    pub bounds: [f32; 6],
    pub diagnostics: ItemDiagnostics,
}

impl ItemMesh {
    /// Only unresolved special descriptors remain here; successful built-ins
    /// emit ordinary, transformed quads and require no downstream handler.
    pub fn has_unresolved_special(&self) -> bool {
        self.special.is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.quads.is_empty() && self.special.is_none()
    }
}
