use crate::context::ItemRenderContext;
use crate::stack::ItemStack;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum ItemProperty {
    DisplayContext,
    UsingItem,
    Broken,
    ChargeType,
    CrossbowPull,
    FishingRodCast,
    UseCycle { period: f32 },
    UseDuration,
    TrimMaterial,
    BlockState { property: String },
    HasComponent { component: String },
    Compass,
    Time,
    ContextDimension,
    LocalTime,
    BundleSelected,
    CustomModelData { index: usize },
    HolderType,
    KeybindDown,
    ExtendedView,
    ViewEntity,
}

impl ItemProperty {
    pub fn from_select(name: &str, value: &Value) -> Option<Self> {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        Some(match name {
            "display_context" => Self::DisplayContext,
            "charge_type" => Self::ChargeType,
            "trim_material" => Self::TrimMaterial,
            "block_state" => Self::BlockState {
                property: value
                    .get("block_state_property")
                    .and_then(Value::as_str)?
                    .to_string(),
            },
            "custom_model_data" => Self::CustomModelData {
                index: value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize,
            },
            "context_dimension" => Self::ContextDimension,
            "local_time" => Self::LocalTime,
            "holder_type" => Self::HolderType,
            _ => return None,
        })
    }

    pub fn from_range(name: &str, value: &Value) -> Option<Self> {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        Some(match name {
            "use_cycle" => Self::UseCycle {
                period: value.get("period").and_then(Value::as_f64).unwrap_or(1.0) as f32,
            },
            "use_duration" => Self::UseDuration,
            "crossbow/pull" => Self::CrossbowPull,
            "compass" => Self::Compass,
            "time" => Self::Time,
            "custom_model_data" => Self::CustomModelData {
                index: value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize,
            },
            _ => return None,
        })
    }

    pub fn from_condition(name: &str, value: &Value) -> Option<Self> {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        Some(match name {
            "using_item" => Self::UsingItem,
            "broken" => Self::Broken,
            "fishing_rod/cast" => Self::FishingRodCast,
            "has_component" => Self::HasComponent {
                component: value.get("component").and_then(Value::as_str)?.to_string(),
            },
            "bundle/has_selected_item" => Self::BundleSelected,
            "keybind_down" => Self::KeybindDown,
            "extended_view" => Self::ExtendedView,
            "view_entity" => Self::ViewEntity,
            _ => return None,
        })
    }

    pub fn select_value(&self, stack: &ItemStack, context: &ItemRenderContext) -> Option<String> {
        match self {
            Self::DisplayContext => Some(context.display_context.as_str().to_string()),
            Self::ChargeType => Some(
                if context.charged_firework {
                    "rocket"
                } else if context.charged {
                    "arrow"
                } else {
                    "none"
                }
                .to_string(),
            ),
            Self::TrimMaterial => stack.trim_material().map(str::to_string),
            Self::BlockState { property } => stack.block_state_property(property),
            Self::CustomModelData { index } => stack
                .custom_model_data()
                .string(*index)
                .map(str::to_string)
                .or_else(|| {
                    stack
                        .custom_model_data()
                        .float(*index)
                        .map(|value| value.to_string())
                }),
            Self::ContextDimension => Some(context.dimension.as_str().to_string()),
            Self::LocalTime => context.local_time.clone(),
            Self::HolderType => context.holder_type.clone(),
            _ => None,
        }
    }

    pub fn range_value(&self, stack: &ItemStack, context: &ItemRenderContext) -> Option<f32> {
        match self {
            Self::UseCycle { period } => {
                let period = *period;
                if period <= 0.0 {
                    Some(0.0)
                } else {
                    Some((context.use_ticks as f32) % period)
                }
            }
            Self::UseDuration => Some(context.use_ticks as f32),
            Self::CrossbowPull => Some(context.pull),
            Self::Compass => Some(context.compass_angle),
            Self::Time => Some(context.time),
            Self::CustomModelData { index } => {
                Some(stack.custom_model_data().float(*index).unwrap_or(0.0))
            }
            _ => None,
        }
    }

    pub fn condition_value(&self, stack: &ItemStack, context: &ItemRenderContext) -> Option<bool> {
        let path = stack.id.strip_prefix("minecraft:").unwrap_or(&stack.id);
        Some(match self {
            Self::UsingItem => context.using_item,
            Self::Broken => context.broken || (path == "elytra" && stack.damage() >= 432),
            Self::FishingRodCast => context.using_item && path == "fishing_rod",
            Self::HasComponent { component } => stack.has_component(component),
            Self::BundleSelected => context.bundle_selected,
            Self::KeybindDown | Self::ExtendedView | Self::ViewEntity => false,
            _ => return None,
        })
    }
}

/// Evaluate a legacy item model predicate list. Vanilla keeps the last
/// matching override, and every predicate must be greater than or equal to
/// its threshold.
pub fn legacy_matches(
    predicate: &BTreeMap<String, f32>,
    stack: &ItemStack,
    context: &ItemRenderContext,
) -> bool {
    predicate.iter().all(|(name, threshold)| {
        let actual = legacy_value(name, stack, context);
        actual.is_some_and(|actual| actual >= *threshold)
    })
}

fn legacy_value(name: &str, stack: &ItemStack, context: &ItemRenderContext) -> Option<f32> {
    let path = stack.id.strip_prefix("minecraft:").unwrap_or(&stack.id);
    Some(match name {
        "damage" => stack.damage() as f32,
        "damaged" => (stack.damage() > 0) as u8 as f32,
        "broken" => (context.broken || (path == "elytra" && stack.damage() >= 432)) as u8 as f32,
        "custom_model_data" => stack.custom_model_data().float(0).unwrap_or(0.0),
        "pulling" => (context.using_item && (path == "bow" || path == "crossbow")) as u8 as f32,
        "pull" => context.pull,
        "blocking" => (context.using_item && path == "shield") as u8 as f32,
        "charged" => context.charged as u8 as f32,
        "firework" => context.charged_firework as u8 as f32,
        "cast" => (context.using_item && path == "fishing_rod") as u8 as f32,
        "angle" => context.compass_angle,
        "time" => context.time,
        "throwing" => (context.using_item && path == "trident") as u8 as f32,
        "trim_type" => trim_type(stack.trim_material())?,
        _ => return None,
    })
}

pub fn trim_type(material: Option<&str>) -> Option<f32> {
    let material = material?;
    let material = material.strip_prefix("minecraft:").unwrap_or(material);
    Some(match material {
        "quartz" => 0.1,
        "iron" => 0.2,
        "netherite" => 0.3,
        "redstone" => 0.4,
        "copper" => 0.5,
        "gold" => 0.6,
        "emerald" => 0.7,
        "diamond" => 0.8,
        "lapis" => 0.9,
        "amethyst" => 1.0,
        "resin" => 1.1,
        _ => return None,
    })
}
