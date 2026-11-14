use crate::entity_type::EntityDimensions;
use blockscope_nbt::NbtValue;
use blockscope_scene::{BlockStateKey, Entity};

/// Semantic state that is not represented by catalog variants.
///
/// Variants cover model and texture choices. This enum covers values that
/// change renderer behavior inside one model, such as a sprite index or a
/// saved interaction hitbox.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum EntityState {
    #[default]
    Default,
    ExperienceOrb(ExperienceOrbState),
    FurnaceMinecart(FurnaceMinecartState),
    Interaction(InteractionState),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExperienceOrbState {
    pub value: i64,
    pub age: i64,
}

impl ExperienceOrbState {
    /// Vanilla maps orb values onto an 11-sprite atlas, using 16x16 cells in a
    /// 64x64 texture.
    pub fn icon(&self) -> u32 {
        for (threshold, icon) in [
            (2477, 10),
            (1237, 9),
            (617, 8),
            (307, 7),
            (149, 6),
            (73, 5),
            (37, 4),
            (17, 3),
            (7, 2),
            (3, 1),
        ] {
            if self.value >= threshold {
                return icon;
            }
        }
        0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FurnaceMinecartState {
    pub fuel: i64,
}

impl FurnaceMinecartState {
    pub const fn lit(&self) -> bool {
        self.fuel > 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InteractionState {
    pub width: f32,
    pub height: f32,
    pub response: bool,
}

impl EntityState {
    /// NBT keys interpreted by this state slice. The fixture audit uses this
    /// list to separate known semantic fields from unhandled model state.
    pub fn nbt_paths(&self) -> &'static [&'static str] {
        match self {
            Self::Default => &[],
            Self::ExperienceOrb(_) => &["Value", "Age"],
            Self::FurnaceMinecart(_) => &["Fuel"],
            Self::Interaction(_) => &["width", "height", "response"],
        }
    }

    /// Apply state that changes the display block inside an attachment.
    pub fn apply_block_state(&self, block: &mut BlockStateKey) {
        if let Self::FurnaceMinecart(state) = self
            && block.name == "minecraft:furnace"
        {
            block.properties.insert(
                "lit".to_string(),
                if state.lit() { "true" } else { "false" }.to_string(),
            );
        }
    }

    pub fn dimensions(&self) -> Option<EntityDimensions> {
        match self {
            Self::Interaction(state) => Some(EntityDimensions {
                width: state.width,
                height: state.height,
            }),
            _ => None,
        }
    }
}

pub(crate) fn resolve_state(entity: &Entity, _data_version: i32) -> EntityState {
    match entity.id.as_str() {
        "minecraft:experience_orb" => EntityState::ExperienceOrb(ExperienceOrbState {
            value: integer(entity.data.get("Value")).unwrap_or(0),
            age: integer(entity.data.get("Age")).unwrap_or(0),
        }),
        "minecraft:furnace_minecart" => EntityState::FurnaceMinecart(FurnaceMinecartState {
            fuel: integer(entity.data.get("Fuel")).unwrap_or(0),
        }),
        "minecraft:interaction" => EntityState::Interaction(InteractionState {
            width: finite_f32(entity.data.get("width")).unwrap_or(1.0),
            height: finite_f32(entity.data.get("height")).unwrap_or(1.0),
            response: boolean(entity.data.get("response")).unwrap_or(false),
        }),
        _ => EntityState::Default,
    }
}

fn integer(value: Option<&NbtValue>) -> Option<i64> {
    match value? {
        NbtValue::Byte(value) => Some(i64::from(*value)),
        NbtValue::Short(value) => Some(i64::from(*value)),
        NbtValue::Int(value) => Some(i64::from(*value)),
        NbtValue::Long(value) => Some(*value),
        _ => None,
    }
}

fn finite_f32(value: Option<&NbtValue>) -> Option<f32> {
    let value = match value? {
        NbtValue::Byte(value) => f32::from(*value),
        NbtValue::Short(value) => f32::from(*value),
        NbtValue::Int(value) => *value as f32,
        NbtValue::Long(value) => *value as f32,
        NbtValue::Float(value) => *value,
        NbtValue::Double(value) => *value as f32,
        _ => return None,
    };
    (value.is_finite() && value >= 0.0).then_some(value)
}

fn boolean(value: Option<&NbtValue>) -> Option<bool> {
    match value? {
        NbtValue::Byte(value) => Some(*value != 0),
        NbtValue::Short(value) => Some(*value != 0),
        NbtValue::Int(value) => Some(*value != 0),
        NbtValue::Long(value) => Some(*value != 0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{EntityState, ExperienceOrbState};

    #[test]
    fn orb_icons_follow_the_vanilla_thresholds() {
        let state = |value| ExperienceOrbState { value, age: 0 }.icon();
        assert_eq!(state(2), 0);
        assert_eq!(state(3), 1);
        assert_eq!(state(2477), 10);
    }

    #[test]
    fn default_state_has_no_nbt_paths() {
        assert!(EntityState::Default.nbt_paths().is_empty());
    }
}
