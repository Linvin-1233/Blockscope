use crate::diagnostics::ItemDiagnostics;
use blockscope_nbt::{NbtCompound, NbtValue};

/// Item model data introduced in 1.21.4. Legacy integer data is stored as the
/// first float so old overrides keep working.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CustomModelData {
    pub floats: Vec<f32>,
    pub flags: Vec<bool>,
    pub strings: Vec<String>,
    pub colors: Vec<i32>,
}

impl CustomModelData {
    pub fn from_nbt(value: &NbtValue) -> Self {
        match value {
            NbtValue::Int(value) => Self {
                floats: vec![*value as f32],
                ..Self::default()
            },
            NbtValue::Float(value) => Self {
                floats: vec![*value],
                ..Self::default()
            },
            NbtValue::Double(value) => Self {
                floats: vec![*value as f32],
                ..Self::default()
            },
            NbtValue::Compound(compound) => Self {
                floats: list_values(compound.get("floats"))
                    .into_iter()
                    .filter_map(number)
                    .map(|value| value as f32)
                    .collect(),
                flags: list_values(compound.get("flags"))
                    .into_iter()
                    .filter_map(bool_value)
                    .collect(),
                strings: list_values(compound.get("strings"))
                    .into_iter()
                    .filter_map(|value| match value {
                        NbtValue::String(value) => Some(value.clone()),
                        _ => None,
                    })
                    .collect(),
                colors: color_values(compound.get("colors")),
            },
            _ => Self::default(),
        }
    }

    pub fn float(&self, index: usize) -> Option<f32> {
        self.floats.get(index).copied()
    }

    pub fn string(&self, index: usize) -> Option<&str> {
        self.strings.get(index).map(String::as_str)
    }

    pub fn color(&self, index: usize) -> Option<i32> {
        self.colors.get(index).copied()
    }
}

/// A decoded item stack. Legacy `tag` data is kept alongside a normalized
/// component view so old and new saves share the same accessors.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemStack {
    pub id: String,
    pub count: u32,
    pub components: NbtCompound,
    pub legacy_tag: Option<NbtCompound>,
    custom_model_data: CustomModelData,
}

impl ItemStack {
    pub fn from_nbt(value: &NbtValue, data_version: i32) -> Option<Self> {
        let mut diagnostics = ItemDiagnostics::default();
        Self::from_nbt_with_diagnostics(value, data_version, &mut diagnostics)
    }

    pub fn from_nbt_with_diagnostics(
        value: &NbtValue,
        _data_version: i32,
        diagnostics: &mut ItemDiagnostics,
    ) -> Option<Self> {
        let NbtValue::Compound(compound) = value else {
            diagnostics.invalid_stacks += 1;
            return None;
        };
        Self::from_compound_with_diagnostics(compound, diagnostics)
    }

    pub fn from_compound(compound: &NbtCompound) -> Option<Self> {
        let mut diagnostics = ItemDiagnostics::default();
        Self::from_compound_with_diagnostics(compound, &mut diagnostics)
    }

    pub fn from_compound_with_diagnostics(
        compound: &NbtCompound,
        diagnostics: &mut ItemDiagnostics,
    ) -> Option<Self> {
        let Some(id) = compound.get("id").and_then(string_value) else {
            diagnostics.invalid_stacks += 1;
            return None;
        };
        let id = normalize_id(id);
        if id.is_empty() {
            diagnostics.invalid_stacks += 1;
            return None;
        }

        let count = compound
            .get("count")
            .or_else(|| compound.get("Count"))
            .and_then(integer)
            .unwrap_or(1);
        if count <= 0 {
            diagnostics.invalid_stacks += 1;
        }
        let count = u32::try_from(count.max(1)).unwrap_or(u32::MAX);

        let legacy_tag = compound.get("tag").and_then(|value| match value {
            NbtValue::Compound(tag) => Some(tag.clone()),
            _ => None,
        });

        let mut components = compound
            .get("components")
            .and_then(|value| match value {
                NbtValue::Compound(components) => Some(components.clone()),
                _ => None,
            })
            .unwrap_or_default();
        if let Some(tag) = &legacy_tag {
            normalize_legacy_tag(tag, &mut components);
        }

        let custom_model_data = components
            .get("minecraft:custom_model_data")
            .map(CustomModelData::from_nbt)
            .unwrap_or_default();

        Some(Self {
            id,
            count,
            components,
            legacy_tag,
            custom_model_data,
        })
    }

    pub fn component(&self, id: &str) -> Option<&NbtValue> {
        self.components.get(id)
    }

    pub fn item_model(&self) -> Option<&str> {
        self.component("minecraft:item_model")
            .and_then(string_value)
            .filter(|value| !value.is_empty())
    }

    pub fn damage(&self) -> u32 {
        self.component("minecraft:damage")
            .and_then(integer)
            .and_then(|value| u32::try_from(value).ok())
            .unwrap_or(0)
    }

    pub fn custom_model_data(&self) -> &CustomModelData {
        &self.custom_model_data
    }

    pub fn dyed_color(&self) -> Option<u32> {
        let value = self.component("minecraft:dyed_color")?;
        match value {
            NbtValue::Int(value) => u32::try_from(*value).ok(),
            NbtValue::Compound(compound) => compound
                .get("rgb")
                .and_then(integer)
                .and_then(|value| u32::try_from(value).ok()),
            _ => None,
        }
    }

    pub fn trim_material(&self) -> Option<&str> {
        let NbtValue::Compound(trim) = self.component("minecraft:trim")? else {
            return None;
        };
        trim.get("material").and_then(string_value)
    }

    pub fn block_state_property(&self, name: &str) -> Option<String> {
        let NbtValue::Compound(state) = self.component("minecraft:block_state")? else {
            return None;
        };
        state.get(name).map(scalar_string)
    }

    pub fn has_component(&self, id: &str) -> bool {
        self.components.get(id).is_some()
    }
}

fn normalize_legacy_tag(tag: &NbtCompound, components: &mut NbtCompound) {
    insert_if_missing(components, "minecraft:damage", tag.get("Damage"));

    if let Some(value) = tag.get("CustomModelData") {
        insert_if_missing(components, "minecraft:custom_model_data", Some(value));
    }

    if let Some(color) = tag.get("display").and_then(|value| match value {
        NbtValue::Compound(display) => display.get("color"),
        _ => None,
    }) {
        insert_if_missing(components, "minecraft:dyed_color", Some(color));
    }

    if tag.get("Potion").is_some() || tag.get("CustomPotionColor").is_some() {
        let mut potion = NbtCompound::default();
        if let Some(value) = tag.get("Potion") {
            potion.insert("potion".to_string(), value.clone());
        }
        if let Some(value) = tag.get("CustomPotionColor") {
            potion.insert("custom_color".to_string(), value.clone());
        }
        insert_if_missing(
            components,
            "minecraft:potion_contents",
            Some(&NbtValue::Compound(potion)),
        );
    }

    if let Some(value) = tag.get("Explosion") {
        insert_if_missing(components, "minecraft:firework_explosion", Some(value));
    }
    if let Some(value) = tag.get("Trim") {
        insert_if_missing(components, "minecraft:trim", Some(value));
    }
    if let Some(value) = tag.get("BlockStateTag") {
        insert_if_missing(components, "minecraft:block_state", Some(value));
    }
    if tag.get("Charged").and_then(integer).unwrap_or(0) != 0
        || tag.get("ChargedProjectiles").is_some()
    {
        let value = tag.get("ChargedProjectiles").cloned().unwrap_or_else(|| {
            NbtValue::List(blockscope_nbt::NbtList::new(
                blockscope_nbt::NbtTagType::End,
                Vec::new(),
            ))
        });
        insert_if_missing(components, "minecraft:charged_projectiles", Some(&value));
    }
    if let Some(NbtValue::Compound(block)) = tag.get("BlockEntityTag") {
        for (old, component) in [
            ("Patterns", "minecraft:banner_patterns"),
            ("Base", "minecraft:base_color"),
            ("sherds", "minecraft:pot_decorations"),
        ] {
            insert_if_missing(components, component, block.get(old));
        }
    }
    if let Some(value) = tag.get("SkullOwner") {
        insert_if_missing(components, "minecraft:profile", Some(value));
    }
    if let Some(value) = tag.get("Map") {
        insert_if_missing(components, "minecraft:map_id", Some(value));
    }
}

fn insert_if_missing(components: &mut NbtCompound, id: &str, value: Option<&NbtValue>) {
    if components.get(id).is_none()
        && let Some(value) = value
    {
        components.insert(id.to_string(), value.clone());
    }
}

fn normalize_id(id: &str) -> String {
    let id = id.trim();
    if id.contains(':') {
        id.to_string()
    } else if id.is_empty() {
        String::new()
    } else {
        format!("minecraft:{id}")
    }
}

fn list_values(value: Option<&NbtValue>) -> Vec<&NbtValue> {
    match value {
        Some(NbtValue::List(list)) => list.values.iter().collect(),
        _ => Vec::new(),
    }
}

fn color_values(value: Option<&NbtValue>) -> Vec<i32> {
    match value {
        Some(NbtValue::List(list)) => list
            .values
            .iter()
            .filter_map(integer)
            .map(|value| value as i32)
            .collect(),
        Some(NbtValue::IntArray(values)) => values.clone(),
        _ => Vec::new(),
    }
}

fn string_value(value: &NbtValue) -> Option<&str> {
    match value {
        NbtValue::String(value) => Some(value),
        _ => None,
    }
}

pub(crate) fn integer(value: &NbtValue) -> Option<i64> {
    match value {
        NbtValue::Byte(value) => Some(i64::from(*value)),
        NbtValue::Short(value) => Some(i64::from(*value)),
        NbtValue::Int(value) => Some(i64::from(*value)),
        NbtValue::Long(value) => Some(*value),
        _ => None,
    }
}

fn number(value: &NbtValue) -> Option<f64> {
    match value {
        NbtValue::Byte(value) => Some(f64::from(*value)),
        NbtValue::Short(value) => Some(f64::from(*value)),
        NbtValue::Int(value) => Some(f64::from(*value)),
        NbtValue::Long(value) => Some(*value as f64),
        NbtValue::Float(value) => Some(f64::from(*value)),
        NbtValue::Double(value) => Some(*value),
        _ => None,
    }
}

fn bool_value(value: &NbtValue) -> Option<bool> {
    match value {
        NbtValue::Byte(value) => Some(*value != 0),
        NbtValue::Int(value) => Some(*value != 0),
        _ => None,
    }
}

fn scalar_string(value: &NbtValue) -> String {
    match value {
        NbtValue::String(value) => value.clone(),
        NbtValue::Byte(value) => value.to_string(),
        NbtValue::Short(value) => value.to_string(),
        NbtValue::Int(value) => value.to_string(),
        NbtValue::Long(value) => value.to_string(),
        NbtValue::Float(value) => value.to_string(),
        NbtValue::Double(value) => value.to_string(),
        _ => String::new(),
    }
}
