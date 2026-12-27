use crate::ItemMeshKind;
use crate::definition::legacy_special_kind;
use crate::diagnostics::ItemDiagnostics;
use crate::model::{
    CompositeModel, ConditionModel, GeometryModel, ItemModel, RangeEntry, RangeModel, SelectCase,
    SelectModel, build_cuboid, build_generated_with_trims,
};
use crate::property::ItemProperty;
use crate::special::{SpecialItemModel, TransformSpec};
use crate::tint::TintSource;
use crate::transform::Transform;
use crate::trim_textures::TrimTextures;
use blockscope_material::{AssetSource, GuiLight, ModelChain, TextureSet, resolve_model};
use blockscope_mesh::Rgba;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

const MAX_DEPTH: usize = 64;

pub fn load_modern_definition(
    source: &AssetSource,
    item_id: &str,
    stack: &crate::ItemStack,
    definition_path: &str,
    textures: &mut TextureSet,
    diagnostics: &mut ItemDiagnostics,
) -> Option<ItemModel> {
    load_modern_definition_with_trims(
        source,
        item_id,
        stack,
        definition_path,
        textures,
        diagnostics,
        &mut TrimTextures::default(),
    )
}

pub(crate) fn load_modern_definition_with_trims(
    source: &AssetSource,
    item_id: &str,
    stack: &crate::ItemStack,
    definition_path: &str,
    textures: &mut TextureSet,
    diagnostics: &mut ItemDiagnostics,
    trims: &mut TrimTextures,
) -> Option<ItemModel> {
    let path = format!(
        "assets/minecraft/items/{}.json",
        definition_path
            .strip_prefix("minecraft:")
            .unwrap_or(definition_path)
    );
    let Some(bytes) = source.read(&path).ok().flatten() else {
        diagnostics.missing_models += 1;
        return None;
    };
    let json: Value = match serde_json::from_slice(&bytes) {
        Ok(json) => json,
        Err(_) => {
            diagnostics.missing_models += 1;
            return None;
        }
    };
    let model = json.get("model")?;
    let mut loader = ModernLoader {
        source,
        stack,
        textures,
        diagnostics,
        trims,
        models: HashMap::new(),
    };
    Some(loader.node(item_id, model, 0))
}

struct ModernLoader<'a> {
    source: &'a AssetSource,
    stack: &'a crate::ItemStack,
    textures: &'a mut TextureSet,
    diagnostics: &'a mut ItemDiagnostics,
    trims: &'a mut TrimTextures,
    models: HashMap<String, Option<Arc<ModelChain>>>,
}

impl ModernLoader<'_> {
    fn node(&mut self, item_id: &str, value: &Value, depth: usize) -> ItemModel {
        if depth > MAX_DEPTH {
            self.diagnostics.unsupported_definitions += 1;
            return ItemModel::Missing;
        }
        let Some(type_name) = value.get("type").and_then(Value::as_str) else {
            self.diagnostics.unsupported_definitions += 1;
            return ItemModel::Missing;
        };
        let type_name = type_name.strip_prefix("minecraft:").unwrap_or(type_name);
        match type_name {
            "model" => self.model_node(item_id, value, depth),
            "composite" => {
                let children = value
                    .get("models")
                    .and_then(Value::as_array)
                    .map(|models| {
                        models
                            .iter()
                            .map(|model| self.node(item_id, model, depth + 1))
                            .collect()
                    })
                    .unwrap_or_default();
                ItemModel::Composite(CompositeModel {
                    children,
                    transformation: transformation(value),
                })
            }
            "select" => self.select_node(item_id, value, depth),
            "range_dispatch" => self.range_node(item_id, value, depth),
            "condition" => self.condition_node(item_id, value, depth),
            "special" => self.special_node(item_id, value),
            "empty" => ItemModel::Empty,
            "bundle/selected_item" => ItemModel::Special(SpecialItemModel {
                kind: "bundle/selected_item".to_string(),
                base: None,
                options: BTreeMap::new(),
                display: Default::default(),
                gui_light: GuiLight::Side,
                transformation: transformation(value),
            }),
            _ => {
                self.diagnostics.unsupported_definitions += 1;
                ItemModel::Missing
            }
        }
    }

    fn model_node(&mut self, item_id: &str, value: &Value, _depth: usize) -> ItemModel {
        let Some(path) = value.get("model").and_then(Value::as_str) else {
            self.diagnostics.missing_models += 1;
            return ItemModel::Missing;
        };
        let tints = parse_tints(value.get("tints"), self.diagnostics);
        let Some(chain) = resolve_model(self.source, path, &mut self.models, &mut Vec::new())
        else {
            self.diagnostics.missing_models += 1;
            return ItemModel::Missing;
        };
        let transformation = transformation(value);
        if chain.is_entity() {
            self.diagnostics.special_models += 1;
            return ItemModel::Special(SpecialItemModel {
                kind: legacy_special_kind(item_id),
                base: Some(path.to_string()),
                options: BTreeMap::new(),
                display: chain.display.clone(),
                gui_light: chain.gui_light,
                transformation,
            });
        }

        let tint = |index: Option<i32>| {
            index
                .and_then(|index| tints.get(index.max(0) as usize))
                .and_then(Option::as_ref)
                .map(|source| source.resolve(self.stack))
                .unwrap_or(Rgba::WHITE)
        };
        let generated = chain.is_generated();
        let (kind, quads) = if generated {
            (
                ItemMeshKind::Generated,
                build_generated_with_trims(&chain, self.source, self.textures, self.trims, tint),
            )
        } else {
            (
                ItemMeshKind::Cuboid,
                build_cuboid(&chain, self.source, self.textures, tint),
            )
        };
        match (&quads, generated) {
            (None, _) => self.diagnostics.empty_models += 1,
            (Some(_), true) => self.diagnostics.generated_models += 1,
            (Some(_), false) => self.diagnostics.cuboid_models += 1,
        }
        // BlockModelWrapper creates a layer even if its model supplies no faces.
        ItemModel::Geometry(GeometryModel {
            quads: quads.unwrap_or_default(),
            display: chain.display.clone(),
            gui_light: chain.gui_light,
            kind,
            transformation,
        })
    }

    fn select_node(&mut self, item_id: &str, value: &Value, depth: usize) -> ItemModel {
        let fallback = value
            .get("fallback")
            .map(|model| self.node(item_id, model, depth + 1));
        let Some(property_name) = value.get("property").and_then(Value::as_str) else {
            self.diagnostics.unsupported_properties += 1;
            return fallback.unwrap_or(ItemModel::Missing);
        };
        let Some(property) = ItemProperty::from_select(property_name, value) else {
            self.diagnostics.unsupported_properties += 1;
            return fallback.unwrap_or(ItemModel::Missing);
        };
        let cases = value
            .get("cases")
            .and_then(Value::as_array)
            .map(|cases| {
                cases
                    .iter()
                    .filter_map(|case| {
                        let when = case.get("when")?;
                        let when = match when {
                            Value::String(value) => vec![value.clone()],
                            Value::Array(values) => values
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect(),
                            _ => return None,
                        };
                        let model = case.get("model")?;
                        Some(SelectCase {
                            when,
                            model: Box::new(self.node(item_id, model, depth + 1)),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        ItemModel::Select(SelectModel {
            property,
            cases,
            fallback: fallback.map(Box::new),
            transformation: transformation(value),
        })
    }

    fn range_node(&mut self, item_id: &str, value: &Value, depth: usize) -> ItemModel {
        let fallback = value
            .get("fallback")
            .map(|model| self.node(item_id, model, depth + 1));
        let Some(property_name) = value.get("property").and_then(Value::as_str) else {
            self.diagnostics.unsupported_properties += 1;
            return fallback.unwrap_or(ItemModel::Missing);
        };
        let Some(property) = ItemProperty::from_range(property_name, value) else {
            self.diagnostics.unsupported_properties += 1;
            return fallback.unwrap_or(ItemModel::Missing);
        };
        let mut entries = value
            .get("entries")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| {
                        Some(RangeEntry {
                            threshold: entry.get("threshold")?.as_f64()? as f32,
                            model: Box::new(self.node(item_id, entry.get("model")?, depth + 1)),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        entries.sort_by(|left, right| left.threshold.total_cmp(&right.threshold));
        ItemModel::Range(RangeModel {
            property,
            scale: value.get("scale").and_then(Value::as_f64).unwrap_or(1.0) as f32,
            entries,
            fallback: fallback.map(Box::new),
            transformation: transformation(value),
        })
    }

    fn condition_node(&mut self, item_id: &str, value: &Value, depth: usize) -> ItemModel {
        let Some(property_name) = value.get("property").and_then(Value::as_str) else {
            self.diagnostics.unsupported_properties += 1;
            return ItemModel::Missing;
        };
        let Some(property) = ItemProperty::from_condition(property_name, value) else {
            self.diagnostics.unsupported_properties += 1;
            return ItemModel::Missing;
        };
        let on_true = value
            .get("on_true")
            .map(|model| self.node(item_id, model, depth + 1))
            .unwrap_or(ItemModel::Missing);
        let on_false = value
            .get("on_false")
            .map(|model| self.node(item_id, model, depth + 1))
            .unwrap_or(ItemModel::Missing);
        ItemModel::Condition(ConditionModel {
            property,
            on_true: Box::new(on_true),
            on_false: Box::new(on_false),
            transformation: transformation(value),
        })
    }

    fn special_node(&mut self, item_id: &str, value: &Value) -> ItemModel {
        let model = value.get("model").cloned().unwrap_or(Value::Null);
        let kind = model
            .get("type")
            .and_then(Value::as_str)
            .map(|kind| kind.strip_prefix("minecraft:").unwrap_or(kind).to_string())
            .unwrap_or_else(|| legacy_special_kind(item_id));
        let options = model
            .as_object()
            .map(|object| {
                object
                    .iter()
                    .filter(|(key, _)| key.as_str() != "type")
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let base = value.get("base").and_then(Value::as_str);
        let chain = base
            .and_then(|base| resolve_model(self.source, base, &mut self.models, &mut Vec::new()));
        if base.is_some() && chain.is_none() {
            self.diagnostics.missing_models += 1;
        }
        self.diagnostics.special_models += 1;
        ItemModel::Special(SpecialItemModel {
            kind,
            base: base.map(str::to_string),
            options,
            display: chain
                .as_ref()
                .map(|chain| chain.display.clone())
                .unwrap_or_default(),
            gui_light: chain
                .as_ref()
                .map(|chain| chain.gui_light)
                .unwrap_or(GuiLight::Side),
            transformation: transformation(value),
        })
    }
}

fn parse_tints(
    value: Option<&Value>,
    diagnostics: &mut ItemDiagnostics,
) -> Vec<Option<TintSource>> {
    value
        .and_then(Value::as_array)
        .map(|tints| {
            tints
                .iter()
                .map(|tint| {
                    let parsed = TintSource::parse(tint);
                    if parsed.is_none() {
                        diagnostics.unsupported_tints += 1;
                    }
                    parsed
                })
                .collect()
        })
        .unwrap_or_default()
}

fn transformation(value: &Value) -> Transform {
    value
        .get("transformation")
        .and_then(|value| serde_json::from_value::<TransformSpec>(value.clone()).ok())
        .map(|spec| Transform::from_spec(&spec))
        .unwrap_or_default()
}
