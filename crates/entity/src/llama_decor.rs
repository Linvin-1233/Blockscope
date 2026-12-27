use crate::equipment::nonempty_stack;
use crate::{EntityVariant, ModelFamily, ModelPart, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::sync::Arc;

const BODY_ARMOR_NBT: i32 = 3837; // 1.20.5
const EQUIPMENT_ASSETS: i32 = 4080; // 1.21.2
const ASSET_ID_FIELD: i32 = 4189; // 1.21.4
const EQUIPMENT_NBT: i32 = 4325; // 1.21.5
const DEDICATED_BABY_DECOR: i32 = 4786; // 26.1

const COLORS: &[&str] = &[
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

#[derive(Clone, Copy)]
enum CarpetSlot {
    DecorItem,
    BodyArmorItem,
    Equipment,
}

impl CarpetSlot {
    fn for_version(data_version: i32) -> Self {
        match data_version {
            ..BODY_ARMOR_NBT => Self::DecorItem,
            BODY_ARMOR_NBT..EQUIPMENT_NBT => Self::BodyArmorItem,
            _ => Self::Equipment,
        }
    }

    fn root_key(self) -> &'static str {
        match self {
            Self::DecorItem => "DecorItem",
            Self::BodyArmorItem => "body_armor_item",
            Self::Equipment => "equipment",
        }
    }

    fn stack(self, entity: &Entity) -> Option<&NbtCompound> {
        let value = entity.data.get(self.root_key())?;
        let value = if let Self::Equipment = self {
            let NbtValue::Compound(equipment) = value else {
                return None;
            };
            equipment.get("body")?
        } else {
            value
        };
        let NbtValue::Compound(stack) = value else {
            return None;
        };
        if !nonempty_stack(value) {
            return None;
        }
        Some(stack)
    }
}

pub(super) fn consumed_paths(data_version: i32) -> &'static [&'static str] {
    match CarpetSlot::for_version(data_version) {
        CarpetSlot::DecorItem => &["DecorItem"],
        CarpetSlot::BodyArmorItem => &["body_armor_item"],
        CarpetSlot::Equipment => &["equipment"],
    }
}

fn carpet_color(id: &str) -> Option<&str> {
    let color = id.strip_suffix("_carpet")?;
    COLORS.contains(&color).then_some(color)
}

fn stack_item(stack: &NbtCompound) -> Option<&str> {
    let NbtValue::String(id) = stack.get("id")? else {
        return None;
    };
    Some(id.strip_prefix("minecraft:").unwrap_or(id))
}

fn equipment_asset(stack: &NbtCompound, data_version: i32) -> Option<&str> {
    if let Some(components) = stack.get("components") {
        let NbtValue::Compound(components) = components else {
            return None;
        };
        if components.get("!minecraft:equippable").is_some() {
            return None;
        }
        if let Some(component) = components.get("minecraft:equippable") {
            let NbtValue::Compound(equippable) = component else {
                return None;
            };
            let key = if data_version < ASSET_ID_FIELD {
                "model"
            } else {
                "asset_id"
            };
            let NbtValue::String(asset) = equippable.get(key)? else {
                return None;
            };
            return (!asset.is_empty()).then_some(asset);
        }
    }

    // The item prototype supplies the default component when the stack has no patch.
    let id = stack_item(stack)?;
    match id {
        id if carpet_color(id).is_some() => Some(id),
        "leather_horse_armor" => Some("leather"),
        "iron_horse_armor" => Some("iron"),
        "golden_horse_armor" => Some("gold"),
        "diamond_horse_armor" => Some("diamond"),
        "wolf_armor" => Some("armadillo_scute"),
        "copper_horse_armor" if data_version >= 4554 => Some("copper"), // 1.21.9
        "netherite_horse_armor" if data_version >= 4671 => Some("netherite"), // 1.21.11
        _ => None,
    }
}

fn asset_texture(asset: &str, data_version: i32) -> Option<&str> {
    let asset = asset.strip_prefix("minecraft:").unwrap_or(asset);
    match asset {
        "trader_llama" => Some(asset),
        "trader_llama_baby" if data_version >= DEDICATED_BABY_DECOR => Some(asset),
        _ => carpet_color(asset),
    }
}

fn decor_texture(entity: &Entity, data_version: i32, trader: bool, baby: bool) -> Option<&str> {
    if baby && data_version >= DEDICATED_BABY_DECOR {
        return trader.then_some("trader_llama_baby");
    }
    let stack = CarpetSlot::for_version(data_version).stack(entity);
    if data_version < EQUIPMENT_ASSETS {
        return stack
            .and_then(stack_item)
            .and_then(carpet_color)
            .or(trader.then_some("trader_llama"));
    }
    if let Some(asset) = stack.and_then(|stack| equipment_asset(stack, data_version)) {
        // LlamaDecorLayer delegates once an asset is present, even if its
        // equipment definition supplies no LLAMA_BODY layer.
        return asset_texture(asset, data_version);
    }
    trader.then_some("trader_llama")
}

pub(super) fn apply(
    entity: &Entity,
    data_version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
) {
    let trader = match entity.id.as_str() {
        "minecraft:llama" => false,
        "minecraft:trader_llama" => true,
        _ => return,
    };
    let baby = variant.id == "baby";
    if data_version < EQUIPMENT_ASSETS && family.id == "llama_baby_legacy" {
        apply_legacy_head_scale(family);
    }
    let dedicated_baby = baby && data_version >= DEDICATED_BABY_DECOR;
    let Some(decor) = decor_texture(entity, data_version, trader, baby) else {
        return;
    };
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    let directory = if data_version < EQUIPMENT_ASSETS {
        "entity/llama/decor"
    } else {
        "entity/equipment/llama_body"
    };
    let slot = parts.textures.len();
    parts.textures.push(format!("{directory}/{decor}"));

    // These baked decor layers share the coat's model, transforms and UV
    // atlas. The inflation is applied before the historical baby part scales.
    let inflate = if dedicated_baby { 0.2 } else { 0.5 };
    add_decor_boxes(&mut Arc::make_mut(family).parts, slot, inflate);
}

fn apply_legacy_head_scale(family: &mut Arc<ModelFamily>) {
    let Some(head) = Arc::make_mut(family)
        .parts
        .iter_mut()
        .find(|part| part.name == "head")
    else {
        return;
    };
    // The old renderer scales and translates the whole baby head group
    // before drawing the rotating head. PartPose's local scale is too late.
    let scale = std::mem::replace(&mut head.scale, [1.0; 3]);
    *head = ModelPart {
        name: "head_baby_scale".into(),
        pivot: head.pivot,
        rotation: [0.0; 3],
        scale,
        children: vec![head.clone()],
        boxes: Vec::new(),
        visible_when: None,
    };
}

fn add_decor_boxes(parts: &mut [ModelPart], slot: usize, inflate: f32) {
    for part in parts {
        let decor: Vec<_> = part
            .boxes
            .iter()
            .filter(|cube| cube.texture == 0)
            .map(|cube| {
                let mut decor = cube.clone();
                decor.texture = slot;
                decor.inflate = inflate;
                decor
            })
            .collect();
        part.boxes.extend(decor);
        add_decor_boxes(&mut part.children, slot, inflate);
    }
}
