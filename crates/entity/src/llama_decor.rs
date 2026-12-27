use crate::equipment::nonempty_stack;
use crate::{EntityVariant, ModelFamily, ModelPart, VariantModel};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::sync::Arc;

const EQUIPMENT_ASSETS: i32 = 4080; // 1.21.2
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
            ..EQUIPMENT_ASSETS => Self::DecorItem,
            ..EQUIPMENT_NBT => Self::BodyArmorItem,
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

    fn carpet(self, entity: &Entity) -> Option<&str> {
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
        let NbtValue::String(id) = stack.get("id")? else {
            return None;
        };
        let id = id.strip_prefix("minecraft:").unwrap_or(id);
        let color = id.strip_suffix("_carpet")?;
        COLORS.contains(&color).then_some(color)
    }
}

pub(super) fn consumed_paths(data_version: i32) -> &'static [&'static str] {
    match CarpetSlot::for_version(data_version) {
        CarpetSlot::DecorItem => &["DecorItem"],
        CarpetSlot::BodyArmorItem => &["body_armor_item"],
        CarpetSlot::Equipment => &["equipment"],
    }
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
    let dedicated_baby = baby && data_version >= DEDICATED_BABY_DECOR;
    let carpet = if dedicated_baby {
        // Only the older renderer lets a saved carpet replace baby decor.
        None
    } else {
        CarpetSlot::for_version(data_version).carpet(entity)
    };
    let Some(decor) = carpet.or_else(|| {
        trader.then_some(if dedicated_baby {
            "trader_llama_baby"
        } else {
            "trader_llama"
        })
    }) else {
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
