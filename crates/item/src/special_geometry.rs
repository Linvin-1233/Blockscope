use crate::{
    GeometryModel, ItemDiagnostics, ItemMeshKind, ItemModel, ItemStack, SpecialItemHandlers,
    SpecialItemModel, Transform, special_kind_available,
};
use blockscope_material::{AssetSource, ModelChain, TextureSet, resolve_model};
use std::collections::HashMap;
use std::sync::Arc;

/// Resolve all reachable branches while IO is permitted. A descriptor is replaced
/// only after a real renderer produced its geometry; string registrations alone
/// never turn an unsupported model into a successful handler.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare(
    model: &mut ItemModel,
    stack: &ItemStack,
    version: i32,
    source: &AssetSource,
    textures: &mut TextureSet,
    diagnostics: &mut ItemDiagnostics,
    handlers: &mut SpecialItemHandlers,
) -> HashMap<Vec<usize>, bool> {
    let mut preparation = Preparation {
        stack,
        version,
        source,
        textures,
        diagnostics,
        handlers,
        special_layouts: HashMap::new(),
        bases: HashMap::new(),
    };
    preparation.visit(model, &mut Vec::new());
    preparation.special_layouts
}

struct Preparation<'a> {
    stack: &'a ItemStack,
    version: i32,
    source: &'a AssetSource,
    textures: &'a mut TextureSet,
    diagnostics: &'a mut ItemDiagnostics,
    handlers: &'a mut SpecialItemHandlers,
    special_layouts: HashMap<Vec<usize>, bool>,
    bases: HashMap<String, Option<Arc<ModelChain>>>,
}

impl Preparation<'_> {
    fn visit(&mut self, model: &mut ItemModel, path: &mut Vec<usize>) {
        match model {
            ItemModel::Special(special) => {
                match build(
                    special,
                    self.stack,
                    self.version,
                    self.source,
                    self.textures,
                    self.diagnostics,
                ) {
                    Ok(Some(geometry)) => {
                        // SpecialModelWrapper provides the baked base to the item layer.
                        if crate::uses_baked_stack_clusters(self.version)
                            && let Some(base) = special.base.as_deref()
                            && let Some(model) =
                                resolve_model(self.source, base, &mut self.bases, &mut Vec::new())
                        {
                            self.special_layouts
                                .insert(path.clone(), !model.is_generated());
                        }
                        self.handlers.register(special.kind.clone());
                        *model = ItemModel::Geometry(geometry);
                    }
                    Ok(None) => *model = ItemModel::Empty,
                    Err(reason) => self
                        .diagnostics
                        .special_model_issues
                        .push(format!("{}: {reason}", special.kind)),
                }
            }
            ItemModel::Composite(value) => {
                for (index, model) in value.children.iter_mut().enumerate() {
                    self.visit_child(model, path, index);
                }
            }
            ItemModel::LegacySelect(value) => {
                self.visit_child(&mut value.base, path, value.overrides.len());
                for (index, entry) in value.overrides.iter_mut().enumerate() {
                    self.visit_child(&mut entry.model, path, index);
                }
            }
            ItemModel::Select(value) => {
                for (index, entry) in value.cases.iter_mut().enumerate() {
                    self.visit_child(&mut entry.model, path, index);
                }
                if let Some(model) = &mut value.fallback {
                    self.visit_child(model, path, value.cases.len());
                }
            }
            ItemModel::Range(value) => {
                for (index, entry) in value.entries.iter_mut().enumerate() {
                    self.visit_child(&mut entry.model, path, index);
                }
                if let Some(model) = &mut value.fallback {
                    self.visit_child(model, path, value.entries.len());
                }
            }
            ItemModel::Condition(value) => {
                self.visit_child(&mut value.on_true, path, 0);
                self.visit_child(&mut value.on_false, path, 1);
            }
            ItemModel::Geometry(_) | ItemModel::Empty | ItemModel::Missing => (),
        }
    }

    fn visit_child(&mut self, model: &mut ItemModel, path: &mut Vec<usize>, index: usize) {
        path.push(index);
        self.visit(model, path);
        path.pop();
    }
}

fn build(
    special: &SpecialItemModel,
    stack: &ItemStack,
    version: i32,
    source: &AssetSource,
    textures: &mut TextureSet,
    diagnostics: &mut ItemDiagnostics,
) -> Result<Option<GeometryModel>, String> {
    if !special_kind_available(&special.kind, version) {
        return Err(format!("renderer is unavailable in data version {version}"));
    }
    if special.kind == "end_cube" {
        return Err("EndCubeSpecialRenderer requires the vanilla projected multilayer endPortal/endGateway shader; ModelQuad has no effect-material contract".into());
    }
    if special.kind == "bundle/selected_item" {
        // The saved codec restores selectedItem=-1. Selection is transient GUI
        // state, and ItemRenderContext's boolean cannot identify the selected stack.
        return Err("selected item index is transient BundleContents state absent from saved components and ItemRenderContext; never substitute invisible inventory item zero".into());
    }
    let (mut geometry, placement) = crate::special_shapes::build(special, stack, version)?;
    crate::special_components::apply(&mut geometry, special, stack, version, source, diagnostics)?;
    let player = special.kind == "player_head"
        || (special.kind == "head"
            && crate::special_shapes::option(special, "kind") == Some("player"));
    let ids: Vec<_> = geometry.textures.iter().map(|slot| {
        let texture = blockscope_material::load_block_entity_texture(source, textures, &slot.path);
        if texture.is_none() && player {
            let default = crate::special_components::default_profile_texture(stack);
            if slot.path != default {
                diagnostics.special_model_issues.push("player_head profile.texture: local skin asset unavailable; deterministic vanilla default selected".into());
                return textures.load(source, &default);
            }
        }
        texture
    }).collect();
    for quad in &mut geometry.model.quads {
        let slot = usize::from(quad.texture);
        quad.texture = ids[slot].unwrap_or(blockscope_mesh::NO_TEXTURE);
        quad.tint = geometry.textures[slot].tint;
        quad.shade = false;
        quad.cullface = None;
    }
    Ok(Some(GeometryModel {
        quads: geometry.model.quads,
        display: special.display.clone(),
        gui_light: special.gui_light,
        kind: ItemMeshKind::Special,
        // Placement operates on model pixels; the node matrix uses blocks.
        transformation: Transform::scale([16.0; 3])
            .then(placement)
            .then(Transform::scale([1.0 / 16.0; 3]))
            .then(special.transformation),
    }))
}
