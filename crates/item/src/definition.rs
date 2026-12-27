use crate::ItemMeshKind;
use crate::diagnostics::ItemDiagnostics;
use crate::model::{
    GeometryModel, ItemModel, LegacyOverride, LegacySelectModel, build_cuboid,
    build_generated_with_trims,
};
use crate::special::SpecialItemModel;
use crate::transform::Transform;
use crate::trim_textures::TrimTextures;
use blockscope_material::{AssetSource, ModelChain, TextureSet, resolve_model};
use blockscope_mesh::Rgba;
use std::collections::HashMap;
use std::sync::Arc;

/// Load a legacy (`models/item`) model tree.
pub fn load_legacy_model(
    source: &AssetSource,
    item_id: &str,
    model_path: &str,
    textures: &mut TextureSet,
    tint: &mut dyn FnMut(Option<i32>) -> Rgba,
    diagnostics: &mut ItemDiagnostics,
) -> Option<ItemModel> {
    load_legacy_model_with_trims(
        source,
        item_id,
        model_path,
        textures,
        tint,
        diagnostics,
        &mut TrimTextures::default(),
    )
}

pub(crate) fn load_legacy_model_with_trims(
    source: &AssetSource,
    item_id: &str,
    model_path: &str,
    textures: &mut TextureSet,
    tint: &mut dyn FnMut(Option<i32>) -> Rgba,
    diagnostics: &mut ItemDiagnostics,
    trims: &mut TrimTextures,
) -> Option<ItemModel> {
    let mut loader = LegacyLoader {
        source,
        textures,
        diagnostics,
        trims,
        models: HashMap::new(),
    };
    loader.load(item_id, model_path, &mut Vec::new(), tint)
}

struct LegacyLoader<'a> {
    source: &'a AssetSource,
    textures: &'a mut TextureSet,
    diagnostics: &'a mut ItemDiagnostics,
    trims: &'a mut TrimTextures,
    models: HashMap<String, Option<Arc<ModelChain>>>,
}

impl LegacyLoader<'_> {
    fn load(
        &mut self,
        item_id: &str,
        path: &str,
        stack: &mut Vec<String>,
        tint: &mut dyn FnMut(Option<i32>) -> Rgba,
    ) -> Option<ItemModel> {
        let path = normalize_model_path(path);
        if stack.iter().any(|entry| entry == &path) {
            return None;
        }
        stack.push(path.clone());
        let chain = resolve_model(self.source, &path, &mut self.models, &mut Vec::new());
        let model = match chain {
            Some(chain) => {
                self.diagnostics.models_loaded += 1;
                let base = self.build_base(item_id, &path, &chain, tint);
                let overrides = self.load_overrides(item_id, &chain, stack, tint);
                if overrides.is_empty() {
                    base
                } else {
                    self.diagnostics.composite_models += 1;
                    ItemModel::LegacySelect(LegacySelectModel {
                        base: Box::new(base),
                        overrides,
                    })
                }
            }
            None => {
                self.diagnostics.missing_models += 1;
                ItemModel::Missing
            }
        };
        stack.pop();
        Some(model)
    }

    fn build_base(
        &mut self,
        item_id: &str,
        path: &str,
        chain: &ModelChain,
        tint: &mut dyn FnMut(Option<i32>) -> Rgba,
    ) -> ItemModel {
        if chain.is_entity() {
            self.diagnostics.special_models += 1;
            return ItemModel::Special(SpecialItemModel {
                kind: legacy_special_kind(item_id),
                base: Some(path.to_string()),
                options: Default::default(),
                display: chain.display.clone(),
                gui_light: chain.gui_light,
                transformation: Transform::IDENTITY,
            });
        }

        if chain.is_generated() {
            if let Some(quads) = build_generated_with_trims(
                chain,
                self.source,
                self.textures,
                self.trims,
                &mut *tint,
            ) {
                self.diagnostics.generated_models += 1;
                return ItemModel::Geometry(GeometryModel {
                    quads,
                    display: chain.display.clone(),
                    gui_light: chain.gui_light,
                    kind: ItemMeshKind::Generated,
                    transformation: Transform::IDENTITY,
                });
            }
            self.diagnostics.empty_models += 1;
            return ItemModel::Empty;
        }

        if let Some(quads) = build_cuboid(chain, self.source, self.textures, &mut *tint) {
            self.diagnostics.cuboid_models += 1;
            return ItemModel::Geometry(GeometryModel {
                quads,
                display: chain.display.clone(),
                gui_light: chain.gui_light,
                kind: ItemMeshKind::Cuboid,
                transformation: Transform::IDENTITY,
            });
        }

        self.diagnostics.empty_models += 1;
        ItemModel::Empty
    }

    fn load_overrides(
        &mut self,
        item_id: &str,
        chain: &ModelChain,
        stack: &mut Vec<String>,
        tint: &mut dyn FnMut(Option<i32>) -> Rgba,
    ) -> Vec<LegacyOverride> {
        let mut overrides = Vec::new();
        for entry in &chain.overrides {
            let path = normalize_model_path(&entry.model);
            if stack.iter().any(|loaded| loaded == &path) {
                continue;
            }
            self.diagnostics.legacy_predicates += 1;
            if let Some(model) = self.load(item_id, &path, stack, tint) {
                overrides.push(LegacyOverride {
                    predicate: entry.predicate.clone(),
                    model: Box::new(model),
                });
            }
        }
        overrides
    }
}

pub fn normalize_model_path(path: &str) -> String {
    let path = path.strip_prefix("minecraft:").unwrap_or(path);
    path.trim_start_matches("models/").to_string()
}

pub fn legacy_special_kind(item_id: &str) -> String {
    let path = item_id.strip_prefix("minecraft:").unwrap_or(item_id);
    if path.contains("chest") {
        "chest".to_string()
    } else if path.contains("shulker_box") {
        "shulker_box".to_string()
    } else if path.contains("banner") {
        "banner".to_string()
    } else if path == "bed" || path.ends_with("_bed") {
        "bed".to_string()
    } else if path == "player_head" {
        "player_head".to_string()
    } else if path.ends_with("_head") || path.ends_with("_skull") {
        "head".to_string()
    } else if path == "shield" || path.ends_with("_shield") {
        "shield".to_string()
    } else if path == "conduit" {
        "conduit".to_string()
    } else if path == "decorated_pot" {
        "decorated_pot".to_string()
    } else {
        path.to_string()
    }
}
